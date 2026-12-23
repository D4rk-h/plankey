//! Codex.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;

use super::*;
use crate::application::ports::{ChatTool, ModelCatalog, PlanMeter};
use crate::domain::chat::{ChatRequest, TokenUsage};
use crate::domain::limits::{PlanUsage, UsageWindow};
use crate::domain::model::{ModelRef, ProviderId};
use crate::domain::time::Timestamp;

const NAME: &str = "Codex";

/// Text in, text out: no personal settings, nothing saved, read-only at most.
const ISOLATED: [&str; 16] = [
    "exec",
    "--json",
    "--ephemeral",
    "--ignore-user-config",
    "--ignore-rules",
    "--skip-git-repo-check",
    "--sandbox",
    "read-only",
    "--web-search",
    "disabled",
    "--no-subagents",
    "-c",
    "approval_policy=never",
    "-c",
    "project_doc_max_bytes=0",
    "--color=never",
];

const TURNED_OFF: [&str; 11] = [
    "shell_tool",
    "unified_exec",
    "view_image",
    "image_generation",
    "browser_use",
    "computer_use",
    "apps",
    "plugins",
    "hooks",
    "goals",
    "memories",
];

/// Codex always adds its coding instructions, so say what this really is.
const NOT_CODING: &str = "This is a chat message from an app, not a task in a folder. \
    Do not use tools. Follow the app's instructions below and answer directly.";

const ACCOUNT: u64 = 2;
const RATE_LIMITS: u64 = 3;
const MODELS: u64 = 4;

pub struct Codex {
    runner: Arc<dyn ToolRunner>,
}

impl Codex {
    pub fn new(runner: Arc<dyn ToolRunner>) -> Self {
        Self { runner }
    }

    /// Asks Codex itself, not a model, so this uses none of the plan.
    /// Also checks that Codex is signed in with a plan.
    async fn ask(&self, id: u64, method: &str) -> Result<Value, ToolError> {
        let messages = [
            json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "plankey", "version": env!("CARGO_PKG_VERSION")}}}),
            json!({"method": "initialized"}),
            json!({"id": ACCOUNT, "method": "account/read", "params": {}}),
            json!({"id": id, "method": method, "params": {}}),
        ];
        let lines = self
            .runner
            .run(Invocation {
                program: "codex",
                args: strings(&["app-server"]),
                stdin: json_lines(&messages),
                keep_stdin_open: true,
                ..Invocation::default()
            })
            .await?;

        // Answers can arrive in any order.
        let mut answers = BTreeMap::new();
        let mut answers = find_answer(lines, NAME, |line| {
            let answered = line["id"].as_u64()?;
            answers.insert(answered, line);
            let complete = answers.contains_key(&ACCOUNT) && answers.contains_key(&id);
            complete.then(|| Ok(std::mem::take(&mut answers)))
        })
        .await?;

        require_plan(&answers[&ACCOUNT]["result"]["account"])?;
        let mut answer = answers.remove(&id).unwrap_or_default();
        match answer["error"]["message"].as_str() {
            Some(reason) => Err(failed(reason)),
            None => Ok(answer["result"].take()),
        }
    }
}

fn require_plan(account: &Value) -> Result<(), ToolError> {
    let reason = match account["type"].as_str() {
        Some("chatgpt") => return Ok(()),
        Some(_) => {
            "Codex is signed in with a pay-per-use key. Run: codex logout, then codex login, and choose Sign in with ChatGPT"
        }
        None => "Codex is not signed in. Run: codex login, and choose Sign in with ChatGPT",
    };
    Err(ToolError::NotOnAPlan(reason.into()))
}

#[async_trait]
impl ChatTool for Codex {
    async fn start(&self, request: &ChatRequest) -> Result<ChatStream, ToolError> {
        let mut args = strings(&ISOLATED);
        for feature in TURNED_OFF {
            args.extend(strings(&["--disable", feature]));
        }
        args.extend(strings(&["--model", request.choice.model.name()]));
        if let Some(effort) = request.choice.effort {
            args.extend(strings(&["--effort", effort.as_str()]));
        }
        args.push("-".into());

        let conversation = &request.conversation;
        let instructions = conversation.instructions().unwrap_or_else(|| DEFAULT_INSTRUCTIONS.into());
        let run = Invocation {
            program: "codex",
            args,
            stdin: format!("{NOT_CODING}\n\n{instructions}\n\n{}", conversation.prompt()),
            ..Invocation::default()
        };
        Ok(chat_events(self.runner.run(run).await?, Reader::default()))
    }
}

#[async_trait]
impl PlanMeter for Codex {
    async fn read(&self) -> Result<PlanUsage, ToolError> {
        let answer = self.ask(RATE_LIMITS, "account/rateLimits/read").await?;
        let limits = &answer["rateLimits"];
        let windows: Vec<UsageWindow> =
            ["primary", "secondary"].iter().filter_map(|name| usage_window(&limits[name])).collect();
        if windows.is_empty() {
            return Err(failed("it did not say how much of the plan is used, so nothing was sent"));
        }
        Ok(PlanUsage::Measured(windows))
    }
}

#[async_trait]
impl ModelCatalog for Codex {
    async fn models(&self) -> Result<Vec<ModelRef>, ToolError> {
        let answer = self.ask(MODELS, "model/list").await?;
        let models = answer["data"].as_array().map(Vec::as_slice).unwrap_or_default();
        Ok(models
            .iter()
            .filter(|model| model["hidden"] != true)
            .filter_map(|model| ModelRef::new(ProviderId::Codex, model["id"].as_str()?).ok())
            .collect())
    }
}

fn usage_window(window: &Value) -> Option<UsageWindow> {
    Some(UsageWindow {
        used_percent: window["usedPercent"].as_f64()?,
        label: window_label(window["windowDurationMins"].as_u64()),
        resets_at: window["resetsAt"].as_i64().map(Timestamp::from_unix_seconds),
    })
}

fn window_label(minutes: Option<u64>) -> String {
    match minutes {
        None => "plan".into(),
        Some(10_080) => "weekly".into(),
        Some(minutes) if minutes % 60 == 0 => format!("{}-hour", minutes / 60),
        Some(minutes) => format!("{minutes}-minute"),
    }
}

fn failed(reason: &str) -> ToolError {
    ToolError::Failed(format!("{NAME}: {reason}"))
}

/// Codex may say something before its answer, so only the last message counts.
#[derive(Default)]
struct Reader {
    last_message: Option<String>,
}

impl OutputReader for Reader {
    fn read(&mut self, line: &Value) -> Result<Vec<ChatEvent>, ToolError> {
        match line["type"].as_str() {
            Some("item.completed") if line["item"]["type"] == "agent_message" => {
                self.last_message = line["item"]["text"].as_str().map(str::to_owned);
                Ok(vec![])
            }
            Some("turn.completed") => {
                let usage = &line["usage"];
                let usage = TokenUsage::reported(count(usage, "input_tokens"), count(usage, "output_tokens"));
                let answer = self.last_message.take().map(ChatEvent::Text);
                Ok(answer.into_iter().chain([ChatEvent::Finished(usage)]).collect())
            }
            Some("turn.failed") => Err(failed(line["error"]["message"].as_str().unwrap_or("the request failed"))),
            _ => Ok(vec![]),
        }
    }
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
