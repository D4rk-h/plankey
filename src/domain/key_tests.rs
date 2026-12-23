use std::num::NonZeroU64;

use super::*;

#[test]
fn app_names_are_short_and_simple() {
    for good in ["notes", "my-app_2", "A"] {
        assert_eq!(good.parse::<AppName>().unwrap().as_str(), good);
    }
    let long = "a".repeat(41);
    for bad in ["", "my app", "<b>", "../x", "é", long.as_str()] {
        assert_eq!(bad.parse::<AppName>(), Err(InvalidAppName), "{bad:?} was accepted");
    }
}

#[test]
fn an_app_without_caps_has_nothing_to_check() {
    let spent = Spent { five_hours: 1_000_000, week: 9_000_000 };
    assert_eq!(TokenCaps::default().windows(spent), vec![]);
}

#[test]
fn caps_turn_spending_into_percentages() {
    let caps = TokenCaps { five_hours: NonZeroU64::new(1000), week: NonZeroU64::new(10_000) };
    let windows = caps.windows(Spent { five_hours: 250, week: 9_000 });
    let seen: Vec<_> = windows.iter().map(|w| (w.label.as_str(), w.used_percent)).collect();
    assert_eq!(seen, [("app 5-hour", 25.0), ("app weekly", 90.0)]);
}

#[test]
fn a_fingerprint_never_prints_its_contents() {
    let shown = format!("{:?}", Fingerprint::new("abc123".into()));
    assert!(!shown.contains("abc123"), "{shown}");
}
