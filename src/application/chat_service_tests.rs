use std::num::NonZeroU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures::StreamExt;
use tokio::time::timeout;

use super::*;
use crate::application::fakes::*;
use crate::domain::chat::{ChatEvent, TokenUsage};
use crate::domain::key::TokenCaps;
use crate::domain::limits::PlanUsage;

struct World {
    service: ChatService,
    tool: Arc<ScriptedTool>,
    ledger: Arc<MemoryLedger>,
    clock: Arc<FakeClock>,
}

fn world_with(tool: ScriptedTool, max_parallel: usize) -> World {
    let (tool, ledger, clock) = (Arc::new(tool), Arc::new(MemoryLedger::default()), FakeClock::new());
    let keys = MemoryKeys::default();
    keys.replace_all(&[app("notes", TokenCaps::default())]).unwrap();
    let service = ChatService::new(ChatParts {
        tools: toolbox(&tool),
        keys: Arc::new(keys),
        secrets: Arc::new(PlainSecrets),
        ledger: ledger.clone(),
        clock: clock.clone(),
        plan_policy: policy(95.0),
        app_policy: policy(100.0),
        max_parallel,
    });
    World { service, tool, ledger, clock }
}

fn world(tool: ScriptedTool) -> World {
    world_with(tool, 4)
}

fn notes() -> AppKey {
    app("notes", TokenCaps::default())
}

async fn everything(chat: StartedChat) -> Vec<Result<ChatEvent, ToolError>> {
    chat.events.collect().await
}

/// Lets the background task notice that its reader went away.
async fn until_recorded(ledger: &MemoryLedger) -> Vec<TokenUsage> {
    for _ in 0..100 {
        if !ledger.usages().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    ledger.usages()
}

#[test]
fn only_known_keys_are_accepted() {
    let world = world(ScriptedTool::answering());
    assert_eq!(world.service.authenticate("sk-notes").unwrap().name.as_str(), "notes");
    assert_eq!(world.service.authenticate("sk-other"), Err(ChatError::UnknownKey));
    assert_eq!(world.service.authenticate(""), Err(ChatError::UnknownKey));
}

#[tokio::test]
async fn an_answer_is_passed_on_and_recorded() {
    let world = world(ScriptedTool::answering());
    let chat = world.service.start(&notes(), ask("claude/sonnet@low", "Hi")).await.unwrap();
    assert!(chat.warnings.is_empty());
    let events = everything(chat).await;
    assert_eq!(events.len(), 3);
    assert_eq!(events[2], Ok(ChatEvent::Finished(TokenUsage::reported(100, 20))));
    let entries = world.ledger.entries.lock().unwrap().clone();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].choice.to_string(), "claude/sonnet@low");
    assert_eq!(entries[0].usage.total(), 120);
}

#[tokio::test]
async fn a_nearly_full_plan_stops_before_the_tool_is_asked() {
    let full = PlanUsage::Measured(vec![window("weekly", 96.0)]);
    let world = world(ScriptedTool::answering().with_usage(Ok(full)));
    let refused = world.service.start(&notes(), ask("claude/sonnet", "Hi")).await.err().unwrap();
    assert_eq!(refused.to_string(), "Claude Code: weekly limit 96% used. plankey stopped here so you do not go over");
    assert_eq!(world.tool.was_asked(), 0);
}

#[tokio::test]
async fn a_plan_getting_full_warns_but_answers() {
    let filling = PlanUsage::Measured(vec![window("5-hour", 91.0)]);
    let world = world(ScriptedTool::answering().with_usage(Ok(filling)));
    let chat = world.service.start(&notes(), ask("claude/sonnet", "Hi")).await.unwrap();
    let shown: Vec<String> = chat.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(shown, ["Claude Code: 5-hour limit 91% used (past your 90% warning)"]);
}

#[tokio::test]
async fn unreadable_usage_refuses_instead_of_guessing() {
    let signed_out = ToolError::NotOnAPlan("sign in first".into());
    let world = world(ScriptedTool::answering().with_usage(Err(signed_out.clone())));
    let refused = world.service.start(&notes(), ask("claude/sonnet", "Hi")).await.err().unwrap();
    assert_eq!(refused, ChatError::Tool(signed_out));
    assert_eq!(world.tool.was_asked(), 0);
}

#[tokio::test]
async fn a_tool_that_cannot_report_usage_still_works() {
    let world = world(ScriptedTool::answering().with_usage(Ok(PlanUsage::NotReported)));
    assert!(world.service.start(&notes(), ask("claude/sonnet", "Hi")).await.is_ok());
}

