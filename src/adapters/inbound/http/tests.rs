use axum::body::Body;
use axum::http::Request;
use axum::response::Response;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::application::chat_service::ChatParts;
use crate::application::fakes::*;
use crate::application::ports::{KeyStore, ToolError};
use crate::application::status_service::StatusParts;
use crate::domain::chat::{ChatEvent, TokenUsage};
use crate::domain::key::TokenCaps;
use crate::domain::limits::PlanUsage;

struct World {
    tool: Arc<ScriptedTool>,
    router: Router,
}

fn world(tool: ScriptedTool) -> World {
    let tool = Arc::new(tool);
    let keys = Arc::new(MemoryKeys::default());
    keys.replace_all(&[app("notes", TokenCaps::default())]).unwrap();
    let ledger = Arc::new(MemoryLedger::default());
    let chat = ChatService::new(ChatParts {
        tools: toolbox(&tool),
        keys: keys.clone(),
        secrets: Arc::new(PlainSecrets),
        ledger: ledger.clone(),
        clock: FakeClock::new(),
        plan_policy: policy(95.0),
        app_policy: policy(100.0),
        max_parallel: 4,
    });
    let status = StatusService::new(StatusParts {
        tools: toolbox(&tool),
        keys,
        ledger,
        clock: FakeClock::new(),
        plan_policy: policy(95.0),
        app_policy: policy(100.0),
    });
    World { tool, router: router(chat, status) }
}

fn failing(error: ToolError) -> ScriptedTool {
    ScriptedTool::saying(vec![Err(error)])
}

fn hello() -> Value {
    json!({"model": "claude/sonnet", "messages": [{"role": "user", "content": "Hi"}]})
}

fn hello_with(extra: Value) -> Value {
    let mut body = hello();
    body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    body
}

fn request(method: &str, path: &str) -> axum::http::request::Builder {
    Request::builder().method(method).uri(path).header("host", "127.0.0.1:8787")
}

impl World {
    async fn send(&self, request: Request<Body>) -> Response {
        self.router.clone().oneshot(request).await.unwrap()
    }

    async fn chat(&self, body: Value) -> Response {
        let request = request("POST", "/v1/chat/completions").header("authorization", "Bearer sk-notes");
        self.send(request.body(Body::from(body.to_string())).unwrap()).await
    }

    async fn get(&self, path: &str) -> Response {
        self.send(request("GET", path).body(Body::empty()).unwrap()).await
    }
}

async fn text(response: Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn json_of(response: Response) -> Value {
    serde_json::from_str(&text(response).await).unwrap()
}

/// The `data:` lines of a streamed answer.
async fn data(response: Response) -> Vec<String> {
    let text = text(response).await;
    text.lines().filter_map(|line| line.strip_prefix("data: ")).map(str::to_owned).collect()
}

#[tokio::test]
async fn an_app_gets_a_complete_answer() {
    let response = world(ScriptedTool::answering()).chat(hello()).await;
    assert_eq!(response.status(), 200);
    let answer = json_of(response).await;
    assert_eq!(answer["object"], "chat.completion");
    assert_eq!(answer["model"], "claude/sonnet");
    let choice = &answer["choices"][0];
    assert_eq!(choice["message"], json!({"role": "assistant", "content": "Hello", "refusal": null}));
    assert_eq!(choice["finish_reason"], "stop");
    assert_eq!(answer["usage"], json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120}));
    assert!(answer["id"].as_str().unwrap().starts_with("chatcmpl-"));
}

#[tokio::test]
async fn an_app_can_have_the_answer_streamed() {
    let response = world(ScriptedTool::answering()).chat(hello_with(json!({"stream": true}))).await;
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let mut data = data(response).await;
    assert_eq!(data.pop().unwrap(), "[DONE]");
    let chunks: Vec<Value> = data.iter().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(chunks[0]["choices"][0]["delta"]["role"], "assistant");
    let answer: String = chunks.iter().filter_map(|chunk| chunk["choices"][0]["delta"]["content"].as_str()).collect();
    assert_eq!(answer, "Hello");
    assert_eq!(chunks.last().unwrap()["choices"][0]["finish_reason"], "stop");
    assert!(chunks.iter().all(|chunk| chunk["object"] == "chat.completion.chunk" && chunk["id"] == chunks[0]["id"]));
    assert!(chunks.iter().all(|chunk| chunk["usage"].is_null()), "usage was not asked for");
}

