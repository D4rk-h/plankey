//! Small helpers for plankey's own files.

use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::Path;

use tempfile::NamedTempFile;

use crate::application::ports::StoreError;

/// Held while a server runs. Two servers would each count only their own usage.
pub struct ServerLock(#[expect(dead_code, reason = "closing the file releases the lock")] File);

impl ServerLock {
    pub fn take(home: &Path) -> Result<Self, StoreError> {
        let path = home.join("server.lock");
        std::fs::create_dir_all(home).map_err(|error| problem(home, error))?;
        let file = File::create(&path).map_err(|error| problem(&path, error))?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(StoreError("plankey is already running".into())),
            Err(TryLockError::Error(error)) => Err(problem(&path, error)),
        }
    }
}

/// Swaps the whole file at once, so a crash never leaves half a file.
/// Temporary files are created readable by their owner only, and stay that way.
pub(super) fn replace(path: &Path, content: &str) -> Result<(), StoreError> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let mut file = NamedTempFile::new_in(folder)?;
        file.write_all(content.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    write().map_err(|error| problem(path, error))
}

/// `None` if there is no such file yet.
pub(super) fn read(path: &Path) -> Result<Option<String>, StoreError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(problem(path, error)),
    }
}

pub(super) fn problem(path: &Path, reason: impl std::fmt::Display) -> StoreError {
    StoreError(format!("{}: {reason}", path.display()))
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
