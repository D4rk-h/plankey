//! Remembers answers for a while, because asking a tool takes seconds.

use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::application::ports::{ModelCatalog, PlanMeter, ToolError};
use crate::domain::limits::PlanUsage;
use crate::domain::model::ModelRef;

pub struct Cached<S, T> {
    source: S,
    keep_for: Duration,
    last: Mutex<Option<(Instant, T)>>,
}

impl<S, T: Clone> Cached<S, T> {
    pub fn new(source: S, keep_for: Duration) -> Self {
        Self { source, keep_for, last: Mutex::new(None) }
    }

    /// Holding the lock while asking lets simultaneous callers share one answer.
    async fn get(&self, ask: impl Future<Output = Result<T, ToolError>>) -> Result<T, ToolError> {
        let mut last = self.last.lock().await;
        if let Some((asked_at, answer)) = &*last
            && asked_at.elapsed() < self.keep_for
        {
            return Ok(answer.clone());
        }
        let answer = ask.await?;
        *last = Some((Instant::now(), answer.clone()));
        Ok(answer)
    }
}

#[async_trait]
impl<S: PlanMeter> PlanMeter for Cached<S, PlanUsage> {
    async fn read(&self) -> Result<PlanUsage, ToolError> {
        self.get(self.source.read()).await
    }
}

#[async_trait]
impl<S: ModelCatalog> ModelCatalog for Cached<S, Vec<ModelRef>> {
    async fn models(&self) -> Result<Vec<ModelRef>, ToolError> {
        self.get(self.source.models()).await
    }
}

#[cfg(test)]
#[path = "cached_tests.rs"]
mod tests;
