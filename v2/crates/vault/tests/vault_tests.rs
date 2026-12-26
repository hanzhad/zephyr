//! Acceptance tests for `vault::MemVault` implementing `contracts::data::ScopedSecretVault`.

use contracts::data::{DataError, ScopedSecretVault, SecretValue};
use ct_kernel_data::verify_secret_vault_redaction;
use vault::MemVault;

fn assert_scoped_secret_vault<V: ScopedSecretVault>(_: &V) {}

#[test]
fn mem_vault_passes_contract_redaction_suite() {
    let vault = MemVault::new();
    assert_scoped_secret_vault(&vault);
    verify_secret_vault_redaction(&vault);
}

#[test]
fn mem_vault_starts_unlocked_and_toggles_lock_state() {
    #[allow(unused_mut)]
    let mut vault = MemVault::new();
    assert!(!vault.is_locked(), "MemVault::new() must start unlocked");

    vault.lock();
    assert!(vault.is_locked(), "is_locked() must return true after lock()");

    vault.unlock();
    assert!(
        !vault.is_locked(),
        "is_locked() must return false after unlock()"
    );
}

#[test]
fn mem_vault_rejects_operations_with_vault_locked() {
    #[allow(unused_mut)]
    let mut vault = MemVault::new();
    vault
        .put_secret("provider-a", "token", SecretValue::new("initial-secret"))
        .expect("put_secret must succeed while unlocked");

    vault.lock();
    assert!(vault.is_locked());

    assert_eq!(
        vault.get_secret("provider-a", "token"),
        Err(DataError::VaultLocked),
        "get_secret must return DataError::VaultLocked when locked"
    );
    assert_eq!(
        vault.put_secret("provider-a", "token", SecretValue::new("updated-secret")),
        Err(DataError::VaultLocked),
        "put_secret must return DataError::VaultLocked when locked"
    );
    assert_eq!(
        vault.delete_secret("provider-a", "token"),
        Err(DataError::VaultLocked),
        "delete_secret must return DataError::VaultLocked when locked"
    );

    vault.unlock();
    assert!(!vault.is_locked());

    let restored = vault
        .get_secret("provider-a", "token")
        .expect("get_secret must succeed after unlock")
        .expect("secret stored before lock must remain intact after unlock");
    assert_eq!(restored.expose(), "initial-secret");
}

#[test]
fn mem_vault_isolates_secrets_by_scope_and_key() {
    let vault = MemVault::new();

    assert_eq!(
        vault
            .get_secret("scope-alpha", "api-key")
            .expect("get_secret on empty vault must succeed"),
        None
    );

    vault
        .put_secret("scope-alpha", "api-key", SecretValue::new("alpha-key-1"))
        .expect("put_secret alpha/api-key must succeed");
    vault
        .put_secret("scope-alpha", "refresh", SecretValue::new("alpha-ref-1"))
        .expect("put_secret alpha/refresh must succeed");
    vault
        .put_secret("scope-beta", "api-key", SecretValue::new("beta-key-1"))
        .expect("put_secret beta/api-key must succeed");

    assert_eq!(
        vault
            .get_secret("scope-alpha", "api-key")
            .expect("read alpha/api-key")
            .expect("present")
            .expose(),
        "alpha-key-1"
    );
    assert_eq!(
        vault
            .get_secret("scope-alpha", "refresh")
            .expect("read alpha/refresh")
            .expect("present")
            .expose(),
        "alpha-ref-1"
    );
    assert_eq!(
        vault
            .get_secret("scope-beta", "api-key")
            .expect("read beta/api-key")
            .expect("present")
            .expose(),
        "beta-key-1"
    );
    assert_eq!(
        vault
            .get_secret("scope-beta", "refresh")
            .expect("read missing beta/refresh"),
        None
    );

    // Overwrite only affects the target (scope, key).
    vault
        .put_secret("scope-alpha", "api-key", SecretValue::new("alpha-key-2"))
        .expect("overwrite alpha/api-key must succeed");
    assert_eq!(
        vault
            .get_secret("scope-alpha", "api-key")
            .expect("read overwritten alpha/api-key")
            .expect("present")
            .expose(),
        "alpha-key-2"
    );
    assert_eq!(
        vault
            .get_secret("scope-beta", "api-key")
            .expect("read beta/api-key after alpha overwrite")
            .expect("present")
            .expose(),
        "beta-key-1"
    );

    // Delete only removes the target (scope, key).
    vault
        .delete_secret("scope-alpha", "api-key")
        .expect("delete alpha/api-key must succeed");
    assert_eq!(
        vault
            .get_secret("scope-alpha", "api-key")
            .expect("read deleted alpha/api-key"),
        None
    );
    assert_eq!(
        vault
            .get_secret("scope-alpha", "refresh")
            .expect("read unaffected alpha/refresh")
            .expect("present")
            .expose(),
        "alpha-ref-1"
    );
    assert_eq!(
        vault
            .get_secret("scope-beta", "api-key")
            .expect("read unaffected beta/api-key")
            .expect("present")
            .expose(),
        "beta-key-1"
    );

    // Deleting a nonexistent key is a no-op returning Ok(()).
    vault
        .delete_secret("scope-alpha", "does-not-exist")
        .expect("deleting a missing secret must succeed");
}

#[test]
fn mem_vault_redacts_secret_value_in_debug() {
    let vault = MemVault::new();
    let raw = "do-not-leak-in-debug-98765";

    vault
        .put_secret("provider-x", "session", SecretValue::new(raw))
        .expect("put_secret must succeed");

    let fetched = vault
        .get_secret("provider-x", "session")
        .expect("get_secret must succeed")
        .expect("stored secret must be present");

    let debug = format!("{fetched:?}");
    assert!(
        debug.contains("[REDACTED]") && !debug.contains(raw),
        "SecretValue Debug output must redact raw value, got: {debug}"
    );
}
