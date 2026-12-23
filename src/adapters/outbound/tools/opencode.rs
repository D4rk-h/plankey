//! OpenCode.

use std::sync::Arc;

use async_trait::async_trait;
use futures::TryStreamExt;
use serde_json::json;

use super::*;
use crate::application::ports::{ChatTool, ModelCatalog, PlanMeter};
use crate::domain::chat::{ChatRequest, TokenUsage};
use crate::domain::limits::PlanUsage;
use crate::domain::model::{ModelRef, ProviderId};

const PROGRAM: &str = "opencode";
const AGENT: &str = "plankey";

/// Without these, OpenCode adds personal and project instructions to prompts.
const NO_PERSONAL_FILES: [&str; 3] =
    ["OPENCODE_DISABLE_CLAUDE_CODE", "OPENCODE_DISABLE_PROJECT_CONFIG", "OPENCODE_DISABLE_AUTOUPDATE"];

pub struct OpenCode {
    runner: Arc<dyn ToolRunner>,
    /// OpenCode can hold logins that charge per request, so providers are opt-in.
    allowed_providers: Vec<String>,
}

impl OpenCode {
    pub fn new(runner: Arc<dyn ToolRunner>, allowed_providers: Vec<String>) -> Self {
        Self { runner, allowed_providers }
    }

    fn allows(&self, name: &str) -> bool {
        let provider = provider_of(name);
        self.allowed_providers.iter().any(|allowed| allowed == provider)
    }
}

fn provider_of(name: &str) -> &str {
    name.split('/').next().unwrap_or(name)
}

fn config() -> String {
    let nothing_allowed = json!({"*": "deny"});
    json!({
        "share": "disabled",
        "snapshot": false,
        "permission": nothing_allowed,
        "agent": {
            AGENT: {
                "mode": "primary",
                "prompt": "{file:./instructions.md}",
                "permission": nothing_allowed,
            }
        }
    })
    .to_string()
}

#[async_trait]
impl ChatTool for OpenCode {
    async fn start(&self, request: &ChatRequest) -> Result<ChatStream, ToolError> {
        let name = request.choice.model.name();
        if !self.allows(name) {
            let provider = provider_of(name);
            return Err(ToolError::ModelNotAllowed(format!(
                "OpenCode's \"{provider}\" provider may charge per request, so it is off. \
                 To allow it, add \"{provider}\" to opencode_providers in config.toml"
            )));
        }

        let mut args =
            strings(&["run", "--pure", "--format", "json", "--title", AGENT, "--agent", AGENT, "--model", name]);
        if let Some(effort) = request.choice.effort {
            args.extend(strings(&["--variant", effort.as_str()]));
        }
        let mut env: Vec<_> = NO_PERSONAL_FILES.iter().map(|name| (*name, "1".to_owned())).collect();
        env.push(("OPENCODE_CONFIG_CONTENT", config()));

        let instructions = request.conversation.instructions();
        let run = Invocation {
            program: PROGRAM,
            args,
            env,
            files: vec![("instructions.md", instructions.unwrap_or_else(|| DEFAULT_INSTRUCTIONS.into()))],
            stdin: request.conversation.prompt(),
            keep_stdin_open: false,
        };
        Ok(chat_events(self.runner.run(run).await?, Reader::default()))
    }
}

#[async_trait]
impl PlanMeter for OpenCode {
    async fn read(&self) -> Result<PlanUsage, ToolError> {
        self.runner.require(PROGRAM).map(|()| PlanUsage::NotReported)
    }
}

#[async_trait]
impl ModelCatalog for OpenCode {
    async fn models(&self) -> Result<Vec<ModelRef>, ToolError> {
        let run = Invocation { program: PROGRAM, args: strings(&["models"]), ..Invocation::default() };
        let names: Vec<String> = answer_in_time(self.runner.run(run).await?.try_collect()).await?;
        Ok(names
            .iter()
            .filter(|name| self.allows(name))
            .filter_map(|name| ModelRef::new(ProviderId::OpenCode, name).ok())
            .collect())
    }
}

#[derive(Default)]
struct Reader {
    input: u64,
    output: u64,
}

impl OutputReader for Reader {
    fn read(&mut self, line: &Value) -> Result<Vec<ChatEvent>, ToolError> {
        let part = &line["part"];
        match line["type"].as_str() {
            Some("text") => Ok(part["text"].as_str().map(|text| ChatEvent::Text(text.into())).into_iter().collect()),
            Some("step_finish") => {
                let (tokens, cache) = (&part["tokens"], &part["tokens"]["cache"]);
                self.input += count(tokens, "input") + count(cache, "read") + count(cache, "write");
                self.output += count(tokens, "output") + count(tokens, "reasoning");
                let more_steps_follow = part["reason"] == "tool-calls";
                let finished = ChatEvent::Finished(TokenUsage::reported(self.input, self.output));
                Ok(if more_steps_follow { vec![] } else { vec![finished] })
            }
            Some("error") => {
                let error = &line["error"];
                let reason = error["data"]["message"].as_str().or_else(|| error["name"].as_str());
                Err(ToolError::Failed(format!("OpenCode: {}", reason.unwrap_or("the request failed"))))
            }
            _ => Ok(vec![]),
        }
    }
}

#[cfg(test)]
#[path = "opencode_tests.rs"]
mod tests;
