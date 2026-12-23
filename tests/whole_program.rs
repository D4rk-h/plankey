//! Runs the finished program the way a person and an app would, with a pretend Claude Code.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

fn fake_tool() -> PathBuf {
    let this_test = std::env::current_exe().unwrap();
    let example = format!("examples/fake_tool{}", std::env::consts::EXE_SUFFIX);
    let found = this_test.ancestors().map(|folder| folder.join(&example)).find(|path| path.is_file());
    found.expect("cargo builds examples before running tests")
}

fn plankey(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_plankey"));
    command.args(args).env("PLANKEY_HOME", home);
    command
}

fn output(home: &Path, args: &[&str]) -> String {
    let output = plankey(home, args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// Stops the server even if the test fails.
struct Server {
    process: Child,
    address: String,
}

impl Server {
    fn start(home: &Path) -> Self {
        let mut process = plankey(home, &["serve", "--port", "0"]).stdout(Stdio::piped()).spawn().unwrap();
        let lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let address = lines.map_while(Result::ok).find_map(|line| {
            let (_, rest) = line.split_once("http://")?;
            Some(rest.split('/').next()?.to_owned())
        });
        Self { process, address: address.expect("the server says where it is") }
    }

    fn send(&self, method: &str, path: &str, key: &str, body: &str) -> String {
        let mut connection = TcpStream::connect(&self.address).unwrap();
        let (address, length) = (&self.address, body.len());
        write!(
            connection,
            "{method} {path} HTTP/1.1\r\nhost: {address}\r\nauthorization: Bearer {key}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
        )
        .unwrap();
        let mut response = String::new();
        connection.read_to_string(&mut response).unwrap();
        response
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn from_creating_a_key_to_getting_an_answer() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let missing = "'/no/such/tool'";
    let config = format!(
        "[tools]\nclaude = '{}'\ncodex = {missing}\nopencode = {missing}\nkimi = {missing}\n",
        fake_tool().display()
    );
    std::fs::write(home.join("config.toml"), config).unwrap();

    let created = output(home, &["key", "create", "notes", "--cap-week", "1000"]);
    let key = created.split_whitespace().find(|word| word.starts_with("sk-local-")).unwrap();
    assert!(!std::fs::read_to_string(home.join("keys.json")).unwrap().contains(key), "the key was saved");

    let server = Server::start(home);
    let question = r#"{"model":"claude/sonnet","messages":[{"role":"user","content":"ping"}]}"#;
    let answer = server.send("POST", "/v1/chat/completions", key, question);
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains(r#""content":"You said: ping""#), "{answer}");
    assert!(answer.contains("x-plankey-warning: Claude Code: weekly limit 72% used"), "{answer}");

    assert!(server.send("GET", "/v1/models", key, "").contains(r#""id":"claude/haiku""#));
    assert!(server.send("GET", "/", "", "").contains("notes"));

    let status = output(home, &["status"]);
    assert!(status.contains("weekly limit 72% used"), "{status}");
    assert!(status.contains("30 tokens in the last 5 hours"), "{status}");

    let second = plankey(home, &["serve", "--port", "0"]).output().unwrap();
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));

    output(home, &["key", "revoke", "notes"]);
    let refused = server.send("POST", "/v1/chat/completions", key, question);
    assert!(refused.starts_with("HTTP/1.1 401"), "a revoked key must stop working at once: {refused}");
}
