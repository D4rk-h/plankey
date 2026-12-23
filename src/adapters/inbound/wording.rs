//! Numbers and times the way people read them.

use crate::domain::time::Timestamp;

pub(super) fn time_left(now: Timestamp, until: Timestamp) -> String {
    let minutes = (until.as_unix_seconds() - now.as_unix_seconds()) / 60;
    let (days, hours) = (minutes / (24 * 60), minutes / 60 % 24);
    match (days, hours) {
        (1.., _) => format!("{days} d {hours} h"),
        (_, 1..) => format!("{hours} h {} min", minutes % 60),
        _ if minutes >= 1 => format!("{minutes} min"),
        _ => "under a minute".into(),
    }
}

pub(super) fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_left_uses_the_two_largest_units() {
        let left =
            |seconds: i64| time_left(Timestamp::from_unix_seconds(1000), Timestamp::from_unix_seconds(1000 + seconds));
        assert_eq!(left(2 * 86400 + 3 * 3600 + 59), "2 d 3 h");
        assert_eq!(left(3 * 3600 + 20 * 60), "3 h 20 min");
        assert_eq!(left(5 * 60 + 59), "5 min");
        assert_eq!(left(59), "under a minute");
        assert_eq!(left(-10), "under a minute");
    }

    #[test]
    fn large_numbers_are_grouped() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(12_345_678), "12,345,678");
    }
}
