//! App keys in a JSON file. Only fingerprints are stored, never the keys.

use std::num::NonZeroU64;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::files;
use crate::application::ports::{KeyStore, StoreError};
use crate::domain::key::{AppKey, Fingerprint, InvalidAppName, TokenCaps};
use crate::domain::time::Timestamp;

/// Read again for every request, so a revoked key stops working at once.
pub struct KeyFile {
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    name: String,
    fingerprint: String,
    five_hour_cap: Option<NonZeroU64>,
    week_cap: Option<NonZeroU64>,
    created_at: i64,
}

impl KeyFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl KeyStore for KeyFile {
    fn all(&self) -> Result<Vec<AppKey>, StoreError> {
        let Some(text) = files::read(&self.path)? else { return Ok(vec![]) };
        let entries: Vec<Entry> = serde_json::from_str(&text).map_err(|error| files::problem(&self.path, error))?;
        let keys: Result<_, _> = entries.into_iter().map(AppKey::try_from).collect();
        keys.map_err(|error| files::problem(&self.path, error))
    }

    fn replace_all(&self, keys: &[AppKey]) -> Result<(), StoreError> {
        let entries: Vec<Entry> = keys.iter().map(Entry::from).collect();
        let text = serde_json::to_string_pretty(&entries).map_err(|error| files::problem(&self.path, error))?;
        files::replace(&self.path, &text)
    }
}

impl From<&AppKey> for Entry {
    fn from(key: &AppKey) -> Self {
        Self {
            name: key.name.to_string(),
            fingerprint: key.fingerprint.as_str().into(),
            five_hour_cap: key.caps.five_hours,
            week_cap: key.caps.week,
            created_at: key.created_at.as_unix_seconds(),
        }
    }
}

impl TryFrom<Entry> for AppKey {
    type Error = InvalidAppName;

    fn try_from(entry: Entry) -> Result<Self, InvalidAppName> {
        Ok(Self {
            name: entry.name.parse()?,
            fingerprint: Fingerprint::new(entry.fingerprint),
            caps: TokenCaps { five_hours: entry.five_hour_cap, week: entry.week_cap },
            created_at: Timestamp::from_unix_seconds(entry.created_at),
        })
    }
}

#[cfg(test)]
#[path = "key_file_tests.rs"]
mod tests;
