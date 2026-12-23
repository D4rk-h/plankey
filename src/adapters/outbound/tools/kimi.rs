//! Kimi Code.

use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::application::ports::{ChatTool, ModelCatalog, PlanMeter};
use crate::domain::chat::{ChatRequest, TokenUsage};
use crate::domain::limits::PlanUsage;
use crate::domain::model::{ModelRef, ProviderId};

const PROGRAM: &str = "kimi";

/// Models that come with the Kimi Code membership. Always asking for
/// `kimi-code/...` keeps other, pay-per-use providers in Kimi's settings out of reach.
const MEMBERSHIP_MODELS: [&str; 3] = ["k3", "kimi-for-coding", "kimi-for-coding-highspeed"];

/// The conversation goes in the agent file: command-line arguments have a length
/// limit on Windows and are visible to other programs.
const AGENT_HEADER: &str = "---\n\
    name: plankey\n\
    description: Answers one message without tools\n\
    override: true\n\
    tools: []\n\
    ---\n";
const REPLY: &str =
    "Reply to the message or conversation at the end of your instructions. Output only the reply itself.";

/// Kimi Code replaces `${name}` in agent files, for example with its own hidden
/// instructions. An invisible character in between keeps such text as it is.
const VARIABLE: &str = "${";
const SHIELDED_VARIABLE: &str = "$\u{2060}{";

pub struct Kimi {
    runner: Arc<dyn ToolRunner>,
}

impl Kimi {
    pub fn new(runner: Arc<dyn ToolRunner>) -> Self {
        Self { runner }
    }
}

#[async_trait]
impl ChatTool for Kimi {
    async fn start(&self, request: &ChatRequest) -> Result<ChatStream, ToolError> {
        let conversation = &request.conversation;
        let instructions = conversation.instructions().unwrap_or_else(|| DEFAULT_INSTRUCTIONS.into());
        let text = format!("{instructions}\n\n{}\n", conversation.prompt());

        let mut env = vec![("KIMI_CODE_NO_AUTO_UPDATE", "1".to_owned())];
        if let Some(effort) = request.choice.effort {
            env.push(("KIMI_MODEL_THINKING_EFFORT", effort.as_str().into()));
        }
        let model = format!("kimi-code/{}", request.choice.model.name());
        let run = Invocation {
            program: PROGRAM,
            args: strings(&[
                "--output-format",
                "stream-json",
                "--agent-file",
                "agent.md",
                "--model",
                &model,
                "-p",
                REPLY,
            ]),
            env,
            files: vec![("agent.md", format!("{AGENT_HEADER}{}", text.replace(VARIABLE, SHIELDED_VARIABLE)))],
            ..Invocation::default()
        };
        Ok(chat_events(self.runner.run(run).await?, Reader { prompt: text, answer: None }))
    }
}

#[async_trait]
impl PlanMeter for Kimi {
    async fn read(&self) -> Result<PlanUsage, ToolError> {
        self.runner.require(PROGRAM).map(|()| PlanUsage::NotReported)
    }
}

#[async_trait]
impl ModelCatalog for Kimi {
    async fn models(&self) -> Result<Vec<ModelRef>, ToolError> {
        self.runner.require(PROGRAM)?;
        Ok(MEMBERSHIP_MODELS.iter().filter_map(|name| ModelRef::new(ProviderId::Kimi, name).ok()).collect())
    }
}

/// Kimi Code prints whole messages and no token counts.
struct Reader {
    prompt: String,
    answer: Option<String>,
}

impl OutputReader for Reader {
    fn read(&mut self, line: &Value) -> Result<Vec<ChatEvent>, ToolError> {
        if line["role"] == "assistant" {
            if let Some(text) = line["content"].as_str() {
                self.answer = Some(text.replace(SHIELDED_VARIABLE, VARIABLE));
            }
            return Ok(vec![]);
        }
        if line["type"] != "session.resume_hint" {
            return Ok(vec![]);
        }
        let answer =
            self.answer.take().ok_or_else(|| ToolError::Failed("Kimi Code finished without an answer".into()))?;
        let usage = TokenUsage::estimated_from(&self.prompt, &answer);
        Ok(vec![ChatEvent::Text(answer), ChatEvent::Finished(usage)])
    }
}

#[cfg(test)]
#[path = "kimi_tests.rs"]
mod tests;
