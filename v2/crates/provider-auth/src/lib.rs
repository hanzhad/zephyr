//! Provider authentication session state over [`ScopedSecretVault`].

use std::fmt;

use contracts::data::{DataError, ScopedSecretVault, SecretValue};

/// Current lifecycle state of a provider authentication session.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AuthState {
    SignedOut,
    Active { expires_at_epoch_sec: u64 },
    Expired,
}

/// Manages a single provider token stored in a [`ScopedSecretVault`].
///
/// The raw secret is never retained in memory on `AuthSession`, so `Debug`
/// output only includes scope, key, and lifecycle state.
pub struct AuthSession {
    scope: String,
    key: String,
    state: AuthState,
}

impl AuthSession {
    /// Creates a new session starting in [`AuthState::SignedOut`].
    pub fn new(scope: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            scope: scope.into(),
            key: key.into(),
            state: AuthState::SignedOut,
        }
    }

    /// Returns the current authentication state.
    pub fn state(&self) -> AuthState {
        self.state
    }

    /// Persists a secret token with its expiry timestamp into `vault`.
    ///
    /// On vault error, the in-memory state is left unchanged.
    pub fn save_token(
        &mut self,
        vault: &dyn ScopedSecretVault,
        token: SecretValue,
        expires_at_epoch_sec: u64,
    ) -> Result<(), DataError> {
        let encoded = encode_record(expires_at_epoch_sec, token.expose());
        vault.put_secret(&self.scope, &self.key, encoded)?;
        self.state = AuthState::Active {
            expires_at_epoch_sec,
        };
        Ok(())
    }

    /// Loads the stored token from `vault` and updates session state.
    ///
    /// Returns `Ok(None)` if no token is stored (`SignedOut`) or if
    /// `now_epoch_sec >= expires_at_epoch_sec` (`Expired`). Vault errors are
    /// propagated without deleting stored entries or mutating state.
    pub fn load_token(
        &mut self,
        vault: &dyn ScopedSecretVault,
        now_epoch_sec: u64,
    ) -> Result<Option<SecretValue>, DataError> {
        let Some(stored) = vault.get_secret(&self.scope, &self.key)? else {
            self.state = AuthState::SignedOut;
            return Ok(None);
        };

        let (expires_at_epoch_sec, raw_token) = decode_record(stored.expose())?;
        if now_epoch_sec >= expires_at_epoch_sec {
            self.state = AuthState::Expired;
            return Ok(None);
        }

        self.state = AuthState::Active {
            expires_at_epoch_sec,
        };
        Ok(Some(SecretValue::new(raw_token)))
    }

    /// Deletes the stored token from `vault` and transitions to [`AuthState::SignedOut`].
    ///
    /// On vault error, the in-memory state is left unchanged.
    pub fn clear_token(&mut self, vault: &dyn ScopedSecretVault) -> Result<(), DataError> {
        vault.delete_secret(&self.scope, &self.key)?;
        self.state = AuthState::SignedOut;
        Ok(())
    }
}

impl fmt::Debug for AuthSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthSession")
            .field("scope", &self.scope)
            .field("key", &self.key)
            .field("state", &self.state)
            .finish()
    }
}

fn encode_record(expires_at_epoch_sec: u64, raw_token: &str) -> SecretValue {
    SecretValue::new(format!("{expires_at_epoch_sec}\n{raw_token}"))
}

fn decode_record(encoded: &str) -> Result<(u64, &str), DataError> {
    let (expires_str, raw_token) = encoded.split_once('\n').ok_or_else(|| DataError::Storage {
        message: "malformed auth token record: missing expiry separator".to_owned(),
    })?;
    let expires_at_epoch_sec = expires_str.parse::<u64>().map_err(|_| DataError::Storage {
        message: "malformed auth token record: invalid expiry timestamp".to_owned(),
    })?;
    Ok((expires_at_epoch_sec, raw_token))
}
