use super::*;
use crate::domain::chat::TokenUsage;

const NOW: i64 = 1_800_000_000;
const WEEK: i64 = 7 * 24 * 60 * 60;

fn spend(app: &str, at: i64, tokens: u64) -> Spend {
    Spend {
        at: Timestamp::from_unix_seconds(at),
        app: app.parse().unwrap(),
        choice: "claude/sonnet@low".parse().unwrap(),
        usage: TokenUsage::reported(tokens, 1),
    }
}

fn since(file: &UsageFile, app: &str, at: i64) -> u64 {
    file.tokens_since(&app.parse().unwrap(), Timestamp::from_unix_seconds(at)).unwrap()
}

#[test]
fn usage_survives_a_restart_and_is_counted_per_app() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("new folder").join("usage.jsonl");
    let file = UsageFile::open(path.clone()).unwrap();
    file.record(&spend("notes", NOW - 100, 9)).unwrap();
    file.record(&spend("notes", NOW, 19)).unwrap();
    file.record(&spend("blog", NOW, 99)).unwrap();

    for file in [file, UsageFile::open(path).unwrap()] {
        assert_eq!(since(&file, "notes", NOW - 100), 30);
        assert_eq!(since(&file, "notes", NOW - 99), 20);
        assert_eq!(since(&file, "blog", 0), 100);
        assert_eq!(since(&file, "other", 0), 0);
    }
}

#[test]
fn a_line_cut_off_by_a_crash_does_not_lose_the_others() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("usage.jsonl");
    UsageFile::open(path.clone()).unwrap().record(&spend("notes", NOW, 9)).unwrap();
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(r#"{"at":18000"#);
    std::fs::write(&path, text).unwrap();

    let file = UsageFile::open(path.clone()).unwrap();
    assert_eq!(since(&file, "notes", 0), 10);
    file.record(&spend("notes", NOW, 9)).unwrap();
    assert_eq!(since(&UsageFile::open(path).unwrap(), "notes", 0), 20, "the next line must start fresh");
}

#[test]
fn compacting_forgets_what_no_limit_needs_any_more() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("usage.jsonl");
    let file = UsageFile::open(path.clone()).unwrap();
    file.record(&spend("notes", NOW - WEEK - 1, 9)).unwrap();
    file.record(&spend("notes", NOW - WEEK, 19)).unwrap();
    file.compact(Timestamp::from_unix_seconds(NOW)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
    assert_eq!(since(&UsageFile::open(path).unwrap(), "notes", 0), 20);
}

#[test]
fn messages_are_never_written_down() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("usage.jsonl");
    UsageFile::open(path.clone()).unwrap().record(&spend("notes", NOW, 9)).unwrap();
    let line: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let expected = serde_json::json!({"at": NOW, "app": "notes", "model": "claude/sonnet@low", "input": 9, "output": 1, "estimated": false});
    assert_eq!(line, expected);
}
