//! Acceptance tests for the RAM-only `RamSecretVault` secret store.

use contracts::data::{ScopedSecretVault, SecretValue};
use ct_kernel_data::verify_secret_vault_redaction;
use vault_ram::RamSecretVault;

#[test]
fn passes_contract_secret_vault_redaction_harness() {
    let vault = RamSecretVault::new();
    verify_secret_vault_redaction(&vault);
}

#[test]
fn round_trips_and_overwrites_secrets_per_scope() {
    let vault = RamSecretVault::new();

    assert_eq!(
        vault
            .get_secret("provider-a", "missing")
            .expect("get_secret for missing key must succeed"),
        None
    );

    vault
        .put_secret("provider-a", "api-key", SecretValue::new("first-secret"))
        .expect("initial put_secret must succeed");
    assert_eq!(
        vault
            .get_secret("provider-a", "api-key")
            .expect("get_secret after put must succeed")
            .expect("stored secret must exist")
            .expose(),
        "first-secret"
    );

    vault
        .put_secret("provider-a", "api-key", SecretValue::new("second-secret"))
        .expect("overwrite put_secret must succeed");
    assert_eq!(
        vault
            .get_secret("provider-a", "api-key")
            .expect("get_secret after overwrite must succeed")
            .expect("overwritten secret must exist")
            .expose(),
        "second-secret"
    );
}

#[test]
fn isolates_scopes_cleanly() {
    let vault = RamSecretVault::new();

    vault
        .put_secret("scope-alpha", "token", SecretValue::new("alpha-secret"))
        .expect("put_secret in scope-alpha must succeed");
    vault
        .put_secret("scope-beta", "token", SecretValue::new("beta-secret"))
        .expect("put_secret in scope-beta must succeed");

    assert_eq!(
        vault
            .get_secret("scope-alpha", "token")
            .expect("get_secret scope-alpha")
            .expect("alpha token exists")
            .expose(),
        "alpha-secret"
    );
    assert_eq!(
        vault
            .get_secret("scope-beta", "token")
            .expect("get_secret scope-beta")
            .expect("beta token exists")
            .expose(),
        "beta-secret"
    );
    assert_eq!(
        vault
            .get_secret("scope-gamma", "token")
            .expect("get_secret scope-gamma"),
        None
    );

    vault
        .delete_secret("scope-alpha", "token")
        .expect("delete_secret in scope-alpha must succeed");
    assert_eq!(
        vault
            .get_secret("scope-alpha", "token")
            .expect("get_secret scope-alpha after delete"),
        None
    );
    assert_eq!(
        vault
            .get_secret("scope-beta", "token")
            .expect("get_secret scope-beta after alpha delete")
            .expect("beta token must remain intact")
            .expose(),
        "beta-secret"
    );
}

#[test]
fn debug_output_never_leaks_plaintext_secrets_or_keys() {
    const RAW_SECRET: &str = "ultra-sensitive-ram-secret-987654";
    const SECRET_KEY: &str = "refresh-token-key";

    let vault = RamSecretVault::new();
    vault
        .put_secret("provider-x", SECRET_KEY, SecretValue::new(RAW_SECRET))
        .expect("put_secret must succeed");

    let dbg = format!("{vault:?}");
    assert!(
        !dbg.contains(RAW_SECRET),
        "RamSecretVault Debug output must never contain plaintext secret values"
    );
    assert!(
        !dbg.contains(SECRET_KEY),
        "RamSecretVault Debug output must never expose secret key names"
    );
    assert!(
        dbg.contains("RamSecretVault"),
        "RamSecretVault Debug output should identify the type"
    );
}

#[test]
fn delete_is_idempotent_and_clear_removes_all_scopes() {
    let vault = RamSecretVault::new();

    // Deleting a non-existent entry must succeed cleanly.
    vault
        .delete_secret("scope-a", "never-existed")
        .expect("idempotent delete on missing key must succeed");

    vault
        .put_secret("scope-a", "k1", SecretValue::new("v1"))
        .expect("put scope-a k1");
    vault
        .put_secret("scope-b", "k2", SecretValue::new("v2"))
        .expect("put scope-b k2");

    vault.clear();

    assert_eq!(
        vault.get_secret("scope-a", "k1").expect("get scope-a k1"),
        None,
        "clear() must remove entries from scope-a"
    );
    assert_eq!(
        vault.get_secret("scope-b", "k2").expect("get scope-b k2"),
        None,
        "clear() must remove entries from scope-b"
    );
}