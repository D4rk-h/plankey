//! The web API and the status page.

mod error;
mod openai;
mod status_page;

use std::sync::Arc;
use std::time::Duration;

use async_stream::stream;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Request, State};
use axum::http::header::{AUTHORIZATION, HOST};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router, body::Bytes};
use futures::{Stream, StreamExt};
use serde_json::Value;

use self::error::ApiError;
use self::openai::AnswerFormat;
use crate::application::chat_service::{ChatService, Notice};
use crate::application::ports::{ChatStream, ToolError};
use crate::application::status_service::StatusService;
use crate::domain::chat::ChatEvent;
use crate::domain::key::AppKey;

const LARGEST_REQUEST: usize = 10 * 1024 * 1024;
/// Failures up to this moment get a proper status code. After it the stream starts
/// anyway, because many apps give up on a server that stays silent.
const LONGEST_SILENCE: Duration = Duration::from_secs(15);

struct Web {
    chat: ChatService,
    status: StatusService,
}

pub fn router(chat: ChatService, status: StatusService) -> Router {
    Router::new()
        .route("/v1/chat/completions", post(answer))
        .route("/v1/models", get(models))
        .route("/status.json", get(status_json))
        .route("/", get(status_html))
        .fallback(no_such_page)
        .layer(DefaultBodyLimit::max(LARGEST_REQUEST))
        .layer(middleware::from_fn(only_from_this_pc))
        .with_state(Arc::new(Web { chat, status }))
}

/// A website can point its own name at 127.0.0.1 to read local pages through the
/// visitor's browser. Such requests still carry the website's name.
async fn only_from_this_pc(request: Request, next: Next) -> Response {
    if host(request.headers()).is_some_and(is_this_pc) {
        return next.run(request).await;
    }
    let message = "plankey only answers to 127.0.0.1 and localhost";
    ApiError::new(StatusCode::FORBIDDEN, "wrong_host", message).into_response()
}

fn host(headers: &HeaderMap) -> Option<&str> {
    headers.get(HOST)?.to_str().ok()
}

fn is_this_pc(host: &str) -> bool {
    let is_port = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let name = host.rsplit_once(':').filter(|(_, port)| is_port(port)).map_or(host, |(name, _)| name);
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// The app a request comes from. Checked before the request itself is read.
struct Caller(AppKey);

impl FromRequestParts<Arc<Web>> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, web: &Arc<Web>) -> Result<Self, ApiError> {
        let header = parts.headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok());
        let key = header.and_then(|value| value.strip_prefix("Bearer ")).unwrap_or_default();
        Ok(Self(web.chat.authenticate(key)?))
    }
}

async fn answer(
    State(web): State<Arc<Web>>,
    Caller(app): Caller,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let body = body.map_err(|error| ApiError::new(error.status(), "unreadable_request", error.body_text()))?;
    let call = openai::parse_chat(&body)?;
    let format = AnswerFormat::new(call.request.choice.to_string());
    let chat = web.chat.start(&app, call.request).await?;
    let warnings = warning_headers(&app, &chat.warnings);
    let answer = if call.stream {
        streamed(format, call.include_usage, chat.events).await?
    } else {
        Json(complete(&format, chat.events).await?).into_response()
    };
    Ok((warnings, answer).into_response())
}

fn warning_headers(app: &AppKey, warnings: &[Notice]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for warning in warnings {
        let warning = warning.to_string();
        eprintln!("plankey: {}: {warning}", app.name);
        if let Ok(value) = HeaderValue::from_str(&warning) {
            headers.append("x-plankey-warning", value);
        }
    }
    headers
}

async fn complete(format: &AnswerFormat, mut events: ChatStream) -> Result<Value, ApiError> {
    let mut text = String::new();
    while let Some(event) = events.next().await {
        match event? {
            ChatEvent::Text(more) => text.push_str(&more),
            ChatEvent::Finished(usage) => return Ok(format.complete(&text, usage)),
        }
    }
    Err(ToolError::Failed("the answer ended early".into()).into())
}

async fn streamed(format: AnswerFormat, include_usage: bool, mut events: ChatStream) -> Result<Response, ApiError> {
    let first = match tokio::time::timeout(LONGEST_SILENCE, events.next()).await {
        Ok(Some(Err(error))) => return Err(error.into()),
        Ok(first) => first,
        Err(_still_thinking) => None,
    };
    let events = futures::stream::iter(first).chain(events);
    let lines = answer_lines(format, include_usage, events)
        .map(|line| Ok::<_, std::convert::Infallible>(Event::default().data(line)));
    Ok(Sse::new(lines).keep_alive(KeepAlive::default()).into_response())
}

fn answer_lines(
    format: AnswerFormat,
    include_usage: bool,
    events: impl Stream<Item = Result<ChatEvent, ToolError>>,
) -> impl Stream<Item = String> {
    stream! {
        yield format.opening().to_string();
        for await event in events {
            match event {
                Ok(ChatEvent::Text(text)) => yield format.text(&text).to_string(),
                Ok(ChatEvent::Finished(usage)) => {
                    yield format.closing().to_string();
                    if include_usage {
                        yield format.usage(usage).to_string();
                    }
                    yield "[DONE]".to_owned();
                }
                // No [DONE], so apps can tell that the answer is not complete.
                Err(error) => yield ApiError::from(error).to_json().to_string(),
            }
        }
    }
}

async fn models(State(web): State<Arc<Web>>, _caller: Caller) -> Json<Value> {
    Json(openai::model_list(&web.chat.models().await))
}

async fn status_json(State(web): State<Arc<Web>>) -> Result<Json<Value>, ApiError> {
    Ok(Json(status_page::json(&report(&web).await?)))
}

async fn status_html(State(web): State<Arc<Web>>, headers: HeaderMap) -> Result<Response, ApiError> {
    let address = format!("http://{}/v1", host(&headers).unwrap_or_default());
    Ok(status_page::html(&report(&web).await?, &address).into_response())
}

async fn report(web: &Web) -> Result<crate::application::status_service::StatusReport, ApiError> {
    web.status
        .report()
        .await
        .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "storage_error", error.to_string()))
}

async fn no_such_page(uri: Uri) -> ApiError {
    let message = format!("there is nothing at {}. Apps use /v1/chat/completions and /v1/models", uri.path());
    ApiError::new(StatusCode::NOT_FOUND, "not_found", message)
}

#[cfg(test)]
mod tests;
