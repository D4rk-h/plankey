use super::super::stub::*;
use super::*;
use crate::domain::chat::{Role, TokenUsage};

// Recorded from Codex 0.180.0.
const ANSWER: &str = r#"{"type":"thread.started","thread_id":"01a2"}
{"type":"turn.started"}
{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"Let me think."}}
{"type":"item.completed","item":{"id":"item_1","type":"reasoning","text":"hidden"}}
{"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"PONG from fake"}}
{"type":"turn.completed","usage":{"input_tokens":11,"cached_input_tokens":3,"cache_write_input_tokens":0,"output_tokens":7,"reasoning_output_tokens":2}}"#;

// Answers arrive out of order, as they did in the recording.
const ON_A_PLAN: &str = r#"{"id":1,"result":{"userAgent":"plankey"}}
{"method":"remoteControl/status/changed","params":{"status":"disabled"}}
{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":42,"windowDurationMins":300,"resetsAt":1798036800},"secondary":{"usedPercent":7,"windowDurationMins":10080,"resetsAt":null}}}}
{"id":4,"result":{"data":[{"id":"gpt-6.2-sol","hidden":false},{"id":"secret","hidden":true}],"nextCursor":null}}
{"id":2,"result":{"account":{"type":"chatgpt","email":null,"planType":"plus"},"requiresOpenaiAuth":true}}"#;

const SIGNED_OUT: &str = r#"{"error":{"code":-32600,"message":"codex account authentication required to read rate limits"},"id":3}
{"id":2,"result":{"account":null,"requiresOpenaiAuth":true}}"#;

fn hello() -> ChatRequest {
    request("codex/gpt-6.2-sol@high", &[(Role::System, "Be brief"), (Role::User, "Hi")])
}

#[tokio::test]
async fn only_the_final_message_is_the_answer() {
    let events = Codex::new(StubRunner::printing(ANSWER)).start(&hello()).await.unwrap();
    let finished = Ok(ChatEvent::Finished(TokenUsage::reported(11, 7)));
    assert_eq!(collect(events).await, [text("PONG from fake"), finished]);
}

#[tokio::test]
async fn the_request_reaches_the_tool() {
    let runner = StubRunner::printing(ANSWER);
    drop(Codex::new(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    assert_eq!(run.program, "codex");
    assert_eq!(run.args.first().map(String::as_str), Some("exec"));
    assert_eq!(run.args.last().map(String::as_str), Some("-"), "the prompt comes from stdin");
    assert_eq!(option(&run, "--model"), Some("gpt-6.2-sol"));
    assert_eq!(option(&run, "--effort"), Some("high"));
    assert!(run.stdin.contains("Be brief"));
    assert!(run.stdin.ends_with("\n\nHi"), "{}", run.stdin);
}

#[tokio::test]
async fn apps_cannot_run_commands_write_files_or_load_personal_settings() {
    let runner = StubRunner::printing(ANSWER);
    drop(Codex::new(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    assert_eq!(option(&run, "--sandbox"), Some("read-only"));
    assert_eq!(option(&run, "--web-search"), Some("disabled"));
    for flag in ["--ephemeral", "--ignore-user-config", "--ignore-rules", "--no-subagents"] {
        assert!(run.args.iter().any(|arg| arg == flag), "{flag} is missing");
    }
    let turned_off: Vec<&str> =
        run.args.windows(2).filter(|pair| pair[0] == "--disable").map(|pair| pair[1].as_str()).collect();
    for feature in
        ["shell_tool", "unified_exec", "view_image", "browser_use", "computer_use", "apps", "plugins", "hooks"]
    {
        assert!(turned_off.contains(&feature), "{feature} is still on");
    }
    assert!(run.args.iter().any(|arg| arg == "approval_policy=never"));
}

#[tokio::test]
async fn a_failed_turn_is_an_error() {
    let output = r#"{"type":"error","message":"Reconnecting 1/5"}
{"type":"turn.failed","error":{"message":"usage limit reached"}}"#;
    let events = Codex::new(StubRunner::printing(output)).start(&hello()).await.unwrap();
    assert_eq!(collect(events).await, [Err(ToolError::Failed("Codex: usage limit reached".into()))]);
}

#[tokio::test]
async fn plan_usage_is_read_even_when_answers_arrive_out_of_order() {
    let runner = StubRunner::printing(ON_A_PLAN);
    let PlanUsage::Measured(windows) = Codex::new(runner.clone()).read().await.unwrap() else { panic!() };
    let seen: Vec<_> = windows.iter().map(|w| (w.label.as_str(), w.used_percent)).collect();
    assert_eq!(seen, [("5-hour", 42.0), ("weekly", 7.0)]);
    assert_eq!(windows[0].resets_at, Some(Timestamp::from_unix_seconds(1_798_036_800)));
    let run = runner.only_run();
    assert_eq!(run.args, ["app-server"]);
    assert!(run.keep_stdin_open);
}

#[tokio::test]
async fn being_signed_out_says_how_to_sign_in() {
    let refused = Codex::new(StubRunner::printing(SIGNED_OUT)).read().await;
    let Err(ToolError::NotOnAPlan(reason)) = refused else { panic!("{refused:?}") };
    assert!(reason.contains("codex login"), "{reason}");
}

#[tokio::test]
async fn a_pay_per_use_login_is_refused() {
    let output = r#"{"id":2,"result":{"account":{"type":"apiKey"},"requiresOpenaiAuth":true}}
{"id":3,"result":{"rateLimits":{"primary":null,"secondary":null}}}"#;
    let refused = Codex::new(StubRunner::printing(output)).read().await;
    let Err(ToolError::NotOnAPlan(reason)) = refused else { panic!("{refused:?}") };
    assert!(reason.contains("pay-per-use"), "{reason}");
}

#[tokio::test]
async fn a_plan_that_hides_its_limits_is_an_error() {
    let output = r#"{"id":2,"result":{"account":{"type":"chatgpt","planType":"plus"}}}
{"id":3,"result":{"rateLimits":{"primary":null,"secondary":null}}}"#;
    let refused = Codex::new(StubRunner::printing(output)).read().await;
    assert!(matches!(refused, Err(ToolError::Failed(_))), "{refused:?}");
}

#[tokio::test]
async fn hidden_models_are_not_listed() {
    let models = Codex::new(StubRunner::printing(ON_A_PLAN)).models().await.unwrap();
    let names: Vec<String> = models.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["codex/gpt-6.2-sol"]);
}

#[test]
fn unusual_windows_get_a_readable_name() {
    assert_eq!(window_label(Some(300)), "5-hour");
    assert_eq!(window_label(Some(10_080)), "weekly");
    assert_eq!(window_label(Some(1_440)), "24-hour");
    assert_eq!(window_label(Some(45)), "45-minute");
    assert_eq!(window_label(None), "plan");
}
