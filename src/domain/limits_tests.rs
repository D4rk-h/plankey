use super::*;

fn policy() -> LimitPolicy {
    LimitPolicy::new(vec![90.0, 70.0], 95.0).unwrap()
}

fn window(label: &str, used_percent: f64) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent, resets_at: None }
}

#[test]
fn low_usage_passes_quietly() {
    assert_eq!(policy().check(&[window("5-hour", 69.9)]), Verdict::Proceed(vec![]));
}

#[test]
fn reaching_a_warning_level_is_reported_once_at_the_highest_level() {
    let Verdict::Proceed(warnings) = policy().check(&[window("5-hour", 70.0), window("weekly", 93.0)]) else {
        panic!("should proceed");
    };
    let levels: Vec<_> = warnings.iter().map(|w| (w.window.label.as_str(), w.level)).collect();
    assert_eq!(levels, [("5-hour", 70.0), ("weekly", 90.0)]);
}

#[test]
fn reaching_the_stop_level_stops() {
    let weekly = window("weekly", 95.0);
    assert_eq!(policy().check(&[window("5-hour", 10.0), weekly.clone()]), Verdict::Stop(weekly));
}

#[test]
fn an_unreadable_percentage_stops_rather_than_passes() {
    assert!(matches!(policy().check(&[window("weekly", f64::NAN)]), Verdict::Stop(_)));
}

#[test]
fn a_policy_must_make_sense() {
    assert_eq!(LimitPolicy::new(vec![], 0.0), Err(InvalidPolicy));
    assert_eq!(LimitPolicy::new(vec![], 100.1), Err(InvalidPolicy));
    assert_eq!(LimitPolicy::new(vec![96.0], 95.0), Err(InvalidPolicy));
    assert_eq!(LimitPolicy::new(vec![-1.0], 95.0), Err(InvalidPolicy));
    assert_eq!(LimitPolicy::new(vec![], f64::NAN), Err(InvalidPolicy));
}

#[test]
fn a_window_describes_itself_for_people() {
    assert_eq!(window("weekly", 93.4).to_string(), "weekly limit 93% used");
}

#[test]
fn describing_a_nearly_full_window_never_rounds_up_to_full() {
    assert_eq!(window("weekly", 99.9).to_string(), "weekly limit 99% used");
}
