use super::super::stub::*;
use super::*;
use crate::domain::chat::Role;

// Recorded from Kimi Code 2.10.2, with ids shortened.
const ANSWER: &str = r#"{"role":"meta","type":"system.version","version":"2.10.2"}
{"role":"assistant","content":"PONG from fake"}
{"role":"meta","type":"session.resume_hint","session_id":"session_1","command":"kimi -r session_1","content":"To resume this session: kimi -r session_1"}"#;

fn hello() -> ChatRequest {
    request("kimi/k3@low", &[(Role::System, "Be brief"), (Role::User, "Hi")])
}

#[tokio::test]
async fn the_answer_is_complete_when_the_session_hint_arrives() {
    let events = Kimi::new(StubRunner::printing(ANSWER)).start(&hello()).await.unwrap();
    let events = collect(events).await;
    assert_eq!(events[0], text("PONG from fake"));
    let Ok(ChatEvent::Finished(usage)) = &events[1] else { panic!("{events:?}") };
    assert!(usage.estimated, "Kimi Code does not report tokens");
    assert_eq!(usage.output, 4);
}

#[tokio::test]
async fn the_request_reaches_the_tool() {
    let runner = StubRunner::printing(ANSWER);
    drop(Kimi::new(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    assert_eq!(run.program, "kimi");
    assert_eq!(option(&run, "--model"), Some("kimi-code/k3"));
    assert_eq!(option(&run, "--agent-file"), Some("agent.md"));
    assert_eq!(env(&run, "KIMI_MODEL_THINKING_EFFORT"), Some("low"));
    let agent = file(&run, "agent.md");
    assert!(agent.contains("Be brief"));
    assert!(agent.ends_with("\n\nHi\n"), "{agent}");
    let conversation_is_private = run.args.iter().all(|arg| !arg.contains("Be brief") && arg != "Hi");
    assert!(conversation_is_private, "other programs can see command-line arguments");
}

#[tokio::test]
async fn the_agent_has_no_tools() {
    let runner = StubRunner::printing(ANSWER);
    drop(Kimi::new(runner.clone()).start(&hello()).await.unwrap());
    let run = runner.only_run();
    let header = file(&run, "agent.md").split("---\n").nth(1).unwrap();
    assert!(header.lines().any(|line| line == "tools: []"), "{header}");
}

#[tokio::test]
async fn text_that_looks_like_a_kimi_variable_is_not_expanded_and_comes_back_intact() {
    let output = ANSWER.replace("PONG from fake", "echo $\u{2060}{base_prompt}");
    let runner = StubRunner::printing(&output);
    let request = request("kimi/k3", &[(Role::User, "Explain ${base_prompt} and ${cwd}")]);
    let events = Kimi::new(runner.clone()).start(&request).await.unwrap();
    assert!(!file(&runner.only_run(), "agent.md").contains("${"));
    assert_eq!(collect(events).await[0], text("echo ${base_prompt}"));
}

#[tokio::test]
async fn only_the_last_message_is_the_answer() {
    let output = format!("{}\n{ANSWER}", r#"{"role":"assistant","content":"Thinking aloud"}"#);
    let events = Kimi::new(StubRunner::printing(&output)).start(&hello()).await.unwrap();
    assert_eq!(collect(events).await[0], text("PONG from fake"));
}

#[tokio::test]
async fn a_session_without_an_answer_is_an_error() {
    let hint_only = ANSWER.lines().last().unwrap();
    let events = Kimi::new(StubRunner::printing(hint_only)).start(&hello()).await.unwrap();
    assert!(matches!(collect(events).await[..], [Err(ToolError::Failed(_))]));
}

#[tokio::test]
async fn it_has_no_usage_to_report_but_must_be_installed() {
    assert_eq!(Kimi::new(StubRunner::printing("")).read().await, Ok(PlanUsage::NotReported));
    assert!(matches!(Kimi::new(StubRunner::missing()).read().await, Err(ToolError::NotInstalled(_))));
}

#[tokio::test]
async fn the_subscription_models_are_listed_only_when_installed() {
    let models = Kimi::new(StubRunner::printing("")).models().await.unwrap();
    assert_eq!(models[0].to_string(), "kimi/k3");
    assert!(Kimi::new(StubRunner::missing()).models().await.is_err());
}
