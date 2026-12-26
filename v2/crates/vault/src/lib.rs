//! In-memory scoped secret vault implementing [`contracts::data::ScopedSecretVault`].

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use contracts::data::{DataError, ScopedSecretVault, SecretValue};

#[derive(Default)]
struct VaultInner {
    locked: bool,
    secrets: HashMap<(String, String), SecretValue>,
}

/// Thread-safe in-memory [`ScopedSecretVault`] with lock/unlock gating.
#[derive(Default)]
pub struct MemVault {
    inner: Mutex<VaultInner>,
}

impl MemVault {
    /// Creates a new unlocked in-memory secret vault.
    pub fn new() -> Self {
        Self::default()
    }

    /// Locks the vault so subsequent reads, writes, and deletes fail with [`DataError::VaultLocked`].
    pub fn lock(&mut self) {
        self.inner.get_mut().unwrap_or_else(|e| e.into_inner()).locked = true;
    }

    /// Unlocks the vault while preserving secrets stored before locking.
    pub fn unlock(&mut self) {
        self.inner.get_mut().unwrap_or_else(|e| e.into_inner()).locked = false;
    }

    /// Returns `true` if the vault is currently locked.
    pub fn is_locked(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .locked
    }

    fn lock_inner(&self) -> Result<MutexGuard<'_, VaultInner>, DataError> {
        self.inner.lock().map_err(|_| DataError::Storage {
            message: "vault state lock poisoned".to_owned(),
        })
    }
}

impl fmt::Debug for MemVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("MemVault")
            .field("locked", &inner.locked)
            .field("entry_count", &inner.secrets.len())
            .finish()
    }
}

impl ScopedSecretVault for MemVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        let inner = self.lock_inner()?;
        if inner.locked {
            return Err(DataError::VaultLocked);
        }
        Ok(inner
            .secrets
            .get(&(scope.to_owned(), key.to_owned()))
            .cloned())
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        let mut inner = self.lock_inner()?;
        if inner.locked {
            return Err(DataError::VaultLocked);
        }
        inner
            .secrets
            .insert((scope.to_owned(), key.to_owned()), value);
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        let mut inner = self.lock_inner()?;
        if inner.locked {
            return Err(DataError::VaultLocked);
        }
        inner.secrets.remove(&(scope.to_owned(), key.to_owned()));
        Ok(())
    }
}