#[tokio::test]
async fn a_stream_reports_usage_when_asked() {
    let body = hello_with(json!({"stream": true, "stream_options": {"include_usage": true}}));
    let data = data(world(ScriptedTool::answering()).chat(body).await).await;
    let last: Value = serde_json::from_str(&data[data.len() - 2]).unwrap();
    assert_eq!(last["usage"]["total_tokens"], 120);
    assert_eq!(last["choices"], json!([]));
}

#[tokio::test]
async fn a_wrong_or_missing_key_is_refused_before_anything_else() {
    let world = world(ScriptedTool::answering());
    for authorization in ["Bearer sk-wrong", "Bearer ", "sk-notes", "Basic sk-notes"] {
        let request = request("POST", "/v1/chat/completions").header("authorization", authorization);
        let response = world.send(request.body(Body::from("not even json")).unwrap()).await;
        assert_eq!(response.status(), 401, "{authorization}");
        assert_eq!(json_of(response).await["error"]["code"], "invalid_api_key");
    }
    assert_eq!(world.get("/v1/models").await.status(), 401);
    assert_eq!(world.tool.was_asked(), 0);
}

#[tokio::test]
async fn the_effort_can_be_a_setting_or_part_of_the_model_name() {
    let world = world(ScriptedTool::answering());
    world.chat(hello_with(json!({"model": "claude/sonnet@low"}))).await;
    world.chat(hello_with(json!({"reasoning_effort": "high"}))).await;
    world.chat(hello_with(json!({"model": "claude/sonnet@low", "reasoning_effort": "max"}))).await;
    let requests = world.tool.requests.lock().unwrap();
    let choices: Vec<String> = requests.iter().map(|request| request.choice.to_string()).collect();
    assert_eq!(choices, ["claude/sonnet@low", "claude/sonnet@high", "claude/sonnet@max"]);
}

#[tokio::test]
async fn every_kind_of_text_message_is_understood() {
    let world = world(ScriptedTool::answering());
    let parts = json!([{"type": "text", "text": "one"}, {"type": "text", "text": "two"}]);
    let messages = json!([
        {"role": "system", "content": "Be brief"},
        {"role": "developer", "content": "Be kind"},
        {"role": "user", "content": parts},
        {"role": "assistant", "content": "ok"},
        {"role": "assistant", "content": null},
        {"role": "user", "content": "Bye"},
    ]);
    assert_eq!(world.chat(hello_with(json!({"messages": messages}))).await.status(), 200);
    let conversation = world.tool.requests.lock().unwrap()[0].conversation.clone();
    assert_eq!(conversation.instructions().unwrap(), "Be brief\n\nBe kind");
    let prompt = conversation.prompt();
    assert!(prompt.contains("one\ntwo") && prompt.contains("ok") && prompt.contains("Bye"), "{prompt}");
}

#[tokio::test]
async fn what_cannot_be_done_is_refused_instead_of_ignored() {
    let world = world(ScriptedTool::answering());
    let image = json!([{"role": "user", "content": [{"type": "image_url", "image_url": {"url": "x"}}]}]);
    let cases = [
        (json!({"tools": [{"type": "function"}]}), "tools"),
        (json!({"n": 2}), "n"),
        (json!({"response_format": {"type": "json_schema"}}), "response_format"),
        (json!({"messages": image}), "image_url"),
        (json!({"messages": [{"role": "tool", "content": "x"}]}), "tool"),
        (json!({"messages": []}), "message"),
        (json!({"model": "gpt-4"}), "gpt-4"),
        (json!({"model": "claude/--settings"}), "--settings"),
        (json!({"reasoning_effort": "huge"}), "huge"),
        (json!({"model": 5}), "model"),
    ];
    for (change, hint) in cases {
        let response = world.chat(hello_with(change.clone())).await;
        assert_eq!(response.status(), 400, "{change}");
        let error = json_of(response).await["error"].clone();
        assert_eq!(error["type"], "invalid_request_error");
        assert!(error["message"].as_str().unwrap().contains(hint), "{change}: {error}");
    }
    assert_eq!(world.tool.was_asked(), 0);
}

