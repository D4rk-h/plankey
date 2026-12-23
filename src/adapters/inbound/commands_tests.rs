use std::sync::Arc;

use super::*;
use crate::application::fakes::*;
use crate::application::ports::ToolError;
use crate::application::status_service::{AppStatus, ToolStatus, WindowStatus};
use crate::domain::key::Spent;
use crate::domain::limits::UsageWindow;
use crate::domain::model::ProviderId;
use crate::domain::time::Timestamp;

const ADDRESS: &str = "http://127.0.0.1:8787/v1";

fn parse(args: &str) -> Result<Command, clap::Error> {
    Cli::try_parse_from(args.split(' ')).map(|cli| cli.command)
}

fn run(service: &KeyService, args: &str) -> Result<String, KeyError> {
    let Command::Key { command } = parse(args).unwrap() else { panic!("{args}") };
    run_key_command(service, command, ADDRESS)
}

fn service() -> KeyService {
    KeyService::new(Arc::new(MemoryKeys::default()), Arc::new(PlainSecrets), FakeClock::new())
}

#[test]
fn the_commands_are_well_formed() {
    use clap::CommandFactory;
    Cli::command().debug_assert();
    assert!(matches!(parse("plankey serve --port 9000").unwrap(), Command::Serve { port: Some(9000) }));
    assert!(matches!(parse("plankey status").unwrap(), Command::Status));
    assert!(parse("plankey key create not/ok").is_err());
    assert!(parse("plankey key create notes --cap-week 0").is_err());
}

#[test]
fn creating_a_key_shows_it_with_everything_an_app_needs() {
    let text = run(&service(), "plankey key create notes").unwrap();
    for expected in ["sk-local-test", ADDRESS, "claude/sonnet"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[test]
fn listing_shows_caps_but_no_keys() {
    let service = service();
    assert!(run(&service, "plankey key list").unwrap().contains("No keys yet"));
    run(&service, "plankey key create notes --cap-5h 200000").unwrap();
    let text = run(&service, "plankey key list").unwrap();
    assert_eq!(text, "notes, created 2027-01-15, at most 200,000 tokens per 5 hours");
}

#[test]
fn revoking_says_what_happened() {
    let service = service();
    run(&service, "plankey key create notes").unwrap();
    assert!(run(&service, "plankey key revoke notes").unwrap().contains("notes"));
    assert!(run(&service, "plankey key revoke notes").is_err());
}

#[test]
fn the_status_is_readable() {
    let window = |label: &str, used_percent, level| WindowStatus {
        window: UsageWindow {
            label: label.into(),
            used_percent,
            resets_at: Some(Timestamp::from_unix_seconds(NOW + 7200)),
        },
        level,
    };
    let report = StatusReport {
        at: Timestamp::from_unix_seconds(NOW),
        tools: vec![
            ToolStatus {
                provider: ProviderId::Claude,
                state: ToolState::Measured(vec![
                    window("5-hour", 14.0, Level::Fine),
                    window("weekly", 96.0, Level::Stopped),
                ]),
            },
            ToolStatus {
                provider: ProviderId::Codex,
                state: ToolState::Unavailable(ToolError::Failed("offline".into())),
            },
            ToolStatus { provider: ProviderId::Kimi, state: ToolState::NotReported },
        ],
        apps: vec![AppStatus {
            name: "notes".parse().unwrap(),
            spent: Spent { five_hours: 1200, week: 34000 },
            windows: vec![],
        }],
    };
    let expected = "\
Claude Code
  5-hour limit 14% used, resets in 2 h 0 min
  weekly limit 96% used, resets in 2 h 0 min (stopped here)
Codex
  not available: offline
Kimi Code
  ready, but does not say how much of its plan is used

notes
  1,200 tokens in the last 5 hours, 34,000 in the last week";
    assert_eq!(status_text(&report), expected);
}
