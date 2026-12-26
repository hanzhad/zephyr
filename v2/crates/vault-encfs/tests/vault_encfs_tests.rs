//! Acceptance tests for `vault_encfs::EncfsVault` implementing
//! `contracts::data::ScopedSecretVault`.
//!
//! Expected API contract for `vault-encfs`:
//! - `pub struct EncfsVault` implementing `contracts::data::ScopedSecretVault`.
//! - `EncfsVault::open(dir: impl AsRef<Path>, key: [u8; 32]) -> Result<Self, DataError>`
//!   creates the directory if missing and opens/initializes encrypted storage backed by `dir`.
//! - Secrets persisted to disk must be encrypted so plaintext secret bytes never appear on disk.
//! - Opening or decrypting with the wrong 32-byte key must fail closed with `Err(_)`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use contracts::data::{ScopedSecretVault, SecretValue};
use ct_kernel_data::verify_secret_vault_redaction;
use vault_encfs::EncfsVault;

const KEY_A: [u8; 32] = [0x42; 32];
const KEY_B: [u8; 32] = [0x99; 32];

fn assert_scoped_secret_vault<V: ScopedSecretVault>(_: &V) {}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "zephyr-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("failed to create temp directory for EncfsVault test");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read_dir must succeed on vault directory");
    for entry in entries {
        let entry = entry.expect("dir entry must be readable");
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

fn assert_no_plaintext_on_disk(dir: &Path, needle: &str) {
    let mut files = Vec::new();
    collect_files_recursive(dir, &mut files);
    assert!(
        !files.is_empty(),
        "EncfsVault must persist at least one file under {}",
        dir.display()
    );

    let needle_bytes = needle.as_bytes();
    for file in files {
        let contents = fs::read(&file).expect("persisted vault file must be readable");
        assert!(
            !contents
                .windows(needle_bytes.len())
                .any(|window| window == needle_bytes),
            "plaintext secret bytes leaked into vault file {}",
            file.display()
        );
    }
}

#[test]
fn encfs_vault_passes_contract_redaction_suite() {
    let dir = TempDir::new("encfs-contract");
    let vault = EncfsVault::open(dir.path(), KEY_A).expect("EncfsVault::open must succeed");
    assert_scoped_secret_vault(&vault);
    verify_secret_vault_redaction(&vault);
}

#[test]
fn encfs_vault_round_trips_and_persists_across_reopen() {
    let dir = TempDir::new("encfs-persist");
    let secret_a = "provider-alpha-bearer-token-9f8e7d6c5b4a";
    let secret_b = "provider-beta-refresh-token-1a2b3c4d5e6f";

    {
        let vault = EncfsVault::open(dir.path(), KEY_A).expect("EncfsVault::open must succeed");
        vault
            .put_secret("provider-a", "access", SecretValue::new(secret_a))
            .expect("put_secret provider-a/access must succeed");
        vault
            .put_secret("provider-b", "refresh", SecretValue::new(secret_b))
            .expect("put_secret provider-b/refresh must succeed");
    }

    let reopened =
        EncfsVault::open(dir.path(), KEY_A).expect("reopening EncfsVault with same key must succeed");
    assert_eq!(
        reopened
            .get_secret("provider-a", "access")
            .expect("get_secret provider-a/access must succeed")
            .expect("persisted secret provider-a/access must exist")
            .expose(),
        secret_a
    );
    assert_eq!(
        reopened
            .get_secret("provider-b", "refresh")
            .expect("get_secret provider-b/refresh must succeed")
            .expect("persisted secret provider-b/refresh must exist")
            .expose(),
        secret_b
    );
}

#[test]
fn encfs_vault_ciphertext_contains_no_plaintext_secret_bytes() {
    let dir = TempDir::new("encfs-ciphertext");
    let secrets = [
        ("sweettv", "oauth-token", "SUPER_SECRET_SWEETTV_TOKEN_7766554433"),
        ("youtube", "api-key", "ULTRA_PRIVATE_YOUTUBE_KEY_9988776655"),
    ];

    let vault = EncfsVault::open(dir.path(), KEY_A).expect("EncfsVault::open must succeed");
    for (scope, key, raw) in secrets {
        vault
            .put_secret(scope, key, SecretValue::new(raw))
            .expect("put_secret must succeed");
    }
    drop(vault);

    for (_, _, raw) in secrets {
        assert_no_plaintext_on_disk(dir.path(), raw);
    }
}

#[test]
fn encfs_vault_wrong_key_fails_to_decrypt() {
    let dir = TempDir::new("encfs-wrong-key");
    let raw = "top-secret-must-not-decrypt-with-wrong-key-123456";

    {
        let vault = EncfsVault::open(dir.path(), KEY_A).expect("EncfsVault::open must succeed");
        vault
            .put_secret("provider-a", "token", SecretValue::new(raw))
            .expect("put_secret must succeed");
    }

    match EncfsVault::open(dir.path(), KEY_B) {
        Err(_) => {
            // Eager key validation rejected the wrong key on open.
        }
        Ok(wrong_key_vault) => {
            let result = wrong_key_vault.get_secret("provider-a", "token");
            assert!(
                result.is_err(),
                "reading secret with wrong key must fail closed with Err(_), got: {result:?}"
            );
        }
    }
}

#[test]
fn encfs_vault_isolates_scopes_overwrites_and_deletes() {
    let dir = TempDir::new("encfs-scope-delete");
    let vault = EncfsVault::open(dir.path(), KEY_A).expect("EncfsVault::open must succeed");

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

    // Overwrite only affects target (scope, key).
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

    // Delete only removes target (scope, key).
    vault
        .delete_secret("scope-alpha", "api-key")
        .expect("delete alpha/api-key must succeed");
    drop(vault);

    let reopened =
        EncfsVault::open(dir.path(), KEY_A).expect("reopening EncfsVault after delete must succeed");
    assert_eq!(
        reopened
            .get_secret("scope-alpha", "api-key")
            .expect("read deleted alpha/api-key after reopen"),
        None
    );
    assert_eq!(
        reopened
            .get_secret("scope-alpha", "refresh")
            .expect("read unaffected alpha/refresh after reopen")
            .expect("present")
            .expose(),
        "alpha-ref-1"
    );
    assert_eq!(
        reopened
            .get_secret("scope-beta", "api-key")
            .expect("read unaffected beta/api-key after reopen")
            .expect("present")
            .expose(),
        "beta-key-1"
    );

    // Deleting a nonexistent key is a no-op returning Ok(()).
    reopened
        .delete_secret("scope-alpha", "does-not-exist")
        .expect("deleting a missing secret must succeed");
}

#[test]
fn encfs_vault_redacts_secret_value_in_debug() {
    let dir = TempDir::new("encfs-debug-redact");
    let vault = EncfsVault::open(dir.path(), KEY_A).expect("EncfsVault::open must succeed");
    let raw = "do-not-leak-in-debug-987654321";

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
