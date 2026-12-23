//! What the use cases need from the outside world.

use std::pin::Pin;

use async_trait::async_trait;
use futures::Stream;
use thiserror::Error;

use crate::domain::chat::{ChatEvent, ChatRequest, TokenUsage};
use crate::domain::key::{AppKey, AppName, Fingerprint};
use crate::domain::limits::PlanUsage;
use crate::domain::model::{ModelChoice, ModelRef};
use crate::domain::time::Timestamp;

/// Dropping the stream cancels the work behind it.
pub type ChatStream = Pin<Box<dyn Stream<Item = Result<ChatEvent, ToolError>> + Send>>;

#[async_trait]
pub trait ChatTool: Send + Sync {
    async fn start(&self, request: &ChatRequest) -> Result<ChatStream, ToolError>;
}

#[async_trait]
pub trait PlanMeter: Send + Sync {
    /// Fails if the tool cannot be used on a plan right now.
    async fn read(&self) -> Result<PlanUsage, ToolError>;
}

#[async_trait]
pub trait ModelCatalog: Send + Sync {
    async fn models(&self) -> Result<Vec<ModelRef>, ToolError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ToolError {
    #[error("{0} was not found on this PC. Install it and sign in, then try again")]
    NotInstalled(String),
    #[error("{0}")]
    NotOnAPlan(String),
    #[error("{0}")]
    ModelNotAllowed(String),
    #[error("{0}")]
    Failed(String),
    #[error("no answer within {0} seconds")]
    TimedOut(u64),
}

pub trait KeyStore: Send + Sync {
    fn all(&self) -> Result<Vec<AppKey>, StoreError>;
    fn replace_all(&self, keys: &[AppKey]) -> Result<(), StoreError>;
}

/// One finished request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spend {
    pub at: Timestamp,
    pub app: AppName,
    pub choice: ModelChoice,
    pub usage: TokenUsage,
}

pub trait UsageLedger: Send + Sync {
    fn record(&self, spend: &Spend) -> Result<(), StoreError>;
    fn tokens_since(&self, app: &AppName, since: Timestamp) -> Result<u64, StoreError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct StoreError(pub String);

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

pub trait KeySecrets: Send + Sync {
    fn generate(&self) -> String;
    fn fingerprint(&self, secret: &str) -> Fingerprint;
}
