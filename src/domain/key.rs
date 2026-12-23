//! The key an app holds, and how much that app may spend.

use std::fmt;
use std::num::NonZeroU64;
use std::str::FromStr;

use thiserror::Error;

use super::limits::UsageWindow;
use super::time::Timestamp;

const LONGEST_NAME: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AppName(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("an app name can have up to 40 letters, digits, - and _")]
pub struct InvalidAppName;

impl AppName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for AppName {
    type Err = InvalidAppName;

    fn from_str(text: &str) -> Result<Self, InvalidAppName> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if (1..=LONGEST_NAME).contains(&text.len()) && text.chars().all(allowed) {
            Ok(Self(text.into()))
        } else {
            Err(InvalidAppName)
        }
    }
}

/// A one-way hash of a key. The key itself is never kept.
#[derive(Clone, PartialEq, Eq)]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn new(hash: String) -> Self {
        Self(hash)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Fingerprint(hidden)")
    }
}

/// Tokens an app has used, over two rolling periods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spent {
    pub five_hours: u64,
    pub week: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TokenCaps {
    pub five_hours: Option<NonZeroU64>,
    pub week: Option<NonZeroU64>,
}

impl TokenCaps {
    pub fn windows(&self, spent: Spent) -> Vec<UsageWindow> {
        [("app 5-hour", self.five_hours, spent.five_hours), ("app weekly", self.week, spent.week)]
            .into_iter()
            .filter_map(|(label, cap, spent)| {
                Some(UsageWindow {
                    label: label.into(),
                    used_percent: spent as f64 * 100.0 / cap?.get() as f64,
                    resets_at: None,
                })
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppKey {
    pub name: AppName,
    pub fingerprint: Fingerprint,
    pub caps: TokenCaps,
    pub created_at: Timestamp,
}

#[cfg(test)]
#[path = "key_tests.rs"]
mod tests;
