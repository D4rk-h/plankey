//! OpenAI's chat format, in both directions.

use serde_json::{Value, json};

use super::error::ApiError;
use crate::domain::chat::{ChatRequest, Conversation, Message, Role, TokenUsage};
use crate::domain::model::{ModelChoice, ModelRef};

#[derive(Debug)]
pub(super) struct ChatCall {
    pub request: ChatRequest,
    pub stream: bool,
    pub include_usage: bool,
}

/// Settings the tools have no equivalent for, such as `temperature`, are ignored.
/// Anything that would change what the answer is made of is refused.
pub(super) fn parse_chat(body: &[u8]) -> Result<ChatCall, ApiError> {
    let body: Value = serde_json::from_slice(body)
        .map_err(|error| ApiError::bad_request(format!("this is not valid JSON: {error}")))?;
    refuse_unsupported(&body)?;
    let request = ChatRequest { choice: parse_choice(&body)?, conversation: parse_conversation(&body)? };
    Ok(ChatCall {
        request,
        stream: body["stream"] == true,
        include_usage: body["stream_options"]["include_usage"] == true,
    })
}

fn refuse_unsupported(body: &Value) -> Result<(), ApiError> {
    for field in ["tools", "functions"] {
        if body[field].as_array().is_some_and(|list| !list.is_empty()) {
            return Err(ApiError::bad_request(format!("\"{field}\" is not supported: plankey only passes text")));
        }
    }
    if body["n"].as_u64().is_some_and(|n| n != 1) {
        return Err(ApiError::bad_request("\"n\" can only be 1"));
    }
    match body["response_format"]["type"].as_str() {
        None | Some("text") => Ok(()),
        Some(other) => Err(ApiError::bad_request(format!(
            "response_format \"{other}\" is not supported. Ask for the format in a message instead"
        ))),
    }
}

fn parse_choice(body: &Value) -> Result<ModelChoice, ApiError> {
    let model = body["model"]
        .as_str()
        .ok_or_else(|| ApiError::bad_request("\"model\" must be text, for example claude/sonnet"))?;
    let mut choice: ModelChoice = model.parse().map_err(invalid)?;
    if let Some(effort) = body["reasoning_effort"].as_str() {
        choice.effort = Some(effort.parse().map_err(invalid)?);
    }
    Ok(choice)
}

fn parse_conversation(body: &Value) -> Result<Conversation, ApiError> {
    let messages = body["messages"].as_array().ok_or_else(|| ApiError::bad_request("\"messages\" must be a list"))?;
    let messages = messages.iter().filter_map(|message| parse_message(message).transpose());
    Conversation::new(messages.collect::<Result<_, _>>()?).map_err(invalid)
}

/// `None` for a message without content, which assistants can have.
fn parse_message(message: &Value) -> Result<Option<Message>, ApiError> {
    let role = match message["role"].as_str() {
        Some("system" | "developer") => Role::System,
        Some("user") => Role::User,
        Some("assistant") => Role::Assistant,
        other => {
            let other = other.unwrap_or("nothing");
            return Err(ApiError::bad_request(format!(
                "a message role can be system, developer, user or assistant, not {other}"
            )));
        }
    };
    let text = match &message["content"] {
        Value::Null => return Ok(None),
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(text_of).collect::<Result<Vec<_>, _>>()?.join("\n"),
        _ => return Err(ApiError::bad_request("message content must be text")),
    };
    Ok(Some(Message::new(role, text)))
}

fn text_of(part: &Value) -> Result<&str, ApiError> {
    part["text"].as_str().filter(|_| part["type"] == "text").ok_or_else(|| {
        let kind = part["type"].as_str().unwrap_or("unknown");
        ApiError::bad_request(format!("message content of type \"{kind}\" is not supported, only text"))
    })
}

fn invalid(error: impl std::error::Error) -> ApiError {
    ApiError::bad_request(error.to_string())
}

/// What all parts of one answer have in common.
pub(super) struct AnswerFormat {
    id: String,
    created: i64,
    model: String,
}

impl AnswerFormat {
    pub fn new(model: String) -> Self {
        let now = jiff::Timestamp::now();
        Self { id: format!("chatcmpl-{:x}", now.as_nanosecond()), created: now.as_second(), model }
    }

    pub fn complete(&self, text: &str, usage: TokenUsage) -> Value {
        let message = json!({"role": "assistant", "content": text, "refusal": null});
        let choice = json!({"index": 0, "message": message, "logprobs": null, "finish_reason": "stop"});
        let mut answer = self.envelope("chat.completion", json!([choice]));
        answer["usage"] = usage_json(usage);
        answer
    }

    pub fn opening(&self) -> Value {
        self.chunk(json!({"role": "assistant", "content": ""}), Value::Null)
    }

    pub fn text(&self, text: &str) -> Value {
        self.chunk(json!({"content": text}), Value::Null)
    }

    pub fn closing(&self) -> Value {
        self.chunk(json!({}), "stop".into())
    }

    pub fn usage(&self, usage: TokenUsage) -> Value {
        let mut chunk = self.envelope("chat.completion.chunk", json!([]));
        chunk["usage"] = usage_json(usage);
        chunk
    }

    fn chunk(&self, delta: Value, finish_reason: Value) -> Value {
        let choice = json!({"index": 0, "delta": delta, "logprobs": null, "finish_reason": finish_reason});
        self.envelope("chat.completion.chunk", json!([choice]))
    }

    fn envelope(&self, object: &str, choices: Value) -> Value {
        json!({"id": self.id, "object": object, "created": self.created, "model": self.model, "choices": choices})
    }
}

fn usage_json(usage: TokenUsage) -> Value {
    json!({"prompt_tokens": usage.input, "completion_tokens": usage.output, "total_tokens": usage.total()})
}

pub(super) fn model_list(models: &[ModelRef]) -> Value {
    let entry = |model: &ModelRef| json!({"id": model.to_string(), "object": "model", "created": 0, "owned_by": model.provider().as_str()});
    json!({"object": "list", "data": models.iter().map(entry).collect::<Vec<_>>()})
}
