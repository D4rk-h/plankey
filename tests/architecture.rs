//! Keeps the hexagon a hexagon: dependencies may only point inward.

use std::path::{Path, PathBuf};

/// Code under the first path may not mention any of the words.
const RULES: [(&str, &[&str]); 5] = [
    (
        "domain",
        &[
            "crate::application",
            "crate::adapters",
            "crate::config",
            "crate::bootstrap",
            "tokio",
            "serde",
            "axum",
            "async ",
            "std::fs",
            "std::env",
            "std::process",
        ],
    ),
    (
        "application",
        &[
            "crate::adapters",
            "crate::config",
            "crate::bootstrap",
            "serde",
            "axum",
            "clap",
            "std::fs",
            "std::env",
            "std::process",
            "tokio::process",
        ],
    ),
    ("adapters", &["crate::bootstrap", "crate::config"]),
    ("adapters/inbound", &["outbound"]),
    ("adapters/outbound", &["inbound"]),
];

fn violations(layer: &str, code: &str) -> Vec<String> {
    let forbidden = RULES.iter().filter(|(rule, _)| layer == *rule || layer.starts_with(&format!("{rule}/")));
    let words = forbidden.flat_map(|(_, words)| words.iter());
    words.filter(|word| code.contains(**word)).map(|word| format!("{layer} uses {word}")).collect()
}

fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries
        .flat_map(|path| if path.is_dir() { rust_files(&path) } else { vec![path] })
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .collect()
}

#[test]
fn every_dependency_points_inward() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut checked = 0;
    let mut found = vec![];
    for file in rust_files(&source) {
        let layer = file.parent().unwrap().strip_prefix(&source).unwrap().to_str().unwrap().replace('\\', "/");
        let code = std::fs::read_to_string(&file).unwrap();
        found.extend(violations(&layer, &code).iter().map(|problem| format!("{}: {problem}", file.display())));
        checked += usize::from(!layer.is_empty());
    }
    assert!(checked > 20, "only {checked} files were found");
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_wrong_dependency_would_be_noticed() {
    assert_eq!(violations("domain", "use crate::application::ports;"), ["domain uses crate::application"]);
    assert_eq!(
        violations("adapters/inbound/http", "use crate::adapters::outbound::x;"),
        ["adapters/inbound/http uses outbound"]
    );
    assert!(violations("adapters/inbound/http", "use crate::application::ports;").is_empty());
}
