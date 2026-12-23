//! Claude Code.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;

use super::*;
use crate::application::ports::{ChatTool, ModelCatalog, PlanMeter};
use crate::domain::chat::{ChatRequest, TokenUsage};
use crate::domain::limits::{PlanUsage, UsageWindow};
use crate::domain::model::{ModelRef, ProviderId};
use crate::domain::time::Timestamp;

const NAME: &str = "Claude Code";

/// No tools, no personal settings, nothing saved.
const ISOLATED: [&str; 11] = [
    "--safe-mode",
    "--strict-mcp-config",
    "--setting-sources",
    "",
    "--tools",
    "",
    "--disable-slash-commands",
    "--no-session-persistence",
    "--settings",
    "settings.json",
    "--verbose",
];

/// Claude Code reads files named with `@path` in a message even with its tools
/// off. Denying `Read` stops that, and so does the variable below; both are used.
const NO_FILES: &str = r#"{"permissions":{"deny":["Read"]}}"#;
const NO_ATTACHMENTS: (&str, &str) = ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1");

/// Limits for a single model family count for every model: stopping a little
/// early is better than running into paid credits.
const WINDOWS: [(&str, &str); 4] = [
    ("five_hour", "5-hour"),
    ("seven_day", "weekly"),
    ("seven_day_opus", "weekly Opus"),
    ("seven_day_sonnet", "weekly Sonnet"),
];

pub struct Claude {
    runner: Arc<dyn ToolRunner>,
}

impl Claude {
    pub fn new(runner: Arc<dyn ToolRunner>) -> Self {
        Self { runner }
    }

    fn invocation(args: &[&str]) -> Invocation {
        Invocation {
            program: "claude",
            args: strings(&[&["-p", "--output-format", "stream-json"], &ISOLATED[..], args].concat()),
            env: vec![(NO_ATTACHMENTS.0, NO_ATTACHMENTS.1.into())],
            files: vec![("settings.json", NO_FILES.into())],
            ..Invocation::default()
        }
    }

    /// Asks Claude Code itself, not a model, so this uses none of the plan.
    async fn ask(&self, id: &str, request: Value) -> Result<Value, ToolError> {
        let hello = json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize"}});
        let question = json!({"type": "control_request", "request_id": id, "request": request});
        let messages = if id == "init" { vec![hello] } else { vec![hello, question] };
        let lines = self
            .runner
            .run(Invocation {
                stdin: json_lines(&messages),
                keep_stdin_open: true,
                ..Self::invocation(&["--input-format", "stream-json"])
            })
            .await?;
        find_answer(lines, NAME, |line| {
            let response = &line["response"];
            if line["type"] != "control_response" || response["request_id"] != id {
                return None;
            }
            Some(match response["subtype"].as_str() {
                Some("success") => Ok(response["response"].clone()),
                _ => Err(failed(response["error"].as_str().unwrap_or("it refused to answer"))),
            })
        })
        .await
    }
}

#[async_trait]
impl ChatTool for Claude {
    async fn start(&self, request: &ChatRequest) -> Result<ChatStream, ToolError> {
        let mut run = Self::invocation(&[
            "--include-partial-messages",
            "--model",
            request.choice.model.name(),
            "--system-prompt-file",
            "instructions.md",
        ]);
        if let Some(effort) = request.choice.effort {
            run.args.extend(strings(&["--effort", effort.as_str()]));
        }
        let instructions = request.conversation.instructions();
        run.files.push(("instructions.md", instructions.unwrap_or_else(|| DEFAULT_INSTRUCTIONS.into())));
        run.stdin = request.conversation.prompt();
        Ok(chat_events(self.runner.run(run).await?, Reader::default()))
    }
}

#[async_trait]
impl PlanMeter for Claude {
    async fn read(&self) -> Result<PlanUsage, ToolError> {
        let usage = self.ask("usage", json!({"subtype": "get_usage", "skip_behaviors": true})).await?;
        if usage["subscription_type"].is_null() {
            return Err(ToolError::NotOnAPlan(
                "Claude Code is not signed in with a Claude plan. Run: claude auth login".into(),
            ));
        }
        let windows: Vec<UsageWindow> =
            WINDOWS.iter().filter_map(|(field, label)| usage_window(&usage["rate_limits"][field], label)).collect();
        if windows.is_empty() {
            return Err(failed("it did not say how much of the plan is used, so nothing was sent"));
        }
        Ok(PlanUsage::Measured(windows))
    }
}

#[async_trait]
impl ModelCatalog for Claude {
    async fn models(&self) -> Result<Vec<ModelRef>, ToolError> {
        let hello = self.ask("init", Value::Null).await?;
        let models = hello["models"].as_array().map(Vec::as_slice).unwrap_or_default();
        Ok(models
            .iter()
            .filter_map(|model| model["value"].as_str())
            .filter(|name| *name != "default")
            .filter_map(|name| ModelRef::new(ProviderId::Claude, name).ok())
            .collect())
    }
}

fn usage_window(window: &Value, label: &str) -> Option<UsageWindow> {
    let used_percent = window["utilization_precise"].as_f64().or_else(|| window["utilization"].as_f64())?;
    let resets_at = window["resets_at"]
        .as_str()
        .and_then(|text| text.parse::<jiff::Timestamp>().ok())
        .map(|time| Timestamp::from_unix_seconds(time.as_second()));
    Some(UsageWindow { label: label.into(), used_percent, resets_at })
}

fn failed(reason: &str) -> ToolError {
    ToolError::Failed(format!("{NAME}: {reason}"))
}

#[derive(Default)]
struct Reader {
    streamed_text: bool,
}

impl OutputReader for Reader {
    fn read(&mut self, line: &Value) -> Result<Vec<ChatEvent>, ToolError> {
        match line["type"].as_str() {
            Some("stream_event") => Ok(self.delta(&line["event"]).into_iter().collect()),
            Some("result") => self.result(line),
            _ => Ok(vec![]),
        }
    }
}

impl Reader {
    fn delta(&mut self, event: &Value) -> Option<ChatEvent> {
        let delta = &event["delta"];
        if event["type"] != "content_block_delta" || delta["type"] != "text_delta" {
            return None;
        }
        self.streamed_text = true;
        Some(ChatEvent::Text(delta["text"].as_str()?.into()))
    }

    fn result(&self, line: &Value) -> Result<Vec<ChatEvent>, ToolError> {
        let text = line["result"].as_str().filter(|text| !text.is_empty());
        if line["is_error"] == true {
            let kind = line["subtype"].as_str().unwrap_or("unknown error");
            return Err(failed(text.unwrap_or(kind)));
        }
        let usage = &line["usage"];
        let input = count(usage, "input_tokens")
            + count(usage, "cache_creation_input_tokens")
            + count(usage, "cache_read_input_tokens");
        let unstreamed = text.filter(|_| !self.streamed_text).map(|text| ChatEvent::Text(text.into()));
        let finished = ChatEvent::Finished(TokenUsage::reported(input, count(usage, "output_tokens")));
        Ok(unstreamed.into_iter().chain([finished]).collect())
    }
}

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
