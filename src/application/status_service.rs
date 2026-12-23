//! How much is left, for every tool and every app.

use std::sync::Arc;

use futures::future::join_all;

use super::metering::spent;
use super::ports::{Clock, KeyStore, StoreError, ToolError, UsageLedger};
use super::toolbox::{Tool, Toolbox};
use crate::domain::key::{AppKey, AppName, Spent};
use crate::domain::limits::{LimitPolicy, PlanUsage, UsageWindow, Verdict};
use crate::domain::model::ProviderId;
use crate::domain::time::Timestamp;

pub struct StatusParts {
    pub tools: Toolbox,
    pub keys: Arc<dyn KeyStore>,
    pub ledger: Arc<dyn UsageLedger>,
    pub clock: Arc<dyn Clock>,
    pub plan_policy: LimitPolicy,
    pub app_policy: LimitPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Fine,
    Warned,
    Stopped,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowStatus {
    pub window: UsageWindow,
    pub level: Level,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolState {
    Measured(Vec<WindowStatus>),
    NotReported,
    Unavailable(ToolError),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolStatus {
    pub provider: ProviderId,
    pub state: ToolState,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppStatus {
    pub name: AppName,
    pub spent: Spent,
    pub windows: Vec<WindowStatus>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatusReport {
    pub at: Timestamp,
    pub tools: Vec<ToolStatus>,
    pub apps: Vec<AppStatus>,
}

pub struct StatusService {
    parts: StatusParts,
}

impl StatusService {
    pub fn new(parts: StatusParts) -> Self {
        Self { parts }
    }

    pub async fn report(&self) -> Result<StatusReport, StoreError> {
        let at = self.parts.clock.now();
        let tools = self.parts.tools.iter().map(|(provider, tool)| self.tool(provider, tool));
        let apps = self.parts.keys.all()?.into_iter().map(|key| self.app(key, at));
        Ok(StatusReport { at, apps: apps.collect::<Result<_, _>>()?, tools: join_all(tools).await })
    }

    async fn tool(&self, provider: ProviderId, tool: &Tool) -> ToolStatus {
        let state = match tool.meter.read().await {
            Ok(PlanUsage::Measured(windows)) => ToolState::Measured(rate(&self.parts.plan_policy, windows)),
            Ok(PlanUsage::NotReported) => ToolState::NotReported,
            Err(error) => ToolState::Unavailable(error),
        };
        ToolStatus { provider, state }
    }

    fn app(&self, key: AppKey, now: Timestamp) -> Result<AppStatus, StoreError> {
        let spent = spent(&*self.parts.ledger, &key.name, now)?;
        let windows = rate(&self.parts.app_policy, key.caps.windows(spent));
        Ok(AppStatus { name: key.name, spent, windows })
    }
}

fn rate(policy: &LimitPolicy, windows: Vec<UsageWindow>) -> Vec<WindowStatus> {
    windows
        .into_iter()
        .map(|window| {
            let level = match policy.check(std::slice::from_ref(&window)) {
                Verdict::Stop(_) => Level::Stopped,
                Verdict::Proceed(warnings) if warnings.is_empty() => Level::Fine,
                Verdict::Proceed(_) => Level::Warned,
            };
            WindowStatus { window, level }
        })
        .collect()
}

#[cfg(test)]
#[path = "status_service_tests.rs"]
mod tests;
