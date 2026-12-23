//! Answer an app's request, if its key and the limits allow it.

use std::fmt;
use std::sync::Arc;

use futures::future::join_all;
use thiserror::Error;
use tokio::sync::Semaphore;

use super::metering::{Bill, spent};
use super::ports::{ChatStream, Clock, KeySecrets, KeyStore, StoreError, ToolError, UsageLedger};
use super::toolbox::{Tool, Toolbox};
use crate::domain::chat::ChatRequest;
use crate::domain::key::AppKey;
use crate::domain::limits::{LimitPolicy, PlanUsage, UsageWindow, Verdict, Warning};
use crate::domain::model::{ModelRef, ProviderId};

pub struct ChatParts {
    pub tools: Toolbox,
    pub keys: Arc<dyn KeyStore>,
    pub secrets: Arc<dyn KeySecrets>,
    pub ledger: Arc<dyn UsageLedger>,
    pub clock: Arc<dyn Clock>,
    pub plan_policy: LimitPolicy,
    pub app_policy: LimitPolicy,
    pub max_parallel: usize,
}

pub struct ChatService {
    parts: ChatParts,
    slots: Arc<Semaphore>,
}

pub struct StartedChat {
    pub warnings: Vec<Notice>,
    pub events: ChatStream,
}

/// A warning, and the tool or app it is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub about: String,
    pub warning: Warning,
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Warning { window, level } = &self.warning;
        write!(f, "{}: {window} (past your {level}% warning)", self.about)
    }
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum ChatError {
    #[error("this key is not known here. Create one with: plankey key create <app name>")]
    UnknownKey,
    #[error("{about}: {window}. plankey stopped here so you do not go over")]
    LimitReached { about: String, window: UsageWindow },
    #[error(transparent)]
    Tool(#[from] ToolError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl ChatService {
    pub fn new(parts: ChatParts) -> Self {
        let slots = Arc::new(Semaphore::new(parts.max_parallel));
        Self { parts, slots }
    }

    pub fn authenticate(&self, secret: &str) -> Result<AppKey, ChatError> {
        let fingerprint = self.parts.secrets.fingerprint(secret);
        self.parts.keys.all()?.into_iter().find(|key| key.fingerprint == fingerprint).ok_or(ChatError::UnknownKey)
    }

    pub async fn start(&self, app: &AppKey, request: ChatRequest) -> Result<StartedChat, ChatError> {
        let slot = Arc::clone(&self.slots).acquire_owned().await.expect("the slots are never closed");
        let provider = request.choice.model.provider();
        let tool = self.parts.tools.get(provider)?;
        let mut warnings = self.check_app(app)?;
        warnings.extend(self.check_plan(provider, tool).await?);

        let events = tool.chat.start(&request).await?;
        let bill = Bill {
            ledger: self.parts.ledger.clone(),
            clock: self.parts.clock.clone(),
            app: app.name.clone(),
            choice: request.choice,
            prompt: request.conversation.prompt(),
        };
        Ok(StartedChat { warnings, events: bill.follow(events, slot) })
    }

    /// The models of every tool that is ready; tools with a problem are left out.
    pub async fn models(&self) -> Vec<ModelRef> {
        let catalogs = self.parts.tools.iter().map(|(_, tool)| tool.catalog.models());
        join_all(catalogs).await.into_iter().flatten().flatten().collect()
    }

    fn check_app(&self, app: &AppKey) -> Result<Vec<Notice>, ChatError> {
        let spent = spent(&*self.parts.ledger, &app.name, self.parts.clock.now())?;
        judge(&self.parts.app_policy, app.name.as_str(), &app.caps.windows(spent))
    }

    async fn check_plan(&self, provider: ProviderId, tool: &Tool) -> Result<Vec<Notice>, ChatError> {
        match tool.meter.read().await? {
            PlanUsage::Measured(windows) => judge(&self.parts.plan_policy, provider.display_name(), &windows),
            PlanUsage::NotReported => Ok(vec![]),
        }
    }
}

fn judge(policy: &LimitPolicy, about: &str, windows: &[UsageWindow]) -> Result<Vec<Notice>, ChatError> {
    let about = about.to_owned();
    match policy.check(windows) {
        Verdict::Stop(window) => Err(ChatError::LimitReached { about, window }),
        Verdict::Proceed(warnings) => {
            Ok(warnings.into_iter().map(|warning| Notice { about: about.clone(), warning }).collect())
        }
    }
}

#[cfg(test)]
#[path = "chat_service_tests.rs"]
mod tests;
