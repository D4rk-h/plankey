//! How much is left, as a page for people and as JSON for programs.

use std::fmt::Write;

use axum::response::{Html, IntoResponse};
use serde_json::{Value, json};

use crate::adapters::inbound::wording::{thousands, time_left};
use crate::application::status_service::{AppStatus, Level, StatusReport, ToolState, ToolStatus, WindowStatus};
use crate::domain::time::Timestamp;

const STYLE: &str = include_str!("status_page.css");
/// No scripts and nothing from elsewhere, whatever a tool's error message contains.
const ONLY_THIS_PAGE: &str = "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'";

pub(super) fn html(report: &StatusReport, address: &str) -> impl IntoResponse + use<> {
    let plans: String = report.tools.iter().map(|tool| tool_card(tool, report.at)).collect();
    let mut apps: String = report.apps.iter().map(|app| app_card(app, report.at)).collect();
    if apps.is_empty() {
        apps = "<p>No app has a key yet. Create one with <code>plankey key create my-app</code></p>".into();
    }
    let address = escape(address);
    let page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"refresh\" content=\"60\">\n<title>plankey</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n\
         <h1>plankey</h1>\n<p class=\"quiet\">Updates every minute</p>\n\
         <h2>Your plans</h2>\n{plans}\
         <h2>Your apps</h2>\n{apps}\
         <h2>Connect an app</h2>\n<div class=\"card\">\n<p>Address: <code>{address}</code></p>\n\
         <p>Key: the one <code>plankey key create</code> showed you</p>\n\
         <p>Model: <code>claude/sonnet</code>, or with an effort <code>claude/sonnet@low</code></p>\n</div>\n\
         </body>\n</html>\n"
    );
    ([("content-security-policy", ONLY_THIS_PAGE)], Html(page))
}

fn tool_card(tool: &ToolStatus, now: Timestamp) -> String {
    let body = match &tool.state {
        ToolState::Measured(windows) => limits(windows, now),
        ToolState::NotReported => "<p class=\"quiet\">Ready. This tool does not say how much of its plan is used, so give each app a cap.</p>\n".into(),
        ToolState::Unavailable(error) => format!("<p class=\"quiet\">Not available: {}</p>\n", escape(&error.to_string())),
    };
    format!("<div class=\"card\">\n<h3>{}</h3>\n{body}</div>\n", tool.provider.display_name())
}

fn app_card(app: &AppStatus, now: Timestamp) -> String {
    format!(
        "<div class=\"card\">\n<h3>{}</h3>\n<p class=\"quiet\">{} tokens in the last 5 hours, {} in the last week</p>\n{}</div>\n",
        escape(app.name.as_str()),
        thousands(app.spent.five_hours),
        thousands(app.spent.week),
        limits(&app.windows, now)
    )
}

fn limits(windows: &[WindowStatus], now: Timestamp) -> String {
    windows.iter().fold(String::new(), |mut html, WindowStatus { window, level }| {
        let label = escape(&window.label);
        let percent = window.used_percent.clamp(0.0, 100.0);
        let resets = window.resets_at.map(|at| format!(", resets in {}", time_left(now, at))).unwrap_or_default();
        let note = match level {
            Level::Fine => "",
            Level::Warned => " <strong>getting full</strong>",
            Level::Stopped => " <strong>stopped here</strong>",
        };
        let _ = write!(
            html,
            "<div class=\"limit {}\">\n<p><span>{label}{note}</span><span>{:.0}% used{resets}</span></p>\n\
             <progress max=\"100\" value=\"{percent:.0}\" aria-label=\"{label}\"></progress>\n</div>\n",
            level_name(*level),
            window.used_percent.floor()
        );
        html
    })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

pub(super) fn json(report: &StatusReport) -> Value {
    json!({
        "tools": report.tools.iter().map(tool_json).collect::<Vec<_>>(),
        "apps": report.apps.iter().map(app_json).collect::<Vec<_>>(),
    })
}

fn tool_json(tool: &ToolStatus) -> Value {
    let name = tool.provider.as_str();
    match &tool.state {
        ToolState::Measured(windows) => json!({"tool": name, "state": "ready", "limits": limits_json(windows)}),
        ToolState::NotReported => json!({"tool": name, "state": "ready", "limits": null}),
        ToolState::Unavailable(error) => json!({"tool": name, "state": "unavailable", "problem": error.to_string()}),
    }
}

fn app_json(app: &AppStatus) -> Value {
    json!({
        "app": app.name.as_str(),
        "tokens_5_hours": app.spent.five_hours,
        "tokens_week": app.spent.week,
        "limits": limits_json(&app.windows),
    })
}

fn limits_json(windows: &[WindowStatus]) -> Vec<Value> {
    let limit = |WindowStatus { window, level }: &WindowStatus| {
        json!({
            "limit": window.label,
            "used_percent": window.used_percent,
            "resets_at": window.resets_at.map(Timestamp::as_unix_seconds),
            "level": level_name(*level),
        })
    };
    windows.iter().map(limit).collect()
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Fine => "fine",
        Level::Warned => "warned",
        Level::Stopped => "stopped",
    }
}
