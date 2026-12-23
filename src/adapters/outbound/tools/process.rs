//! Starts the real programs.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use super::{Invocation, Lines, ToolRunner};
use crate::application::ports::ToolError;

const FOLDER_PREFIX: &str = "plankey-run-";
const LINES_IN_FLIGHT: usize = 64;
const LONGEST_COMPLAINT: usize = 600;
const DELETE_ATTEMPTS: u32 = 20;
const BETWEEN_DELETE_ATTEMPTS: Duration = Duration::from_millis(100);

/// The only variables a tool gets to see. API keys are left out on purpose: a tool
/// that finds one may use it, and bill for it, instead of using the plan.
const PASSED_ON: [&str; 37] = [
    // Finding programs, folders and logins.
    "PATH",
    "PATHEXT",
    "COMSPEC",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "HOME",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "TMPDIR",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "KIMI_CODE_HOME",
    // Reaching the internet from behind a proxy.
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "NODE_EXTRA_CA_CERTS",
    // Choosing not to be tracked.
    "DO_NOT_TRACK",
    "DISABLE_TELEMETRY",
    "KIMI_DISABLE_TELEMETRY",
];

pub struct ProcessRunner {
    /// Where to find a tool that is not on the PATH.
    paths: BTreeMap<String, PathBuf>,
    limit: Duration,
}

impl ProcessRunner {
    pub fn new(paths: BTreeMap<String, PathBuf>, limit: Duration) -> Self {
        Self { paths, limit }
    }

    fn locate(&self, program: &str) -> Result<PathBuf, ToolError> {
        match self.paths.get(program) {
            Some(path) if path.is_file() => Ok(path.clone()),
            Some(path) => Err(ToolError::NotInstalled(path.display().to_string())),
            None => which::which_global(program).map_err(|_| ToolError::NotInstalled(program.into())),
        }
    }
}

#[async_trait]
impl ToolRunner for ProcessRunner {
    fn require(&self, program: &str) -> Result<(), ToolError> {
        self.locate(program).map(drop)
    }

    async fn run(&self, invocation: Invocation) -> Result<Lines, ToolError> {
        let could_not_start = |error| ToolError::Failed(format!("could not start {}: {error}", invocation.program));
        let program = self.locate(invocation.program)?;
        let folder = private_folder(&invocation).map_err(could_not_start)?;
        let child = spawn(&program, &invocation, folder.path()).map_err(could_not_start)?;
        let (lines, reader) = mpsc::channel(LINES_IN_FLIGHT);
        tokio::spawn(supervise(child, folder, invocation, self.limit, lines));
        Ok(Box::pin(ReceiverStream::new(reader)))
    }
}

