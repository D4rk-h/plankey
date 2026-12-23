//! Settings from `config.toml` in plankey's home folder.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::num::{NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

use crate::domain::limits::{InvalidPolicy, LimitPolicy};
use crate::domain::model::ProviderId;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    /// Percentages of a plan or cap that give a warning.
    pub warn_at: Vec<f64>,
    /// Percentage of a plan where plankey stops sending requests.
    pub stop_at: f64,
    pub timeout_seconds: NonZeroU64,
    pub max_parallel: NonZeroUsize,
    /// OpenCode logins apps may use. Others can charge per request.
    pub opencode_providers: Vec<String>,
    /// Where to find tools that are not on the PATH.
    pub tools: BTreeMap<String, PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: 8787,
            warn_at: vec![70.0, 90.0],
            stop_at: 95.0,
            timeout_seconds: const { NonZeroU64::new(600).unwrap() },
            max_parallel: const { NonZeroUsize::new(3).unwrap() },
            opencode_providers: vec!["opencode-go".into()],
            tools: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Error)]
#[error("{}: {reason}", path.display())]
pub struct ConfigError {
    path: PathBuf,
    reason: String,
}

impl Config {
    pub fn load(home: &Path) -> Result<Self, ConfigError> {
        let path = home.join("config.toml");
        let parsed = match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.to_string()),
        };
        parsed.map_err(|reason| ConfigError { path, reason })
    }

    fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        config.plan_policy().map_err(|error| error.to_string())?;
        let known = |name: &str| ProviderId::ALL.iter().any(|provider| provider.as_str() == name);
        match config.tools.keys().find(|name| !known(name)) {
            Some(name) => Err(format!("[tools] has no tool called \"{name}\"")),
            None => Ok(config),
        }
    }

    pub fn plan_policy(&self) -> Result<LimitPolicy, InvalidPolicy> {
        LimitPolicy::new(self.warn_at.clone(), self.stop_at)
    }

    /// An app may use its cap completely; only the plan needs a safety margin.
    pub fn app_policy(&self) -> Result<LimitPolicy, InvalidPolicy> {
        LimitPolicy::new(self.warn_at.clone(), 100.0)
    }

    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_seconds.get())
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
