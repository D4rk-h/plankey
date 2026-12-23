//! The clock and random keys.

use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::application::ports::{Clock, KeySecrets};
use crate::domain::key::Fingerprint;
use crate::domain::time::Timestamp;

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Timestamp::from_unix_seconds(since_1970.as_secs().try_into().unwrap_or(i64::MAX))
    }
}

pub struct RandomKeys;

impl KeySecrets for RandomKeys {
    fn generate(&self) -> String {
        let mut random = [0; 32];
        getrandom::fill(&mut random).expect("the operating system provides random numbers");
        format!("sk-local-{}", hex(&random))
    }

    /// A plain hash is enough here: a random 256-bit key cannot be guessed.
    fn fingerprint(&self, secret: &str) -> Fingerprint {
        Fingerprint::new(hex(&Sha256::digest(secret)))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;
