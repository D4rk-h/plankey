//! A runner that replays recorded output, for tests only.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures::{StreamExt, stream};

use super::{Invocation, Lines, ToolRunner};
use crate::application::ports::{ChatStream, ToolError};
use crate::domain::chat::{ChatEvent, ChatRequest, Conversation, Message, Role};

pub struct StubRunner {
    output: Vec<String>,
    installed: bool,
    exits: bool,
    pub runs: Mutex<Vec<Invocation>>,
}

impl StubRunner {
    /// Prints, then stays alive, like a tool that does not exit by itself.
    pub fn printing(output: &str) -> Arc<Self> {
        Arc::new(Self::new(output, true, false))
    }

    pub fn printing_then_exiting(output: &str) -> Arc<Self> {
        Arc::new(Self::new(output, true, true))
    }

    pub fn missing() -> Arc<Self> {
        Arc::new(Self::new("", false, true))
    }

    fn new(output: &str, installed: bool, exits: bool) -> Self {
        let output = output.lines().map(str::to_owned).collect();
        Self { output, installed, exits, runs: Mutex::default() }
    }

    pub fn only_run(&self) -> Invocation {
        let runs = self.runs.lock().unwrap();
        assert_eq!(runs.len(), 1, "expected exactly one run");
        runs[0].clone()
    }
}

#[async_trait]
impl ToolRunner for StubRunner {
    fn require(&self, program: &str) -> Result<(), ToolError> {
        self.installed.then_some(()).ok_or_else(|| ToolError::NotInstalled(program.into()))
    }

    async fn run(&self, invocation: Invocation) -> Result<Lines, ToolError> {
        self.require(invocation.program)?;
        self.runs.lock().unwrap().push(invocation);
        let output = stream::iter(self.output.clone().into_iter().map(Ok));
        Ok(if self.exits { Box::pin(output) } else { Box::pin(output.chain(stream::pending())) })
    }
}

pub fn request(model: &str, turns: &[(Role, &str)]) -> ChatRequest {
    let messages = turns.iter().map(|(role, text)| Message::new(*role, *text)).collect();
    ChatRequest { choice: model.parse().unwrap(), conversation: Conversation::new(messages).unwrap() }
}

pub async fn collect(events: ChatStream) -> Vec<Result<ChatEvent, ToolError>> {
    let all = events.collect();
    tokio::time::timeout(std::time::Duration::from_secs(2), all)
        .await
        .expect("the stream should end when the tool says it is finished")
}

pub fn text(text: &str) -> Result<ChatEvent, ToolError> {
    Ok(ChatEvent::Text(text.into()))
}

/// The value that follows `flag`.
pub fn option<'a>(run: &'a Invocation, flag: &str) -> Option<&'a str> {
    let at = run.args.iter().position(|arg| arg == flag)?;
    run.args.get(at + 1).map(String::as_str)
}

pub fn file<'a>(run: &'a Invocation, name: &str) -> &'a str {
    &run.files.iter().find(|(file, _)| *file == name).expect("file is written").1
}

pub fn env<'a>(run: &'a Invocation, name: &str) -> Option<&'a str> {
    run.env.iter().find(|(key, _)| *key == name).map(|(_, value)| value.as_str())
}
