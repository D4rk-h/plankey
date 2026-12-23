use super::super::stub::*;
use super::*;
use crate::domain::chat::{Role, TokenUsage};

// Recorded from OpenCode 1.19.6, with ids removed.
const ANSWER: &str = r#"{"type":"step_start","timestamp":1,"part":{"type":"step-start"}}
{"type":"text","timestamp":2,"part":{"type":"text","text":"PONG from fake"}}
{"type":"step_finish","timestamp":3,"part":{"type":"step-finish","reason":"stop","tokens":{"total":26,"input":11,"output":7,"reasoning":2,"cache":{"write":1,"read":5}},"cost":0}}"#;

fn opencode(runner: Arc<StubRunner>) -> OpenCode {
    OpenCode::new(runner, vec!["opencode-go".into()])
}

fn hello() -> ChatRequest {
    request("opencode/opencode-go/kimi-k3@high", &[(Role::System, "Be brief"), (Role::User, "Hi")])
}

#[tokio::test]
async fn the_answer_ends_at_the_final_step() {
    let events = opencode(StubRunner::printing(ANSWER)).start(&hello()).await.unwrap();
    let finished = Ok(ChatEvent::Finished(TokenUsage::reported(17, 9)));
    assert_eq!(collect(events).await, [text("PONG from fake"), finished]);
}

#[tokio::test]
async fn tokens_of_every_step_are_added_up() {
    let step = r#"{"type":"step_finish","part":{"reason":"tool-calls","tokens":{"input":100,"output":1,"reasoning":0,"cache":{"write":0,"read":0}}}}"#;
    let output = format!("{step}\n{ANSWER}");
    let events = opencode(StubRunner::printing(&output)).start(&hello()).await.unwrap();
    let last = collect(events).await.pop();
    assert_eq!(last, Some(Ok(ChatEvent::Finished(TokenUsage::reported(117, 10)))));
}

#[tokio::test]
async fn the_request_reaches_the_tool() {
    let runner = StubRunner::printing(ANSWER);
    drop(opencode(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    assert_eq!(run.program, "opencode");
    assert_eq!(option(&run, "--model"), Some("opencode-go/kimi-k3"));
    assert_eq!(option(&run, "--variant"), Some("high"));
    assert_eq!(file(&run, "instructions.md"), "Be brief");
    assert_eq!(run.stdin, "Hi");
}

#[tokio::test]
async fn apps_get_no_tools_no_sharing_and_no_personal_files() {
    let runner = StubRunner::printing(ANSWER);
    drop(opencode(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    let config: Value = serde_json::from_str(env(&run, "OPENCODE_CONFIG_CONTENT").unwrap()).unwrap();
    assert_eq!(config["permission"]["*"], "deny");
    assert_eq!(config["agent"]["plankey"]["permission"]["*"], "deny");
    assert_eq!(config["agent"]["plankey"]["prompt"], "{file:./instructions.md}");
    assert_eq!(config["share"], "disabled");
    assert_eq!(config["snapshot"], false, "snapshots would scan the surrounding folder");
    assert_eq!(option(&run, "--agent"), Some("plankey"));
    assert!(run.args.iter().any(|arg| arg == "--pure"));
    // Without this one, OpenCode adds ~/.claude/CLAUDE.md to every prompt.
    assert_eq!(env(&run, "OPENCODE_DISABLE_CLAUDE_CODE"), Some("1"));
    assert_eq!(env(&run, "OPENCODE_DISABLE_PROJECT_CONFIG"), Some("1"));
}

#[tokio::test]
async fn providers_that_may_charge_per_request_are_refused_by_default() {
    let runner = StubRunner::printing(ANSWER);
    let request = request("opencode/opencode/gpt-6", &[(Role::User, "Hi")]);
    let refused = opencode(runner.clone()).start(&request).await.err();
    let Some(ToolError::ModelNotAllowed(reason)) = refused else { panic!("{refused:?}") };
    assert!(reason.contains("opencode_providers"), "{reason}");
    assert!(runner.runs.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_error_event_is_an_error() {
    let output = r#"{"type":"error","timestamp":1,"error":{"name":"APIError","data":{"message":"no credit"}}}"#;
    let events = opencode(StubRunner::printing(output)).start(&hello()).await.unwrap();
    assert_eq!(collect(events).await, [Err(ToolError::Failed("OpenCode: no credit".into()))]);

    let output = r#"{"type":"error","error":{"name":"UnknownError"}}"#;
    let events = opencode(StubRunner::printing(output)).start(&hello()).await.unwrap();
    assert_eq!(collect(events).await, [Err(ToolError::Failed("OpenCode: UnknownError".into()))]);
}

#[tokio::test]
async fn only_models_of_allowed_providers_are_listed() {
    let printed = "opencode/some-model\nopencode-go/kimi-k3\n\nopencode-go-lookalike/x\n";
    let models = opencode(StubRunner::printing_then_exiting(printed)).models().await.unwrap();
    let names: Vec<String> = models.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["opencode/opencode-go/kimi-k3"]);
}

#[tokio::test]
async fn it_has_no_usage_to_report_but_must_be_installed() {
    assert_eq!(opencode(StubRunner::printing("")).read().await, Ok(PlanUsage::NotReported));
    assert!(matches!(opencode(StubRunner::missing()).read().await, Err(ToolError::NotInstalled(_))));
}
