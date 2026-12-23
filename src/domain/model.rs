//! Which tool answers, with which model, thinking how hard.

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

const LONGEST_NAME: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProviderId {
    Claude,
    Codex,
    OpenCode,
    Kimi,
}

impl ProviderId {
    pub const ALL: [Self; 4] = [Self::Claude, Self::Codex, Self::OpenCode, Self::Kimi];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Kimi => "kimi",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Kimi => "Kimi Code",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    pub const ALL: [Self; 5] = [Self::Low, Self::Medium, Self::High, Self::XHigh, Self::Max];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }
}

impl FromStr for Effort {
    type Err = ModelError;

    fn from_str(text: &str) -> Result<Self, ModelError> {
        Self::ALL
            .into_iter()
            .find(|effort| effort.as_str() == text)
            .ok_or_else(|| ModelError::UnknownEffort(text.into()))
    }
}

/// A model name that is safe to hand to a command-line tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRef {
    provider: ProviderId,
    name: String,
}

impl ModelRef {
    pub fn new(provider: ProviderId, name: &str) -> Result<Self, ModelError> {
        if !is_safe_name(name) {
            return Err(ModelError::InvalidName(name.into()));
        }
        Ok(Self { provider, name: name.into() })
    }

    pub fn provider(&self) -> ProviderId {
        self.provider
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Every `/` part must start with a letter or digit, so a name can never be
/// mistaken for an option (`--x`), a path (`../x`) or shell syntax.
fn is_safe_name(name: &str) -> bool {
    let is_safe_part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric())
            && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-:".contains(c))
    };
    name.len() <= LONGEST_NAME && name.split('/').all(is_safe_part)
}

impl fmt::Display for ModelRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.provider.as_str(), self.name)
    }
}

/// Written as `tool/model` or `tool/model@effort`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    pub model: ModelRef,
    pub effort: Option<Effort>,
}

impl fmt::Display for ModelChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.effort {
            Some(effort) => write!(f, "{}@{}", self.model, effort.as_str()),
            None => self.model.fmt(f),
        }
    }
}

impl FromStr for ModelChoice {
    type Err = ModelError;

    fn from_str(text: &str) -> Result<Self, ModelError> {
        let (tool, rest) = text.split_once('/').ok_or_else(|| ModelError::MissingTool(text.into()))?;
        let provider = ProviderId::ALL
            .into_iter()
            .find(|provider| provider.as_str() == tool)
            .ok_or_else(|| ModelError::UnknownTool(tool.into()))?;
        let (name, effort) = match rest.split_once('@') {
            Some((name, effort)) => (name, Some(effort.parse()?)),
            None => (rest, None),
        };
        Ok(Self { model: ModelRef::new(provider, name)?, effort })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ModelError {
    #[error("\"{0}\" does not say which tool to use. Write it as tool/model, for example claude/sonnet")]
    MissingTool(String),
    #[error("there is no tool called \"{0}\". Use claude, codex, opencode or kimi")]
    UnknownTool(String),
    #[error("there is no effort called \"{0}\". Use low, medium, high, xhigh or max")]
    UnknownEffort(String),
    #[error("\"{0}\" is not a valid model name")]
    InvalidName(String),
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
