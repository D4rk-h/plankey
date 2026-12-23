use super::*;

#[test]
fn only_one_server_can_use_a_home_folder() {
    let home = tempfile::tempdir().unwrap();
    let first = ServerLock::take(home.path()).unwrap();
    let second = ServerLock::take(home.path()).err().unwrap();
    assert!(second.to_string().contains("already running"), "{second}");
    drop(first);
    assert!(ServerLock::take(home.path()).is_ok());
}

#[test]
fn replacing_a_file_leaves_no_temporary_files() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("a.json");
    replace(&path, "one").unwrap();
    replace(&path, "two").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
    assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 1);
}
