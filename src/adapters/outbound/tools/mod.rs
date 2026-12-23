//! The official command-line tools, each behind the same ports.
//!
//! Every adapter describes a run as an [`Invocation`] and reads the lines that
//! come back. Only [`process`] knows how to start a program.

pub mod claude;
pub mod codex;
pub mod kimi;
pub mod opencode;
pub mod process;
#[cfg(test)]
mod stub;

use std::pin::Pin;
use std::time::Duration;

use async_stream::try_stream;
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use serde_json::Value;

use crate::application::ports::{ChatStream, ToolError};
use crate::domain::chat::ChatEvent;

/// Used when an app sends no system message, so a tool never falls back to its
/// own much longer coding instructions.
const DEFAULT_INSTRUCTIONS: &str = "You are a helpful assistant. Answer the user directly.";

/// For questions a tool answers by itself, such as "how much of the plan is used?".
const QUESTION_LIMIT: Duration = Duration::from_secs(30);

/// One run of a tool, in an empty private folder that is deleted afterwards.
#[derive(Debug, Clone, Default)]
pub struct Invocation {
    pub program: &'static str,
    pub args: Vec<String>,
    pub env: Vec<(&'static str, String)>,
    /// Written into the private folder before the tool starts.
    pub files: Vec<(&'static str, String)>,
    pub stdin: String,
    /// For tools that treat the end of input as "goodbye".
    pub keep_stdin_open: bool,
}

/// Dropping the lines stops the tool.
pub type Lines = Pin<Box<dyn Stream<Item = Result<String, ToolError>> + Send>>;

#[async_trait]
pub trait ToolRunner: Send + Sync {
    fn require(&self, program: &str) -> Result<(), ToolError>;
    async fn run(&self, invocation: Invocation) -> Result<Lines, ToolError>;
}

/// Understands one tool's output, one JSON line at a time.
trait OutputReader: Send + 'static {
    fn read(&mut self, line: &Value) -> Result<Vec<ChatEvent>, ToolError>;
}

/// Ends at the tool's own "finished" event, because some tools do not exit after it.
fn chat_events(mut lines: Lines, mut reader: impl OutputReader) -> ChatStream {
    Box::pin(try_stream! {
        while let Some(line) = lines.next().await {
            let Ok(line) = serde_json::from_str::<Value>(&line?) else { continue };
            for event in reader.read(&line)? {
                let is_last = matches!(event, ChatEvent::Finished(_));
                yield event;
                if is_last {
                    return;
                }
            }
        }
    })
}

/// Reads JSON lines until `pick` finds what it is looking for.
async fn find_answer<T>(
    mut lines: Lines,
    tool: &str,
    mut pick: impl FnMut(Value) -> Option<Result<T, ToolError>>,
) -> Result<T, ToolError> {
    answer_in_time(async {
        while let Some(line) = lines.next().await {
            let Ok(line) = serde_json::from_str::<Value>(&line?) else { continue };
            if let Some(answer) = pick(line) {
                return answer;
            }
        }
        Err(ToolError::Failed(format!("{tool} closed without answering")))
    })
    .await
}

async fn answer_in_time<T>(answer: impl Future<Output = Result<T, ToolError>>) -> Result<T, ToolError> {
    tokio::time::timeout(QUESTION_LIMIT, answer).await.unwrap_or(Err(ToolError::TimedOut(QUESTION_LIMIT.as_secs())))
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

fn json_lines(messages: &[Value]) -> String {
    messages.iter().map(|message| format!("{message}\n")).collect()
}

fn count(value: &Value, field: &str) -> u64 {
    value[field].as_u64().unwrap_or(0)
}
