//! A conversation going in, and what comes back.

use thiserror::Error;

use super::model::ModelChoice;

/// Rough average for text; only used when a tool does not report tokens.
const CHARS_PER_TOKEN: u64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    role: Role,
    text: String,
}

impl Message {
    pub fn new(role: Role, text: impl Into<String>) -> Self {
        Self { role, text: text.into() }
    }

    fn labelled(&self) -> String {
        let label = match self.role {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        format!("<{label}>\n{}\n</{label}>", self.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the conversation has no user message with text in it")]
pub struct NoUserMessage;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation(Vec<Message>);

impl Conversation {
    pub fn new(messages: Vec<Message>) -> Result<Self, NoUserMessage> {
        let asks_something = |message: &Message| message.role == Role::User && !message.text.trim().is_empty();
        if messages.iter().any(asks_something) { Ok(Self(messages)) } else { Err(NoUserMessage) }
    }

    /// The system messages, joined.
    pub fn instructions(&self) -> Option<String> {
        let rules: Vec<&str> =
            self.0.iter().filter(|message| message.role == Role::System).map(|message| message.text.as_str()).collect();
        (!rules.is_empty()).then(|| rules.join("\n\n"))
    }

    /// Everything except the instructions, as one text. The tools take a single
    /// prompt, so earlier turns are written out with labels.
    pub fn prompt(&self) -> String {
        let turns: Vec<&Message> = self.0.iter().filter(|message| message.role != Role::System).collect();
        match turns.as_slice() {
            [only] if !looks_like_a_command(&only.text) => only.text.clone(),
            _ => labelled_prompt(&turns),
        }
    }
}

/// Some tools run a message starting with `/` as one of their own commands.
fn looks_like_a_command(text: &str) -> bool {
    text.trim_start().starts_with('/')
}

fn labelled_prompt(turns: &[&Message]) -> String {
    let turns: Vec<String> = turns.iter().map(|turn| turn.labelled()).collect();
    format!(
        "The conversation so far:\n\n{}\n\n\
         Write the assistant's next reply. Output only the reply itself.",
        turns.join("\n\n")
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRequest {
    pub choice: ModelChoice,
    pub conversation: Conversation,
}

/// `input` counts everything the model read, cached or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub estimated: bool,
}

impl TokenUsage {
    pub fn reported(input: u64, output: u64) -> Self {
        Self { input, output, estimated: false }
    }

    pub fn estimated_from(prompt: &str, reply: &str) -> Self {
        Self { input: estimate_tokens(prompt), output: estimate_tokens(reply), estimated: true }
    }

    pub fn total(self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

fn estimate_tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(CHARS_PER_TOKEN)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatEvent {
    Text(String),
    /// Always the last event.
    Finished(TokenUsage),
}

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;
