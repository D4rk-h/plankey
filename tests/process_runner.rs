//! Runs a real program, because the point is what the operating system does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::{StreamExt, TryStreamExt};
use plankey::adapters::outbound::tools::process::ProcessRunner;
use plankey::adapters::outbound::tools::{Invocation, ToolRunner};
use plankey::application::ports::ToolError;
use serde_json::Value;

fn fake_tool() -> PathBuf {
    // How deep cargo puts this test differs between versions.
    let this_test = std::env::current_exe().unwrap();
    let example = format!("examples/fake_tool{}", std::env::consts::EXE_SUFFIX);
    let found = this_test.ancestors().map(|folder| folder.join(&example)).find(|path| path.is_file());
    found.expect("cargo builds examples before running tests")
}

fn runner_for(path: PathBuf, limit: Duration) -> ProcessRunner {
    ProcessRunner::new(BTreeMap::from([("tool".to_owned(), path)]), limit)
}

fn runner() -> ProcessRunner {
    runner_for(fake_tool(), Duration::from_secs(20))
}

fn tool(args: &[&str]) -> Invocation {
    Invocation { program: "tool", args: args.iter().map(ToString::to_string).collect(), ..Invocation::default() }
}

async fn output(runner: &ProcessRunner, run: Invocation) -> Result<Vec<String>, ToolError> {
    runner.run(run).await?.try_collect().await
}

#[tokio::test]
async fn a_tool_gets_its_files_and_input_in_a_private_folder_that_is_deleted() {
    let run = Invocation {
        files: vec![("note.md", "remember".into())],
        stdin: "línea uno\nline two".into(),
        ..tool(&["report", "two words", ""])
    };
    let lines = output(&runner(), run).await.unwrap();
    let report: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(report["args"], serde_json::json!(["report", "two words", ""]));
    assert_eq!(report["note"], "remember");
    assert_eq!(report["stdin"], "línea uno\nline two");
    let folder = PathBuf::from(report["folder"].as_str().unwrap());
    assert_ne!(folder, std::env::current_dir().unwrap());
    assert!(!folder.exists(), "{} was left behind", folder.display());
}

#[tokio::test]
async fn a_tool_does_not_see_unrelated_variables() {
    let run = Invocation { env: vec![("ONLY_FOR_THIS_RUN", "1".into())], ..tool(&["variables"]) };
    let names = output(&runner(), run).await.unwrap();
    let has = |wanted: &str| names.iter().any(|name| name.eq_ignore_ascii_case(wanted));
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some(), "this test needs a variable to hide");
    assert!(!has("CARGO_MANIFEST_DIR"));
    assert!(has("PATH"));
    assert!(has("ONLY_FOR_THIS_RUN"));
}

#[tokio::test]
async fn input_ends_after_the_text_unless_it_must_stay_open() {
    let run = Invocation { stdin: "a\n".into(), ..tool(&["chat"]) };
    assert_eq!(output(&runner(), run.clone()).await.unwrap(), ["got a", "goodbye"]);

    let mut lines = runner().run(Invocation { keep_stdin_open: true, ..run }).await.unwrap();
    assert_eq!(lines.next().await, Some(Ok("got a".into())));
    let more = tokio::time::timeout(Duration::from_millis(300), lines.next()).await;
    assert!(more.is_err(), "the tool saw the end of its input: {more:?}");
    drop(lines);
    tokio::time::sleep(Duration::from_millis(500)).await;
}

#[tokio::test]
async fn a_crash_is_explained_with_the_tools_own_words() {
    let Err(ToolError::Failed(reason)) = output(&runner(), tool(&["fail"])).await else { panic!() };
    assert!(reason.contains('3') && reason.contains("something broke"), "{reason}");
}

#[tokio::test]
async fn neither_error_output_nor_unread_input_can_block_a_tool() {
    let run = Invocation { stdin: "y".repeat(1_000_000), ..tool(&["noisy"]) };
    assert_eq!(output(&runner(), run).await.unwrap(), ["done"]);
}

#[tokio::test]
async fn a_tool_that_takes_too_long_is_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let pulse = folder.path().join("pulse");
    let runner = runner_for(fake_tool(), Duration::from_secs(1));
    let result = output(&runner, tool(&["parent", pulse.to_str().unwrap()])).await;
    assert_eq!(result, Err(ToolError::TimedOut(1)));
    assert_stopped(&pulse).await;
}

#[tokio::test]
async fn walking_away_stops_the_tool_and_everything_it_started() {
    let folder = tempfile::tempdir().unwrap();
    let pulse = folder.path().join("pulse");
    let mut lines = runner().run(tool(&["parent", pulse.to_str().unwrap()])).await.unwrap();
    assert_eq!(lines.next().await, Some(Ok("started".into())));
    while size(&pulse) == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(lines);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_stopped(&pulse).await;
}

fn size(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |file| file.len())
}

async fn assert_stopped(pulse: &Path) {
    let before = size(pulse);
    assert!(before > 0, "the inner program never ran");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(size(pulse), before, "the inner program is still running");
}

#[tokio::test]
async fn a_program_that_is_not_there_is_reported_as_missing() {
    let nowhere = BTreeMap::from([("tool".to_owned(), PathBuf::from("no/such/file"))]);
    let runner = ProcessRunner::new(nowhere, Duration::from_secs(1));
    assert!(matches!(runner.require("tool"), Err(ToolError::NotInstalled(_))));
    assert!(matches!(runner.require("plankey-no-such-program"), Err(ToolError::NotInstalled(_))));
    assert!(matches!(output(&runner, tool(&[])).await, Err(ToolError::NotInstalled(_))));
}

/// npm installs tools on Windows as `.cmd` files.
#[cfg(windows)]
#[tokio::test]
async fn arguments_survive_a_cmd_file() {
    let folder = tempfile::tempdir().unwrap();
    let shim = folder.path().join("tool.cmd");
    std::fs::write(&shim, format!("@echo off\r\n\"{}\" %*\r\n", fake_tool().display())).unwrap();
    let args = ["report", "--tools", "", "two words", "a&b", "100%PATH%", "approval_policy=never"];
    let lines = output(&runner_for(shim, Duration::from_secs(20)), tool(&args)).await.unwrap();
    let report: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(report["args"], serde_json::json!(args));
}
