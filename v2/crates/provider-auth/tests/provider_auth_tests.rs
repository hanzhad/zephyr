use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use contracts::data::{DataError, ScopedSecretVault, SecretValue};
use provider_auth::{AuthSession, AuthState};

const TEST_RAW_TOKEN: &str = "tok_live_super_secret_value_987654";
const OTHER_RAW_TOKEN: &str = "tok_other_provider_secret_123456";

#[derive(Clone, Default)]
struct FakeVault {
    locked: Arc<Mutex<bool>>,
    entries: Arc<Mutex<HashMap<(String, String), SecretValue>>>,
    delete_calls: Arc<Mutex<usize>>,
}

impl FakeVault {
    fn set_locked(&self, locked: bool) {
        *self.locked.lock().expect("lock poisoned") = locked;
    }

    fn delete_calls(&self) -> usize {
        *self.delete_calls.lock().expect("lock poisoned")
    }

    fn entry_count(&self) -> usize {
        self.entries.lock().expect("lock poisoned").len()
    }
}

impl ScopedSecretVault for FakeVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        if *self.locked.lock().expect("lock poisoned") {
            return Err(DataError::VaultLocked);
        }
        let entries = self.entries.lock().expect("lock poisoned");
        Ok(entries.get(&(scope.to_owned(), key.to_owned())).cloned())
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        if *self.locked.lock().expect("lock poisoned") {
            return Err(DataError::VaultLocked);
        }
        let mut entries = self.entries.lock().expect("lock poisoned");
        entries.insert((scope.to_owned(), key.to_owned()), value);
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        if *self.locked.lock().expect("lock poisoned") {
            return Err(DataError::VaultLocked);
        }
        *self.delete_calls.lock().expect("lock poisoned") += 1;
        let mut entries = self.entries.lock().expect("lock poisoned");
        entries.remove(&(scope.to_owned(), key.to_owned()));
        Ok(())
    }
}

#[test]
fn new_session_starts_signed_out() {
    let vault = FakeVault::default();
    let mut session = AuthSession::new("sweettv", "access_token");

    assert_eq!(session.state(), AuthState::SignedOut);
    assert_eq!(session.load_token(&vault, 1_000), Ok(None));
    assert_eq!(session.state(), AuthState::SignedOut);
}

#[test]
fn save_and_load_active_token_round_trip() {
    let vault = FakeVault::default();
    let mut session = AuthSession::new("sweettv", "access_token");

    session
        .save_token(&vault, SecretValue::new(TEST_RAW_TOKEN), 2_000)
        .expect("save_token should succeed");
    assert_eq!(
        session.state(),
        AuthState::Active {
            expires_at_epoch_sec: 2_000,
        }
    );
    assert!(vault.entry_count() > 0);

    let mut reloaded = AuthSession::new("sweettv", "access_token");
    let loaded = reloaded
        .load_token(&vault, 1_500)
        .expect("load_token should succeed")
        .expect("saved active token should be returned");
    assert_eq!(loaded.expose(), TEST_RAW_TOKEN);
    assert_eq!(
        reloaded.state(),
        AuthState::Active {
            expires_at_epoch_sec: 2_000,
        }
    );
}

#[test]
fn load_token_transitions_to_expired_at_or_after_expiry() {
    let vault = FakeVault::default();
    let mut session = AuthSession::new("sweettv", "access_token");

    session
        .save_token(&vault, SecretValue::new(TEST_RAW_TOKEN), 2_000)
        .expect("save_token should succeed");

    let mut at_expiry = AuthSession::new("sweettv", "access_token");
    assert_eq!(at_expiry.load_token(&vault, 2_000), Ok(None));
    assert_eq!(at_expiry.state(), AuthState::Expired);

    assert_eq!(at_expiry.load_token(&vault, 2_500), Ok(None));
    assert_eq!(at_expiry.state(), AuthState::Expired);
}