#[tokio::test]
async fn settings_that_make_no_difference_are_accepted() {
    let harmless = json!({"temperature": 0.2, "max_tokens": 50, "top_p": 1, "tools": [], "n": 1, "stream": null,
        "response_format": {"type": "text"}, "reasoning_effort": null, "user": "x", "stream_options": null});
    assert_eq!(world(ScriptedTool::answering()).chat(hello_with(harmless)).await.status(), 200);
}

#[tokio::test]
async fn reaching_a_limit_is_a_429_that_apps_do_not_retry() {
    let full = PlanUsage::Measured(vec![window("weekly", 99.0)]);
    let response = world(ScriptedTool::answering().with_usage(Ok(full))).chat(hello()).await;
    assert_eq!(response.status(), 429);
    assert_eq!(response.headers()["x-should-retry"], "false");
    let error = json_of(response).await["error"].clone();
    assert_eq!(error["code"], "limit_reached");
    assert!(error["message"].as_str().unwrap().contains("weekly limit 99% used"), "{error}");
}

#[tokio::test]
async fn failures_before_the_answer_have_a_matching_status_even_when_streaming() {
    let cases = [
        (ToolError::Failed("offline".into()), 502),
        (ToolError::TimedOut(600), 504),
        (ToolError::NotInstalled("codex".into()), 503),
        (ToolError::NotOnAPlan("sign in".into()), 503),
        (ToolError::ModelNotAllowed("may charge".into()), 400),
    ];
    for (error, status) in cases {
        for stream in [false, true] {
            let response = world(failing(error.clone())).chat(hello_with(json!({"stream": stream}))).await;
            assert_eq!(response.status(), status, "{error}");
            // Official OpenAI clients would otherwise send, and spend, the same request again.
            assert_eq!(response.headers()["x-should-retry"], "false");
            assert_eq!(json_of(response).await["error"]["message"], error.to_string());
        }
    }
}

#[tokio::test]
async fn a_failure_in_the_middle_of_a_stream_is_not_mistaken_for_the_end() {
    let script = vec![Ok(ChatEvent::Text("Hel".into())), Err(ToolError::Failed("cut off".into()))];
    let data = data(world(ScriptedTool::saying(script)).chat(hello_with(json!({"stream": true}))).await).await;
    let last: Value = serde_json::from_str(data.last().unwrap()).unwrap();
    assert_eq!(last["error"]["message"], "cut off");
}

#[tokio::test(start_paused = true)]
async fn a_stream_starts_even_if_the_model_thinks_for_long() {
    let world = world(ScriptedTool::stuck_after(vec![]));
    let answer = world.chat(hello_with(json!({"stream": true})));
    let response = tokio::time::timeout(std::time::Duration::from_secs(20), answer).await;
    assert_eq!(response.expect("many apps give up after 30 silent seconds").status(), 200);
}

#[tokio::test]
async fn warnings_are_in_a_header() {
    let filling = PlanUsage::Measured(vec![window("5-hour", 75.0), window("weekly", 92.0)]);
    let response = world(ScriptedTool::answering().with_usage(Ok(filling))).chat(hello()).await;
    let warnings: Vec<&str> =
        response.headers().get_all("x-plankey-warning").iter().map(|value| value.to_str().unwrap()).collect();
    assert_eq!(warnings.len(), 2);
    assert_eq!(warnings[1], "Claude Code: weekly limit 92% used (past your 90% warning)");
}

