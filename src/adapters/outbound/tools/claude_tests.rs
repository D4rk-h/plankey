use super::super::stub::*;
use super::*;
use crate::domain::chat::{Role, TokenUsage};

// Recorded from Claude Code 2.1.302, with ids shortened.
const ANSWER: &str = r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[],"model":"claude-sonnet-5-5"}
{"type":"stream_event","event":{"type":"message_start","message":{"usage":{"input_tokens":11,"output_tokens":1}}},"parent_tool_use_id":null}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"PONG "}},"parent_tool_use_id":null}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"from fake"}},"parent_tool_use_id":null}
{"type":"assistant","message":{"content":[{"type":"text","text":"PONG from fake"}]},"parent_tool_use_id":null}
{"type":"result","subtype":"success","is_error":false,"result":"PONG from fake","usage":{"input_tokens":11,"cache_creation_input_tokens":5,"cache_read_input_tokens":100,"output_tokens":7}}"#;

const USAGE: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"init","response":{"models":[]}}}
{"type":"control_response","response":{"subtype":"success","request_id":"usage","response":{"subscription_type":"pro","rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":14,"utilization_precise":13.7,"resets_at":"2026-12-23T14:40:00+00:00"},"seven_day":{"utilization":15,"resets_at":null},"seven_day_opus":null,"extra_usage":{"is_enabled":false}}}}}"#;

const MODELS: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"init","response":{"models":[{"value":"default"},{"value":"haiku"},{"value":"sonnet[1m]"},{"value":"claude-opus-4-6"}]}}}"#;

fn hello() -> ChatRequest {
    request("claude/sonnet@low", &[(Role::System, "Be brief"), (Role::User, "Hi")])
}

#[tokio::test]
async fn text_is_streamed_as_it_arrives_and_all_input_tokens_count() {
    let events = Claude::new(StubRunner::printing(ANSWER)).start(&hello()).await.unwrap();
    let finished = Ok(ChatEvent::Finished(TokenUsage::reported(116, 7)));
    assert_eq!(collect(events).await, [text("PONG "), text("from fake"), finished]);
}

#[tokio::test]
async fn the_request_reaches_the_tool() {
    let runner = StubRunner::printing(ANSWER);
    drop(Claude::new(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    assert_eq!(run.program, "claude");
    assert_eq!(option(&run, "--model"), Some("sonnet"));
    assert_eq!(option(&run, "--effort"), Some("low"));
    assert_eq!(option(&run, "--system-prompt-file"), Some("instructions.md"));
    assert_eq!(file(&run, "instructions.md"), "Be brief");
    assert_eq!(run.stdin, "Hi");
}

#[tokio::test]
async fn apps_cannot_reach_files_tools_or_personal_settings() {
    let runner = StubRunner::printing(ANSWER);
    drop(Claude::new(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    assert_eq!(option(&run, "--tools"), Some(""));
    assert_eq!(option(&run, "--setting-sources"), Some(""));
    for flag in ["--safe-mode", "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence"] {
        assert!(run.args.iter().any(|arg| arg == flag), "{flag} is missing");
    }
    // Two separate guards against "@C:/some/file" in a message.
    assert_eq!(env(&run, "CLAUDE_CODE_DISABLE_ATTACHMENTS"), Some("1"));
    assert_eq!(option(&run, "--settings"), Some("settings.json"));
    assert_eq!(file(&run, "settings.json"), r#"{"permissions":{"deny":["Read"]}}"#);
}

#[tokio::test]
async fn without_a_system_message_a_short_default_is_used() {
    let runner = StubRunner::printing(ANSWER);
    let request = request("claude/opus", &[(Role::User, "Hi")]);
    drop(Claude::new(runner.clone()).start(&request).await.unwrap());
    let run = runner.only_run();
    assert_eq!(file(&run, "instructions.md"), DEFAULT_INSTRUCTIONS);
    assert_eq!(option(&run, "--effort"), None);
}

#[tokio::test]
async fn an_error_result_is_an_error() {
    let output = r#"{"type":"result","subtype":"success","is_error":true,"result":"You've hit your limit"}"#;
    let events = Claude::new(StubRunner::printing(output)).start(&hello()).await.unwrap();
    assert_eq!(collect(events).await, [Err(ToolError::Failed("Claude Code: You've hit your limit".into()))]);
}

#[tokio::test]
async fn an_error_without_text_still_says_what_kind_it_was() {
    let output = r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#;
    let events = Claude::new(StubRunner::printing(output)).start(&hello()).await.unwrap();
    assert_eq!(collect(events).await, [Err(ToolError::Failed("Claude Code: error_during_execution".into()))]);
}

#[tokio::test]
async fn an_answer_that_was_not_streamed_is_not_lost() {
    let output =
        r#"{"type":"result","is_error":false,"result":"All at once","usage":{"input_tokens":1,"output_tokens":2}}"#;
    let events = Claude::new(StubRunner::printing(output)).start(&hello()).await.unwrap();
    let finished = Ok(ChatEvent::Finished(TokenUsage::reported(1, 2)));
    assert_eq!(collect(events).await, [text("All at once"), finished]);
}

#[tokio::test]
async fn plan_usage_is_read_without_asking_a_model() {
    let runner = StubRunner::printing(USAGE);
    let PlanUsage::Measured(windows) = Claude::new(runner.clone()).read().await.unwrap() else { panic!() };
    let seen: Vec<_> = windows.iter().map(|w| (w.label.as_str(), w.used_percent)).collect();
    assert_eq!(seen, [("5-hour", 13.7), ("weekly", 15.0)]);
    assert_eq!(windows[0].resets_at, Some(Timestamp::from_unix_seconds(1_798_036_800)));

    let run = runner.only_run();
    assert!(run.keep_stdin_open);
    assert!(run.stdin.contains(r#""subtype":"get_usage""#));
    assert!(!run.stdin.contains(r#""type":"user""#), "a user message would cost usage");
}

#[tokio::test]
async fn a_login_without_a_plan_is_refused() {
    let output = r#"{"type":"control_response","response":{"subtype":"success","request_id":"usage","response":{"subscription_type":null,"rate_limits_available":false,"rate_limits":null}}}"#;
    let refused = Claude::new(StubRunner::printing(output)).read().await;
    assert!(matches!(refused, Err(ToolError::NotOnAPlan(_))), "{refused:?}");
}

#[tokio::test]
async fn a_plan_that_hides_its_limits_is_an_error() {
    let output = r#"{"type":"control_response","response":{"subtype":"success","request_id":"usage","response":{"subscription_type":"pro","rate_limits_available":false,"rate_limits":null}}}"#;
    let refused = Claude::new(StubRunner::printing(output)).read().await;
    assert!(matches!(refused, Err(ToolError::Failed(_))), "{refused:?}");
}

#[tokio::test]
async fn the_model_list_skips_aliases_that_could_surprise() {
    let models = Claude::new(StubRunner::printing(MODELS)).models().await.unwrap();
    let names: Vec<String> = models.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["claude/haiku", "claude/claude-opus-4-6"]);
}

#[tokio::test]
async fn a_missing_tool_is_reported() {
    assert!(matches!(Claude::new(StubRunner::missing()).read().await, Err(ToolError::NotInstalled(_))));
}

#[tokio::test(start_paused = true)]
async fn a_tool_that_never_answers_a_question_is_given_up_on() {
    let claude = Claude::new(StubRunner::printing(""));
    let waited = tokio::time::timeout(std::time::Duration::from_secs(120), claude.read()).await;
    assert_eq!(waited, Ok(Err(ToolError::TimedOut(30))));
}