#[test]
fn clear_token_removes_secret_and_signs_out() {
    let vault = FakeVault::default();
    let mut session = AuthSession::new("sweettv", "access_token");

    session
        .save_token(&vault, SecretValue::new(TEST_RAW_TOKEN), 2_000)
        .expect("save_token should succeed");
    session
        .clear_token(&vault)
        .expect("clear_token should succeed");

    assert_eq!(session.state(), AuthState::SignedOut);
    assert!(vault.delete_calls() > 0);

    let mut reloaded = AuthSession::new("sweettv", "access_token");
    assert_eq!(reloaded.load_token(&vault, 1_500), Ok(None));
    assert_eq!(reloaded.state(), AuthState::SignedOut);
}

#[test]
fn vault_locked_propagates_without_deleting_or_corrupting_state() {
    let vault = FakeVault::default();
    let mut session = AuthSession::new("sweettv", "access_token");
    let active = AuthState::Active {
        expires_at_epoch_sec: 2_000,
    };

    session
        .save_token(&vault, SecretValue::new(TEST_RAW_TOKEN), 2_000)
        .expect("save_token should succeed");
    vault.set_locked(true);

    assert_eq!(
        session.load_token(&vault, 1_500),
        Err(DataError::VaultLocked)
    );
    assert_eq!(session.state(), active);
    assert_eq!(vault.delete_calls(), 0);

    assert_eq!(
        session.save_token(&vault, SecretValue::new(OTHER_RAW_TOKEN), 3_000),
        Err(DataError::VaultLocked)
    );
    assert_eq!(session.state(), active);

    assert_eq!(session.clear_token(&vault), Err(DataError::VaultLocked));
    assert_eq!(session.state(), active);
    assert_eq!(vault.delete_calls(), 0);

    vault.set_locked(false);
    let loaded = session
        .load_token(&vault, 1_500)
        .expect("unlocked load should succeed")
        .expect("original token should still be intact");
    assert_eq!(loaded.expose(), TEST_RAW_TOKEN);
    assert_eq!(session.state(), active);
}

#[test]
fn debug_output_never_leaks_raw_token() {
    let vault = FakeVault::default();
    let mut session = AuthSession::new("sweettv", "access_token");

    session
        .save_token(&vault, SecretValue::new(TEST_RAW_TOKEN), 2_000)
        .expect("save_token should succeed");

    let session_debug = format!("{session:?}");
    let state_debug = format!("{:?}", session.state());
    assert!(!session_debug.contains(TEST_RAW_TOKEN));
    assert!(!state_debug.contains(TEST_RAW_TOKEN));

    let loaded = session
        .load_token(&vault, 1_500)
        .expect("load_token should succeed")
        .expect("token should be present");
    let secret_debug = format!("{loaded:?}");
    assert!(secret_debug.contains("[REDACTED]"));
    assert!(!secret_debug.contains(TEST_RAW_TOKEN));
    assert!(!format!("{session:?}").contains(TEST_RAW_TOKEN));
}

#[test]
fn sessions_are_isolated_by_scope() {
    let vault = FakeVault::default();
    let mut sweettv = AuthSession::new("sweettv", "access_token");
    let mut youtube = AuthSession::new("youtube", "access_token");

    sweettv
        .save_token(&vault, SecretValue::new(TEST_RAW_TOKEN), 2_000)
        .expect("sweettv save_token should succeed");
    youtube
        .save_token(&vault, SecretValue::new(OTHER_RAW_TOKEN), 3_000)
        .expect("youtube save_token should succeed");

    sweettv
        .clear_token(&vault)
        .expect("sweettv clear_token should succeed");

    assert_eq!(sweettv.load_token(&vault, 1_500), Ok(None));
    assert_eq!(sweettv.state(), AuthState::SignedOut);

    let yt_token = youtube
        .load_token(&vault, 1_500)
        .expect("youtube load_token should succeed")
        .expect("youtube token should remain intact");
    assert_eq!(yt_token.expose(), OTHER_RAW_TOKEN);
    assert_eq!(
        youtube.state(),
        AuthState::Active {
            expires_at_epoch_sec: 3_000,
        }
    );
}
