//! What each app used, one JSON line per request. Never what was said.

use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use super::files;
use crate::application::ports::{Spend, StoreError, UsageLedger};
use crate::domain::key::AppName;
use crate::domain::time::{ONE_WEEK, Timestamp};

/// Read once and then kept in memory: limits are checked on every request.
pub struct UsageFile {
    path: PathBuf,
    state: Mutex<State>,
}

struct State {
    lines: Vec<Line>,
    /// A crash can cut off the last line; the next one must not be glued to it.
    ends_mid_line: bool,
}

#[derive(Serialize, Deserialize)]
struct Line {
    at: i64,
    app: String,
    model: String,
    input: u64,
    output: u64,
    estimated: bool,
}

impl UsageFile {
    pub fn open(path: PathBuf) -> Result<Self, StoreError> {
        let text = files::read(&path)?.unwrap_or_default();
        let lines = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        let ends_mid_line = !text.is_empty() && !text.ends_with('\n');
        Ok(Self { path, state: Mutex::new(State { lines, ends_mid_line }) })
    }

    /// Forgets everything older than the longest limit. Only for the running server,
    /// because another process may be adding lines.
    pub fn compact(&self, now: Timestamp) -> Result<(), StoreError> {
        let mut state = self.state();
        let oldest = now.before(ONE_WEEK).as_unix_seconds();
        state.lines.retain(|line| line.at >= oldest);
        let text: String = state.lines.iter().map(Line::to_text).collect();
        files::replace(&self.path, &text)?;
        state.ends_mid_line = false;
        Ok(())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn append(&self, text: &str) -> std::io::Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        File::options().create(true).append(true).open(&self.path)?.write_all(text.as_bytes())
    }
}

impl UsageLedger for UsageFile {
    fn record(&self, spend: &Spend) -> Result<(), StoreError> {
        let mut state = self.state();
        let line = Line::from(spend);
        let separator = if state.ends_mid_line { "\n" } else { "" };
        let written = self.append(&format!("{separator}{}", line.to_text()));
        // Counted even if it could not be saved, so limits hold until a restart.
        state.lines.push(line);
        state.ends_mid_line = written.is_err();
        written.map_err(|error| files::problem(&self.path, error))
    }

    fn tokens_since(&self, app: &AppName, since: Timestamp) -> Result<u64, StoreError> {
        let state = self.state();
        let recent = state.lines.iter().filter(|line| line.app == app.as_str() && line.at >= since.as_unix_seconds());
        Ok(recent.map(|line| line.input.saturating_add(line.output)).fold(0, u64::saturating_add))
    }
}

impl Line {
    fn to_text(&self) -> String {
        let mut text = serde_json::to_string(self).expect("numbers and text always fit in JSON");
        text.push('\n');
        text
    }
}

impl From<&Spend> for Line {
    fn from(spend: &Spend) -> Self {
        Self {
            at: spend.at.as_unix_seconds(),
            app: spend.app.to_string(),
            model: spend.choice.to_string(),
            input: spend.usage.input,
            output: spend.usage.output,
            estimated: spend.usage.estimated,
        }
    }
}

#[cfg(test)]
#[path = "usage_file_tests.rs"]
mod tests;