#[tokio::test]
async fn apps_can_list_the_models() {
    let request = request("GET", "/v1/models").header("authorization", "Bearer sk-notes");
    let response = world(ScriptedTool::answering()).send(request.body(Body::empty()).unwrap()).await;
    let list = json_of(response).await;
    assert_eq!(list["object"], "list");
    assert_eq!(list["data"][0]["id"], "claude/sonnet");
    assert_eq!(list["data"][0]["object"], "model");
}

#[tokio::test]
async fn websites_cannot_reach_plankey_under_their_own_name() {
    let world = world(ScriptedTool::answering());
    let from = |host: &str| Request::builder().uri("/").header("host", host).body(Body::empty()).unwrap();
    for host in ["127.0.0.1:8787", "localhost:8787", "localhost", "[::1]:8787", "LOCALHOST:1"] {
        assert_eq!(world.send(from(host)).await.status(), 200, "{host}");
    }
    for host in [
        "evil.example",
        "evil.example:8787",
        "127.0.0.1.evil.example",
        "localhost.evil.example",
        "192.168.1.5:8787",
        "",
    ] {
        assert_eq!(world.send(from(host)).await.status(), 403, "{host}");
    }
    let nameless = Request::builder().uri("/").body(Body::empty()).unwrap();
    assert_eq!(world.send(nameless).await.status(), 403);
}

#[tokio::test]
async fn mistakes_in_the_address_or_size_get_a_readable_error() {
    let world = world(ScriptedTool::answering());
    let response = world.get("/v1/embeddings").await;
    assert_eq!(response.status(), 404);
    assert!(json_of(response).await["error"]["message"].as_str().unwrap().contains("/v1/embeddings"));

    let long = "x".repeat(11 * 1024 * 1024);
    let response = world.chat(hello_with(json!({"messages": [{"role": "user", "content": long}]}))).await;
    assert_eq!(response.status(), 413);
    assert_eq!(json_of(response).await["error"]["type"], "invalid_request_error");
}

#[tokio::test]
async fn the_status_page_shows_plans_and_apps() {
    let world = world(ScriptedTool::answering());
    world.chat(hello()).await;
    let response = world.get("/").await;
    assert!(response.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
    let page = text(response).await;
    for expected in ["Claude Code", "weekly", "10%", "notes", "120", "http://127.0.0.1:8787/v1"] {
        assert!(page.contains(expected), "{expected} is missing");
    }
    assert!(!page.contains("sk-notes"), "the page is open to anyone on this PC");
}

#[tokio::test]
async fn text_from_tools_cannot_inject_html() {
    let tricky = Err(ToolError::Failed("<script>alert('x')</script> & \"more\"".into()));
    let page = text(world(ScriptedTool::answering().with_usage(tricky)).get("/").await).await;
    assert!(!page.contains("<script"), "{page}");
    assert!(page.contains("&lt;script&gt;"));
}

#[tokio::test]
async fn the_status_is_also_available_to_programs() {
    let world = world(ScriptedTool::answering());
    world.chat(hello()).await;
    let status = json_of(world.get("/status.json").await).await;
    let weekly = json!({"limit": "weekly", "used_percent": 10.0, "resets_at": null, "level": "fine"});
    assert_eq!(status["tools"][0], json!({"tool": "claude", "state": "ready", "limits": [weekly]}));
    let notes = json!({"app": "notes", "tokens_5_hours": 120, "tokens_week": 120, "limits": []});
    assert_eq!(status["apps"][0], notes);

    let world = self::world(ScriptedTool::answering().with_usage(Err(ToolError::Failed("offline".into()))));
    let status = json_of(world.get("/status.json").await).await;
    assert_eq!(status["tools"][0], json!({"tool": "claude", "state": "unavailable", "problem": "offline"}));
}

#[tokio::test]
async fn a_complete_answer_counts_reasonably_when_usage_is_estimated() {
    let script =
        vec![Ok(ChatEvent::Text("ok".into())), Ok(ChatEvent::Finished(TokenUsage::estimated_from("12345678", "ok")))];
    let answer = json_of(world(ScriptedTool::saying(script)).chat(hello()).await).await;
    assert_eq!(answer["usage"]["prompt_tokens"], 2);
}
