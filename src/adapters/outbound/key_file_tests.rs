use std::num::NonZeroU64;

use super::*;

fn key(name: &str) -> AppKey {
    AppKey {
        name: name.parse().unwrap(),
        fingerprint: Fingerprint::new("ab12".into()),
        caps: TokenCaps { five_hours: NonZeroU64::new(500), week: None },
        created_at: Timestamp::from_unix_seconds(1_800_000_000),
    }
}

#[test]
fn keys_survive_a_restart() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("new folder").join("keys.json");
    let keys = [key("notes"), key("blog")];
    KeyFile::new(path.clone()).replace_all(&keys).unwrap();
    assert_eq!(KeyFile::new(path).all().unwrap(), keys);
}

#[test]
fn no_file_means_no_keys() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(KeyFile::new(home.path().join("keys.json")).all(), Ok(vec![]));
}

#[test]
fn a_damaged_file_is_an_error_and_not_an_empty_list() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("keys.json");
    for damaged in ["", "{", r#"[{"name":"not a name!","fingerprint":"x","created_at":1}]"#] {
        std::fs::write(&path, damaged).unwrap();
        let error = KeyFile::new(path.clone()).all().unwrap_err();
        assert!(error.to_string().contains("keys.json"), "{error}");
    }
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("keys.json");
    KeyFile::new(path.clone()).replace_all(&[key("notes")]).unwrap();
    assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
}
