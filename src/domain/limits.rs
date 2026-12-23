//! When to warn and when to stop.

use std::fmt;

use thiserror::Error;

use super::time::Timestamp;

/// One limit, such as "5-hour" or "weekly", and how much of it is gone.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageWindow {
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Option<Timestamp>,
}

impl fmt::Display for UsageWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} limit {:.0}% used", self.label, self.used_percent.floor())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlanUsage {
    Measured(Vec<UsageWindow>),
    /// The tool has no way to say how much of the plan is left.
    NotReported,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
    pub window: UsageWindow,
    pub level: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Proceed(Vec<Warning>),
    Stop(UsageWindow),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("warning levels must be between 0 and the stop level, and the stop level between 0 and 100")]
pub struct InvalidPolicy;

#[derive(Debug, Clone, PartialEq)]
pub struct LimitPolicy {
    warn_at: Vec<f64>,
    stop_at: f64,
}

impl LimitPolicy {
    pub fn new(warn_at: Vec<f64>, stop_at: f64) -> Result<Self, InvalidPolicy> {
        let stop_makes_sense = stop_at > 0.0 && stop_at <= 100.0;
        let warnings_make_sense = warn_at.iter().all(|level| (0.0..stop_at).contains(level));
        if stop_makes_sense && warnings_make_sense { Ok(Self { warn_at, stop_at }) } else { Err(InvalidPolicy) }
    }

    pub fn check(&self, windows: &[UsageWindow]) -> Verdict {
        match windows.iter().find(|window| !self.has_room(window)) {
            Some(full) => Verdict::Stop(full.clone()),
            None => Verdict::Proceed(windows.iter().filter_map(|w| self.warning(w)).collect()),
        }
    }

    /// Written so that a value that is not a number counts as full.
    fn has_room(&self, window: &UsageWindow) -> bool {
        window.used_percent < self.stop_at
    }

    fn warning(&self, window: &UsageWindow) -> Option<Warning> {
        self.warn_at
            .iter()
            .copied()
            .filter(|level| window.used_percent >= *level)
            .max_by(f64::total_cmp)
            .map(|level| Warning { window: window.clone(), level })
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
