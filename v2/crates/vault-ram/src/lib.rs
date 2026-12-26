//! RAM-only scoped secret vault implementing [`contracts::data::ScopedSecretVault`].

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use contracts::data::{DataError, ScopedSecretVault, SecretValue};

/// Thread-safe, RAM-only [`ScopedSecretVault`] with zero disk I/O and redacted [`fmt::Debug`].
#[derive(Default)]
pub struct RamSecretVault {
    secrets: Mutex<HashMap<(String, String), SecretValue>>,
}

impl RamSecretVault {
    /// Creates a new empty RAM-only secret vault.
    pub fn new() -> Self {
        Self::default()
    }

    /// Removes all secrets across every scope from memory.
    pub fn clear(&self) {
        self.secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn lock_secrets(&self) -> Result<MutexGuard<'_, HashMap<(String, String), SecretValue>>, DataError> {
        self.secrets.lock().map_err(|_| DataError::Storage {
            message: "vault state lock poisoned".to_owned(),
        })
    }
}

impl fmt::Debug for RamSecretVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry_count = self
            .secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len();
        f.debug_struct("RamSecretVault")
            .field("entry_count", &entry_count)
            .finish()
    }
}

impl ScopedSecretVault for RamSecretVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        let secrets = self.lock_secrets()?;
        Ok(secrets.get(&(scope.to_owned(), key.to_owned())).cloned())
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        let mut secrets = self.lock_secrets()?;
        secrets.insert((scope.to_owned(), key.to_owned()), value);
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        let mut secrets = self.lock_secrets()?;
        secrets.remove(&(scope.to_owned(), key.to_owned()));
        Ok(())
    }
}
