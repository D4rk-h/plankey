//! Hand out keys to apps and take them back.

use std::sync::Arc;

use thiserror::Error;

use super::ports::{Clock, KeySecrets, KeyStore, StoreError};
use crate::domain::key::{AppKey, AppName, TokenCaps};

pub struct KeyService {
    keys: Arc<dyn KeyStore>,
    secrets: Arc<dyn KeySecrets>,
    clock: Arc<dyn Clock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum KeyError {
    #[error("\"{0}\" already has a key. Revoke it first, or pick another name")]
    NameTaken(AppName),
    #[error("there is no key for \"{0}\"")]
    NoSuchApp(AppName),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl KeyService {
    pub fn new(keys: Arc<dyn KeyStore>, secrets: Arc<dyn KeySecrets>, clock: Arc<dyn Clock>) -> Self {
        Self { keys, secrets, clock }
    }

    /// Returns the key itself. This is the only time it exists in readable form.
    pub fn create(&self, name: AppName, caps: TokenCaps) -> Result<String, KeyError> {
        let mut keys = self.keys.all()?;
        if keys.iter().any(|key| key.name == name) {
            return Err(KeyError::NameTaken(name));
        }
        let secret = self.secrets.generate();
        keys.push(AppKey { name, fingerprint: self.secrets.fingerprint(&secret), caps, created_at: self.clock.now() });
        self.keys.replace_all(&keys)?;
        Ok(secret)
    }

    pub fn list(&self) -> Result<Vec<AppKey>, KeyError> {
        Ok(self.keys.all()?)
    }

    pub fn revoke(&self, name: &AppName) -> Result<(), KeyError> {
        let before = self.keys.all()?;
        let left: Vec<AppKey> = before.iter().filter(|key| key.name != *name).cloned().collect();
        if left.len() == before.len() {
            return Err(KeyError::NoSuchApp(name.clone()));
        }
        Ok(self.keys.replace_all(&left)?)
    }
}

#[cfg(test)]
#[path = "key_service_tests.rs"]
mod tests;
