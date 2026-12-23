//! Counts what a request used, however it ends.

use std::sync::Arc;

use futures::StreamExt;
use tokio::sync::{OwnedSemaphorePermit, mpsc};
use tokio_stream::wrappers::ReceiverStream;

use super::ports::{ChatStream, Clock, Spend, StoreError, ToolError, UsageLedger};
use crate::domain::chat::{ChatEvent, TokenUsage};
use crate::domain::key::{AppName, Spent};
use crate::domain::model::ModelChoice;
use crate::domain::time::{FIVE_HOURS, ONE_WEEK, Timestamp};

const EVENTS_IN_FLIGHT: usize = 32;

pub(super) fn spent(ledger: &dyn UsageLedger, app: &AppName, now: Timestamp) -> Result<Spent, StoreError> {
    Ok(Spent {
        five_hours: ledger.tokens_since(app, now.before(FIVE_HOURS))?,
        week: ledger.tokens_since(app, now.before(ONE_WEEK))?,
    })
}

/// Everything needed to write one request into the ledger.
pub(super) struct Bill {
    pub ledger: Arc<dyn UsageLedger>,
    pub clock: Arc<dyn Clock>,
    pub app: AppName,
    pub choice: ModelChoice,
    pub prompt: String,
}

impl Bill {
    /// Passes events on while keeping count. If the reader goes away, the work is
    /// dropped, which stops the tool, and what was used so far is estimated.
    pub fn follow(self, events: ChatStream, slot: OwnedSemaphorePermit) -> ChatStream {
        let (sender, receiver) = mpsc::channel(EVENTS_IN_FLIGHT);
        tokio::spawn(async move {
            self.forward(events, sender).await;
            drop(slot);
        });
        Box::pin(ReceiverStream::new(receiver))
    }

    async fn forward(self, mut events: ChatStream, reader: mpsc::Sender<Result<ChatEvent, ToolError>>) {
        let mut reply = String::new();
        loop {
            let event = tokio::select! {
                () = reader.closed() => return self.record_estimate(&reply),
                event = events.next() => event.unwrap_or_else(|| Err(ended_early())),
            };
            let last = match event {
                Ok(ChatEvent::Text(text)) => {
                    reply.push_str(&text);
                    if reader.send(Ok(ChatEvent::Text(text))).await.is_err() {
                        return self.record_estimate(&reply);
                    }
                    continue;
                }
                Ok(ChatEvent::Finished(usage)) => {
                    self.record(usage).map(|()| ChatEvent::Finished(usage)).map_err(|error| {
                        ToolError::Failed(format!("the answer is complete, but its usage could not be saved: {error}"))
                    })
                }
                Err(error) => {
                    if !reply.is_empty() {
                        self.record_estimate(&reply);
                    }
                    Err(error)
                }
            };
            // The reader may already be gone; the usage is recorded either way.
            let _ = reader.send(last).await;
            return;
        }
    }

    fn record(&self, usage: TokenUsage) -> Result<(), StoreError> {
        self.ledger.record(&Spend { at: self.clock.now(), app: self.app.clone(), choice: self.choice.clone(), usage })
    }

    fn record_estimate(&self, reply: &str) {
        if let Err(error) = self.record(TokenUsage::estimated_from(&self.prompt, reply)) {
            eprintln!("plankey: could not save usage for {}: {error}", self.app);
        }
    }
}

fn ended_early() -> ToolError {
    ToolError::Failed("the tool stopped before finishing its answer".into())
}
