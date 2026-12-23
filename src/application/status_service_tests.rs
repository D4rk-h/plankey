use std::num::NonZeroU64;

use super::*;
use crate::application::fakes::*;
use crate::application::ports::Spend;
use crate::domain::chat::TokenUsage;
use crate::domain::key::TokenCaps;

fn service(tool: ScriptedTool, caps: TokenCaps, spends: &[(i64, u64)]) -> StatusService {
    let ledger = MemoryLedger::default();
    for (age_in_hours, tokens) in spends {
        let spend = Spend {
            at: Timestamp::from_unix_seconds(NOW - age_in_hours * 3600),
            app: "notes".parse().unwrap(),
            choice: "claude/sonnet".parse().unwrap(),
            usage: TokenUsage::reported(*tokens, 0),
        };
        ledger.record(&spend).unwrap();
    }
    let keys = MemoryKeys::default();
    keys.replace_all(&[app("notes", caps)]).unwrap();
    StatusService::new(StatusParts {
        tools: toolbox(&Arc::new(tool)),
        keys: Arc::new(keys),
        ledger: Arc::new(ledger),
        clock: FakeClock::new(),
        plan_policy: policy(95.0),
        app_policy: policy(100.0),
    })
}

#[tokio::test]
async fn each_plan_window_says_whether_it_is_fine_warned_or_stopped() {
    let usage = PlanUsage::Measured(vec![window("a", 10.0), window("b", 75.0), window("c", 95.0)]);
    let tool = ScriptedTool::answering().with_usage(Ok(usage));
    let report = service(tool, TokenCaps::default(), &[]).report().await.unwrap();
    let ToolState::Measured(windows) = &report.tools[0].state else { panic!("{report:?}") };
    let levels: Vec<Level> = windows.iter().map(|w| w.level).collect();
    assert_eq!(levels, [Level::Fine, Level::Warned, Level::Stopped]);
}

#[tokio::test]
async fn a_tool_with_a_problem_shows_the_problem() {
    let tool = ScriptedTool::answering().with_usage(Err(ToolError::NotInstalled("Codex".into())));
    let report = service(tool, TokenCaps::default(), &[]).report().await.unwrap();
    assert!(matches!(&report.tools[0].state, ToolState::Unavailable(ToolError::NotInstalled(_))));
}

#[tokio::test]
async fn a_tool_that_cannot_measure_is_ready_anyway() {
    let tool = ScriptedTool::answering().with_usage(Ok(PlanUsage::NotReported));
    let report = service(tool, TokenCaps::default(), &[]).report().await.unwrap();
    assert_eq!(report.tools[0].state, ToolState::NotReported);
}

#[tokio::test]
async fn spending_is_split_into_five_hours_and_a_week() {
    let caps = TokenCaps { five_hours: None, week: NonZeroU64::new(400) };
    let spends = [(1, 100), (6, 200), (24 * 8, 5000)];
    let report = service(ScriptedTool::answering(), caps, &spends).report().await.unwrap();
    let notes = &report.apps[0];
    assert_eq!((notes.spent.five_hours, notes.spent.week), (100, 300));
    assert_eq!(notes.windows.len(), 1);
    assert_eq!(notes.windows[0].window.used_percent, 75.0);
    assert_eq!(notes.windows[0].level, Level::Warned);
}