#[tokio::test]
async fn an_app_stops_at_its_own_cap_until_the_spending_ages_out() {
    let world = world(ScriptedTool::answering());
    let capped = app("notes", TokenCaps { five_hours: NonZeroU64::new(120), week: None });
    everything(world.service.start(&capped, ask("claude/sonnet", "Hi")).await.unwrap()).await;

    let refused = world.service.start(&capped, ask("claude/sonnet", "Hi")).await.err().unwrap();
    assert!(refused.to_string().starts_with("notes: app 5-hour limit 100% used"), "{refused}");

    world.clock.advance(5 * 60 * 60 + 1);
    assert!(world.service.start(&capped, ask("claude/sonnet", "Hi")).await.is_ok());
}

#[tokio::test]
async fn walking_away_mid_answer_is_still_counted() {
    let world = world(ScriptedTool::stuck_after(vec![Ok(ChatEvent::Text("12345678".into()))]));
    let mut chat = world.service.start(&notes(), ask("claude/sonnet", "1234")).await.unwrap();
    assert!(chat.events.next().await.is_some());
    drop(chat);
    let usages = until_recorded(&world.ledger).await;
    assert_eq!(usages, [TokenUsage { input: 1, output: 2, estimated: true }]);
}

#[tokio::test]
async fn a_failure_before_any_answer_costs_nothing() {
    let world = world(ScriptedTool::saying(vec![Err(ToolError::Failed("offline".into()))]));
    let events = everything(world.service.start(&notes(), ask("claude/sonnet", "Hi")).await.unwrap()).await;
    assert_eq!(events, [Err(ToolError::Failed("offline".into()))]);
    assert!(world.ledger.usages().is_empty());
}

#[tokio::test]
async fn a_failure_part_way_is_counted_as_an_estimate() {
    let script = vec![Ok(ChatEvent::Text("1234".into())), Err(ToolError::Failed("cut off".into()))];
    let world = world(ScriptedTool::saying(script));
    everything(world.service.start(&notes(), ask("claude/sonnet", "1234")).await.unwrap()).await;
    assert_eq!(world.ledger.usages(), [TokenUsage { input: 1, output: 1, estimated: true }]);
}

#[tokio::test]
async fn an_answer_that_just_stops_is_an_error() {
    let world = world(ScriptedTool::saying(vec![Ok(ChatEvent::Text("Hel".into()))]));
    let events = everything(world.service.start(&notes(), ask("claude/sonnet", "Hi")).await.unwrap()).await;
    assert!(matches!(events.last(), Some(Err(ToolError::Failed(_)))), "{events:?}");
}

#[tokio::test]
async fn usage_that_cannot_be_saved_is_reported_not_hidden() {
    let world = world(ScriptedTool::answering());
    world.ledger.broken.store(true, Ordering::SeqCst);
    let events = everything(world.service.start(&notes(), ask("claude/sonnet", "Hi")).await.unwrap()).await;
    let Some(Err(ToolError::Failed(reason))) = events.last() else { panic!("{events:?}") };
    assert!(reason.contains("disk full"), "{reason}");
}

#[tokio::test]
async fn extra_requests_wait_for_a_free_slot() {
    let world = world_with(ScriptedTool::stuck_after(vec![]), 1);
    let app = notes();
    let first = world.service.start(&app, ask("claude/sonnet", "one")).await.unwrap();
    let second = world.service.start(&app, ask("claude/sonnet", "two"));
    tokio::pin!(second);
    assert!(timeout(Duration::from_millis(50), &mut second).await.is_err(), "did not wait");
    assert_eq!(world.tool.was_asked(), 1);
    drop(first);
    assert!(timeout(Duration::from_secs(2), second).await.unwrap().is_ok());
}

#[tokio::test]
async fn a_tool_that_is_missing_is_named() {
    let world = world(ScriptedTool::answering());
    let refused = world.service.start(&notes(), ask("kimi/k3", "Hi")).await.err().unwrap();
    assert!(refused.to_string().contains("Kimi Code"), "{refused}");
}

#[tokio::test]
async fn models_come_from_the_tools_that_work() {
    let working = world(ScriptedTool::answering());
    let names: Vec<String> = working.service.models().await.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["claude/sonnet"]);

    let signed_out = Err(ToolError::NotOnAPlan("sign in".into()));
    assert!(world(ScriptedTool::answering().with_usage(signed_out)).service.models().await.is_empty());
}
