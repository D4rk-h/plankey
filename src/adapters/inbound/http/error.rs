//! Errors in the shape OpenAI clients understand.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::application::chat_service::ChatError;
use crate::application::ports::ToolError;

#[derive(Debug)]
pub(super) struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into() }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }

    pub fn to_json(&self) -> Value {
        let kind = if self.status.is_server_error() { "api_error" } else { "invalid_request_error" };
        json!({"error": {"message": self.message, "type": kind, "param": null, "code": self.code}})
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        // Official OpenAI clients repeat failed requests by themselves. Here that
        // could spend the plan several times for a single question.
        let no_retry = [("x-should-retry", "false")];
        (self.status, no_retry, Json(self.to_json())).into_response()
    }
}

impl From<ChatError> for ApiError {
    fn from(error: ChatError) -> Self {
        let message = error.to_string();
        match error {
            ChatError::UnknownKey => Self::new(StatusCode::UNAUTHORIZED, "invalid_api_key", message),
            ChatError::LimitReached { .. } => Self::new(StatusCode::TOO_MANY_REQUESTS, "limit_reached", message),
            ChatError::Store(_) => Self::new(StatusCode::INTERNAL_SERVER_ERROR, "storage_error", message),
            ChatError::Tool(error) => error.into(),
        }
    }
}

impl From<ToolError> for ApiError {
    fn from(error: ToolError) -> Self {
        let (status, code) = match error {
            ToolError::NotInstalled(_) => (StatusCode::SERVICE_UNAVAILABLE, "tool_not_installed"),
            ToolError::NotOnAPlan(_) => (StatusCode::SERVICE_UNAVAILABLE, "not_on_a_plan"),
            ToolError::ModelNotAllowed(_) => (StatusCode::BAD_REQUEST, "model_not_allowed"),
            ToolError::Failed(_) => (StatusCode::BAD_GATEWAY, "tool_failed"),
            ToolError::TimedOut(_) => (StatusCode::GATEWAY_TIMEOUT, "timed_out"),
        };
        Self::new(status, code, error.to_string())
    }
}
