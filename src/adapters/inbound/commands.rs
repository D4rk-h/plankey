//! What people can type.

use std::num::NonZeroU64;

use clap::{Parser, Subcommand};

use super::wording::{thousands, time_left};
use crate::application::key_service::{KeyError, KeyService};
use crate::application::status_service::{Level, StatusReport, ToolState, WindowStatus};
use crate::domain::key::{AppKey, AppName, TokenCaps};
use crate::domain::time::Timestamp;

/// Use your own coding plan from your own apps, through a local API key.
#[derive(Debug, Parser)]
#[command(version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Start answering apps on this PC
    Serve {
        /// Use another port than the one in config.toml
        #[arg(long)]
        port: Option<u16>,
    },
    /// Create, list and revoke the keys your apps use
    Key {
        #[command(subcommand)]
        command: KeyCommand,
    },
    /// Show how much of your plans and caps is used
    Status,
}

#[derive(Debug, Subcommand)]
pub enum KeyCommand {
    /// Create a key for one app and show it once
    Create {
        /// A name for the app, such as my-notes
        name: AppName,
        /// The most tokens it may use in any 5 hours
        #[arg(long = "cap-5h", value_name = "TOKENS")]
        cap_5h: Option<NonZeroU64>,
        /// The most tokens it may use in any 7 days
        #[arg(long, value_name = "TOKENS")]
        cap_week: Option<NonZeroU64>,
    },
    /// List the apps that have a key
    List,
    /// Make an app's key stop working
    Revoke { name: AppName },
}

/// Does what was asked and returns the text to show.
pub fn run_key_command(service: &KeyService, command: KeyCommand, address: &str) -> Result<String, KeyError> {
    match command {
        KeyCommand::Create { name, cap_5h, cap_week } => {
            let title = format!("Key for {name}. It is shown only now, so copy it:");
            let secret = service.create(name, TokenCaps { five_hours: cap_5h, week: cap_week })?;
            Ok(format!(
                "{title}\n\n  {secret}\n\nIn the app, use:\n  Address  {address}\n  Key      the key above\n  \
                 Model    claude/sonnet, or claude/sonnet@low to choose an effort"
            ))
        }
        KeyCommand::List => {
            let keys: Vec<String> = service.list()?.iter().map(describe).collect();
            Ok(if keys.is_empty() {
                "No keys yet. Create one with: plankey key create my-app".into()
            } else {
                keys.join("\n")
            })
        }
        KeyCommand::Revoke { name } => {
            service.revoke(&name)?;
            Ok(format!("The key for {name} no longer works"))
        }
    }
}

fn describe(key: &AppKey) -> String {
    let created = jiff::Timestamp::from_second(key.created_at.as_unix_seconds()).unwrap_or_default();
    let cap = |cap: Option<NonZeroU64>, span: &str| {
        cap.map(|cap| format!(", at most {} tokens per {span}", thousands(cap.get()))).unwrap_or_default()
    };
    let caps = cap(key.caps.five_hours, "5 hours") + &cap(key.caps.week, "week");
    format!("{}, created {}{caps}", key.name, created.strftime("%Y-%m-%d"))
}

pub fn status_text(report: &StatusReport) -> String {
    let mut lines = vec![];
    for tool in &report.tools {
        lines.push(tool.provider.display_name().to_owned());
        match &tool.state {
            ToolState::Measured(windows) => lines.extend(limit_lines(windows, report.at)),
            ToolState::NotReported => lines.push("  ready, but does not say how much of its plan is used".into()),
            ToolState::Unavailable(error) => lines.push(format!("  not available: {error}")),
        }
    }
    for app in &report.apps {
        let (five_hours, week) = (thousands(app.spent.five_hours), thousands(app.spent.week));
        lines.push(format!("\n{}", app.name));
        lines.push(format!("  {five_hours} tokens in the last 5 hours, {week} in the last week"));
        lines.extend(limit_lines(&app.windows, report.at));
    }
    lines.join("\n")
}

fn limit_lines(windows: &[WindowStatus], now: Timestamp) -> impl Iterator<Item = String> {
    windows.iter().map(move |WindowStatus { window, level }| {
        let resets = window.resets_at.map(|at| format!(", resets in {}", time_left(now, at))).unwrap_or_default();
        let note = match level {
            Level::Fine => "",
            Level::Warned => " (getting full)",
            Level::Stopped => " (stopped here)",
        };
        format!("  {window}{resets}{note}")
    })
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
