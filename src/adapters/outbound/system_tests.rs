use super::*;

#[test]
fn keys_are_long_random_and_recognisable() {
    let (one, two) = (RandomKeys.generate(), RandomKeys.generate());
    assert_ne!(one, two);
    let random = one.strip_prefix("sk-local-").unwrap();
    assert_eq!(random.len(), 64, "256 random bits, written in hex");
    assert!(random.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn the_fingerprint_is_sha_256() {
    // The published test value for "abc".
    let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(RandomKeys.fingerprint("abc").as_str(), expected);
}

#[test]
fn the_clock_tells_the_current_time() {
    let now = SystemClock.now().as_unix_seconds();
    assert!(now > 1_790_000_000 && now < 10_000_000_000, "{now}");
}