/// Deletes private folders that an interrupted plankey could not delete itself.
/// Give an age that no running tool can have reached.
pub fn delete_leftovers(temp: &Path, older_than: Duration) {
    let Ok(entries) = std::fs::read_dir(temp) else { return };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_str().is_some_and(|name| name.starts_with(FOLDER_PREFIX));
        let age = entry.metadata().and_then(|folder| folder.modified()).ok().and_then(|time| time.elapsed().ok());
        if ours && age.is_some_and(|age| age >= older_than) {
            // Best effort: whatever is still locked is tried again next time.
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn private_folder(invocation: &Invocation) -> std::io::Result<TempDir> {
    let folder = tempfile::Builder::new().prefix(FOLDER_PREFIX).tempdir()?;
    for (name, content) in &invocation.files {
        std::fs::write(folder.path().join(name), content)?;
    }
    Ok(folder)
}

fn spawn(program: &Path, invocation: &Invocation, folder: &Path) -> std::io::Result<Box<dyn ChildWrapper>> {
    let mut command = CommandWrap::with_new(program, |command| {
        command
            .args(&invocation.args)
            .current_dir(folder)
            .env_clear()
            .envs(std::env::vars_os().filter(|(name, _)| name.to_str().is_some_and(is_passed_on)))
            .envs(invocation.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    });
    command.wrap(KillOnDrop);
    // Tools start helpers of their own; these make sure stopping one stops them all.
    #[cfg(windows)]
    command.wrap(process_wrap::tokio::JobObject);
    #[cfg(unix)]
    command.wrap(process_wrap::tokio::ProcessGroup::leader());
    command.spawn()
}

fn is_passed_on(name: &str) -> bool {
    PASSED_ON.iter().any(|allowed| allowed.eq_ignore_ascii_case(name))
}

type LineSender = mpsc::Sender<Result<String, ToolError>>;

/// Owns the tool until it ends, takes too long, or nobody is reading any more.
async fn supervise(
    mut child: Box<dyn ChildWrapper>,
    folder: TempDir,
    invocation: Invocation,
    limit: Duration,
    lines: LineSender,
) {
    let result = tokio::select! {
        () = lines.closed() => Ok(()),
        result = tokio::time::timeout(limit, converse(&mut *child, &invocation, &lines)) => {
            result.unwrap_or(Err(ToolError::TimedOut(limit.as_secs())))
        }
    };
    stop(&mut *child, invocation.program).await;
    delete(folder).await;
    if let Err(error) = result {
        // Nobody may be left to tell, and that is fine.
        let _ = lines.send(Err(error)).await;
    }
}

/// Windows can keep a folder locked for a moment after the last program in it has ended.
async fn delete(folder: TempDir) {
    for _ in 0..DELETE_ATTEMPTS {
        if std::fs::remove_dir_all(folder.path()).is_ok() {
            return;
        }
        tokio::time::sleep(BETWEEN_DELETE_ATTEMPTS).await;
    }
    if let Err(error) = folder.close() {
        eprintln!("plankey: could not delete a temporary folder: {error}");
    }
}

async fn stop(child: &mut dyn ChildWrapper, program: &str) {
    // Fails if everything has already ended, which `wait` then confirms.
    let _ = child.start_kill();
    if let Err(error) = child.wait().await {
        eprintln!("plankey: could not confirm that {program} stopped: {error}");
    }
}

async fn converse(child: &mut dyn ChildWrapper, invocation: &Invocation, lines: &LineSender) -> Result<(), ToolError> {
    let input = child.stdin().take().expect("stdin is piped");
    let output = child.stdout().take().expect("stdout is piped");
    let errors = child.stderr().take().expect("stderr is piped");
    // All three at once: a tool blocks when any of its pipes is full.
    let (_input_kept_open, output, complaint) =
        tokio::join!(write_input(input, invocation), forward_lines(output, lines), last_words(errors));
    let failed = |reason: String| ToolError::Failed(format!("{} {reason}", invocation.program));
    output.map_err(|error| failed(format!("printed something unreadable: {error}")))?;

    // Only the tool itself, not helpers it may have left running.
    let status = child.inner_mut().wait().await.map_err(|error| failed(format!("was lost: {error}")))?;
    if status.success() {
        return Ok(());
    }
    Err(failed(format!("stopped with {status}: {}", complaint.trim())))
}

async fn write_input(mut input: ChildStdin, invocation: &Invocation) -> Option<ChildStdin> {
    // A tool may stop reading early; its output and exit code tell the real story.
    let _ = input.write_all(invocation.stdin.as_bytes()).await;
    let _ = input.flush().await;
    invocation.keep_stdin_open.then_some(input)
}

async fn forward_lines(output: impl AsyncRead + Unpin, lines: &LineSender) -> std::io::Result<()> {
    let mut output = BufReader::new(output).lines();
    while let Some(line) = output.next_line().await? {
        if lines.send(Ok(line)).await.is_err() {
            break;
        }
    }
    Ok(())
}

/// Reads all error output but keeps only the end, where the reason usually is.
async fn last_words(mut errors: impl AsyncRead + Unpin) -> String {
    let mut kept = VecDeque::new();
    let mut chunk = [0; 4096];
    while let Ok(count @ 1..) = errors.read(&mut chunk).await {
        kept.extend(&chunk[..count]);
        kept.drain(..kept.len().saturating_sub(LONGEST_COMPLAINT));
    }
    String::from_utf8_lossy(kept.make_contiguous()).into_owned()
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
