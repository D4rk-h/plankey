use super::*;

#[test]
fn keys_that_could_cause_a_bill_are_not_passed_on() {
    for name in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_BASE_URL",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "MOONSHOT_API_KEY",
        "CLAUDE_CODE_USE_BEDROCK",
        "AWS_PROFILE",
        "NODE_OPTIONS",
    ] {
        assert!(!is_passed_on(name), "{name}");
    }
}

#[test]
fn what_a_tool_needs_to_find_its_login_and_network_is_passed_on() {
    for name in [
        "PATH",
        "Path",
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "SystemRoot",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "HTTPS_PROXY",
        "https_proxy",
        "XDG_DATA_HOME",
    ] {
        assert!(is_passed_on(name), "{name}");
    }
}

#[test]
fn a_persons_choice_not_to_be_tracked_is_passed_on() {
    for name in ["DO_NOT_TRACK", "DISABLE_TELEMETRY", "KIMI_DISABLE_TELEMETRY"] {
        assert!(is_passed_on(name), "{name}");
    }
}

#[test]
fn old_folders_from_an_interrupted_run_are_deleted_and_nothing_else() {
    let temp = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        std::fs::create_dir(temp.path().join(name)).unwrap();
        std::fs::write(temp.path().join(name).join("instructions.md"), "private").unwrap();
    };
    make("plankey-run-abc");
    make("plankey-notes");
    make("something-else");
    let left = || {
        let entries = std::fs::read_dir(temp.path()).unwrap();
        let mut names: Vec<String> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    };

    delete_leftovers(temp.path(), Duration::from_secs(3600));
    assert_eq!(left().len(), 3, "a recent folder may still be in use");

    delete_leftovers(temp.path(), Duration::ZERO);
    assert_eq!(left(), ["plankey-notes", "something-else"]);
}

/// Windows keeps a folder locked for a moment after the last program in it has ended.
#[cfg(windows)]
#[tokio::test]
async fn a_folder_that_is_busy_a_little_longer_is_still_deleted() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    let busy = std::fs::File::options().create_new(true).write(true).share_mode(0).open(path.join("busy")).unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(busy);
    });
    delete(folder).await;
    assert!(!path.exists());
}
