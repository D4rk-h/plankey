use super::*;

fn load(text: &str) -> Result<Config, ConfigError> {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), text).unwrap();
    Config::load(home.path())
}

#[test]
fn everything_has_a_sensible_default() {
    let home = tempfile::tempdir().unwrap();
    let config = Config::load(home.path()).unwrap();
    assert_eq!(config, load("").unwrap());
    assert_eq!(config.port, 8787);
    assert_eq!((config.warn_at.clone(), config.stop_at), (vec![70.0, 90.0], 95.0));
    assert_eq!(config.timeout(), Duration::from_secs(600));
    assert_eq!(config.max_parallel.get(), 3);
    assert_eq!(config.opencode_providers, ["opencode-go"]);
    assert!(config.tools.is_empty());
}

#[test]
fn settings_can_be_changed_one_by_one() {
    let config = load("stop_at = 80\nwarn_at = [50]\n[tools]\ncodex = 'C:\\tools\\codex.exe'").unwrap();
    assert_eq!((config.warn_at.clone(), config.stop_at), (vec![50.0], 80.0));
    assert_eq!(config.tools["codex"], PathBuf::from(r"C:\tools\codex.exe"));
    assert_eq!(config.port, 8787);
}

#[test]
fn mistakes_are_pointed_out_instead_of_ignored() {
    let mistakes = [
        ("stopat = 80", "stopat"),
        ("stop_at = 120", "stop level"),
        ("warn_at = [99]", "warning levels"),
        ("max_parallel = 0", "nonzero"),
        ("timeout_seconds = 0", "nonzero"),
        ("[tools]\ncursor = 'x'", "cursor"),
        ("port = 'x'", "port"),
    ];
    for (text, hint) in mistakes {
        let error = load(text).unwrap_err().to_string();
        assert!(error.contains(hint) && error.contains("config.toml"), "{text}: {error}");
    }
}
