//! A pretend command-line tool for the tests in `tests/`.

use std::io::{BufRead, Read, Write};
use std::process::Command;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("report") => report(&args),
        Some("variables") => std::env::vars_os().for_each(|(name, _)| println!("{}", name.to_string_lossy())),
        Some("chat") => chat(),
        Some("fail") => {
            eprintln!("something broke");
            std::process::exit(3);
        }
        Some("noisy") => {
            eprintln!("{}", "x".repeat(1_000_000));
            println!("done");
        }
        Some("beat") => beat(&args[1]),
        Some("parent") => {
            let mut child = Command::new(std::env::current_exe().unwrap()).args(["beat", &args[1]]).spawn().unwrap();
            println!("started");
            child.wait().unwrap();
        }
        Some("-p") => claude_code(&args),
        other => panic!("unknown mode {other:?}"),
    }
}

fn report(args: &[String]) {
    let mut stdin = String::new();
    std::io::stdin().read_to_string(&mut stdin).unwrap();
    let folder = std::env::current_dir().unwrap();
    let note = std::fs::read_to_string("note.md").unwrap_or_default();
    println!("{}", serde_json::json!({"args": args, "folder": folder, "note": note, "stdin": stdin}));
}

fn chat() {
    for line in std::io::stdin().lock().lines() {
        println!("got {}", line.unwrap());
    }
    println!("goodbye");
}

/// Speaks just enough of Claude Code's language to answer plankey.
fn claude_code(args: &[String]) {
    if !args.iter().any(|arg| arg == "--input-format") {
        let mut stdin = String::new();
        std::io::stdin().read_to_string(&mut stdin).unwrap();
        let usage = serde_json::json!({"input_tokens": 10, "output_tokens": 20});
        println!(
            "{}",
            serde_json::json!({"type": "result", "is_error": false, "result": format!("You said: {stdin}"), "usage": usage})
        );
        return;
    }
    for line in std::io::stdin().lock().lines() {
        let request: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let answer = match request["request"]["subtype"].as_str() {
            Some("initialize") => serde_json::json!({"models": [{"value": "haiku"}]}),
            _ => serde_json::json!({"subscription_type": "pro", "rate_limits": {"seven_day": {"utilization": 72}}}),
        };
        let response =
            serde_json::json!({"subtype": "success", "request_id": request["request_id"], "response": answer});
        println!("{}", serde_json::json!({"type": "control_response", "response": response}));
    }
}

/// Writes to a file for as long as it lives, but never outlives a failed test by much.
fn beat(path: &str) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        std::fs::File::options().create(true).append(true).open(path).unwrap().write_all(b".").unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
}
