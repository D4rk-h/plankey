//! In-memory stand-ins for the ports, for tests only.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream;

use super::ports::*;
use super::toolbox::{Tool, Toolbox};
use crate::domain::chat::{ChatEvent, ChatRequest, Conversation, Message, Role, TokenUsage};
use crate::domain::key::{AppKey, AppName, Fingerprint, TokenCaps};
use crate::domain::limits::{LimitPolicy, PlanUsage, UsageWindow};
use crate::domain::model::{ModelRef, ProviderId};
use crate::domain::time::Timestamp;

pub const NOW: i64 = 1_800_000_000;

pub struct FakeClock(AtomicI64);

impl FakeClock {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(NOW)))
    }

    pub fn advance(&self, seconds: i64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_seconds(self.0.load(Ordering::SeqCst))
    }
}

#[derive(Default)]
pub struct MemoryKeys(Mutex<Vec<AppKey>>);

impl KeyStore for MemoryKeys {
    fn all(&self) -> Result<Vec<AppKey>, StoreError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn replace_all(&self, keys: &[AppKey]) -> Result<(), StoreError> {
        *self.0.lock().unwrap() = keys.to_vec();
        Ok(())
    }
}

#[derive(Default)]
pub struct MemoryLedger {
    pub entries: Mutex<Vec<Spend>>,
    pub broken: AtomicBool,
}

impl MemoryLedger {
    pub fn usages(&self) -> Vec<TokenUsage> {
        self.entries.lock().unwrap().iter().map(|spend| spend.usage).collect()
    }
}

impl UsageLedger for MemoryLedger {
    fn record(&self, spend: &Spend) -> Result<(), StoreError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(StoreError("disk full".into()));
        }
        self.entries.lock().unwrap().push(spend.clone());
        Ok(())
    }

    fn tokens_since(&self, app: &AppName, since: Timestamp) -> Result<u64, StoreError> {
        let entries = self.entries.lock().unwrap();
        let recent = entries.iter().filter(|spend| spend.app == *app && spend.at >= since);
        Ok(recent.map(|spend| spend.usage.total()).sum())
    }
}

/// "Generates" predictable keys and uses the key itself as its fingerprint.
pub struct PlainSecrets;

impl KeySecrets for PlainSecrets {
    fn generate(&self) -> String {
        "sk-local-test".into()
    }

    fn fingerprint(&self, secret: &str) -> Fingerprint {
        Fingerprint::new(secret.into())
    }
}

/// A tool that says exactly what the test tells it to.
pub struct ScriptedTool {
    pub events: Mutex<Vec<Result<ChatEvent, ToolError>>>,
    pub never_ends: bool,
    pub usage: Mutex<Result<PlanUsage, ToolError>>,
    pub requests: Mutex<Vec<ChatRequest>>,
}

impl ScriptedTool {
    pub fn saying(events: Vec<Result<ChatEvent, ToolError>>) -> Self {
        Self {
            events: Mutex::new(events),
            never_ends: false,
            usage: Mutex::new(Ok(PlanUsage::Measured(vec![window("weekly", 10.0)]))),
            requests: Mutex::default(),
        }
    }

    pub fn answering() -> Self {
        Self::saying(vec![
            Ok(ChatEvent::Text("Hel".into())),
            Ok(ChatEvent::Text("lo".into())),
            Ok(ChatEvent::Finished(TokenUsage::reported(100, 20))),
        ])
    }

    pub fn stuck_after(events: Vec<Result<ChatEvent, ToolError>>) -> Self {
        Self { never_ends: true, ..Self::saying(events) }
    }

    pub fn with_usage(self, usage: Result<PlanUsage, ToolError>) -> Self {
        *self.usage.lock().unwrap() = usage;
        self
    }

    pub fn was_asked(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

#[async_trait]
impl ChatTool for ScriptedTool {
    async fn start(&self, request: &ChatRequest) -> Result<ChatStream, ToolError> {
        self.requests.lock().unwrap().push(request.clone());
        let script = stream::iter(self.events.lock().unwrap().clone());
        Ok(if self.never_ends { Box::pin(script.chain(stream::pending())) } else { Box::pin(script) })
    }
}

#[async_trait]
impl PlanMeter for ScriptedTool {
    async fn read(&self) -> Result<PlanUsage, ToolError> {
        self.usage.lock().unwrap().clone()
    }
}

#[async_trait]
impl ModelCatalog for ScriptedTool {
    async fn models(&self) -> Result<Vec<ModelRef>, ToolError> {
        self.read().await.map(|_| vec![ModelRef::new(ProviderId::Claude, "sonnet").unwrap()])
    }
}

pub fn toolbox(tool: &Arc<ScriptedTool>) -> Toolbox {
    let tool = Tool { chat: tool.clone(), meter: tool.clone(), catalog: tool.clone() };
    Toolbox::default().with(ProviderId::Claude, tool)
}

pub fn window(label: &str, used_percent: f64) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent, resets_at: None }
}

pub fn policy(stop_at: f64) -> LimitPolicy {
    LimitPolicy::new(vec![70.0, 90.0], stop_at).unwrap()
}

pub fn app(name: &str, caps: TokenCaps) -> AppKey {
    AppKey {
        name: name.parse().unwrap(),
        fingerprint: Fingerprint::new(format!("sk-{name}")),
        caps,
        created_at: Timestamp::from_unix_seconds(NOW),
    }
}

pub fn ask(model: &str, text: &str) -> ChatRequest {
    ChatRequest {
        choice: model.parse().unwrap(),
        conversation: Conversation::new(vec![Message::new(Role::User, text)]).unwrap(),
    }
}
