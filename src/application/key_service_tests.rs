use super::*;
use crate::application::fakes::*;

fn service() -> (KeyService, Arc<MemoryKeys>) {
    let keys = Arc::new(MemoryKeys::default());
    (KeyService::new(keys.clone(), Arc::new(PlainSecrets), FakeClock::new()), keys)
}

fn name(text: &str) -> AppName {
    text.parse().unwrap()
}

#[test]
fn a_new_key_is_shown_once_and_only_its_fingerprint_is_kept() {
    let (service, keys) = service();
    let secret = service.create(name("notes"), TokenCaps::default()).unwrap();
    assert_eq!(secret, "sk-local-test");
    let stored = keys.all().unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].fingerprint, PlainSecrets.fingerprint(&secret));
    assert_eq!(stored[0].created_at.as_unix_seconds(), NOW);
}

#[test]
fn each_app_has_one_key() {
    let (service, keys) = service();
    service.create(name("notes"), TokenCaps::default()).unwrap();
    let again = service.create(name("notes"), TokenCaps::default());
    assert_eq!(again, Err(KeyError::NameTaken(name("notes"))));
    assert_eq!(keys.all().unwrap().len(), 1);
}

#[test]
fn revoking_removes_only_that_app() {
    let (service, _) = service();
    service.create(name("notes"), TokenCaps::default()).unwrap();
    service.create(name("blog"), TokenCaps::default()).unwrap();
    service.revoke(&name("notes")).unwrap();
    let left: Vec<String> = service.list().unwrap().iter().map(|key| key.name.to_string()).collect();
    assert_eq!(left, ["blog"]);
}

#[test]
fn revoking_an_unknown_app_says_so() {
    let (service, _) = service();
    assert_eq!(service.revoke(&name("ghost")), Err(KeyError::NoSuchApp(name("ghost"))));
}
