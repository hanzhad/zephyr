//! Contract tests for `ct-kernel-data` (Kernel <-> Data layer test harness).
//!
//! # Expected Crate Configuration (`v2/crates/ct-kernel-data/Cargo.toml`)
//!
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//! serde_json.workspace = true
//! ```
//!
//! # Expected Public API (`v2/crates/ct-kernel-data/src/lib.rs`)
//!
//! ```rust
//! use contracts::data::{CatalogIngestPort, ScopedSecretVault, UserStatePort};
//!
//! /// Verifies atomic catalog and EPG batch commit invariants:
//! /// - `commit_catalog_batch` with a non-empty `Vec<MediaItem>` succeeds and returns
//! ///   `applied_count == batch.len()` and `revision >= 1`.
//! /// - `commit_epg_batch` with a non-empty `Vec<EpgEntry>` succeeds and returns
//! ///   `applied_count == batch.len()` and a strictly increasing `revision` relative
//! ///   to the prior catalog commit.
//! /// Panics on any contract violation.
//! pub fn verify_catalog_and_epg_batches<C: CatalogIngestPort>(catalog: &C);
//!
//! /// Verifies persisted watch progress and preferred audio device invariants:
//! /// - `upsert_watch_progress` with `flush = true` round-trips through `get_watch_progress`.
//! /// - Updating `WatchProgress` for the same `media_id` overwrites the stored entry.
//! /// - Querying a nonexistent `media_id` returns `Ok(None)`.
//! /// - `set_preferred_audio_device(Some(id))` round-trips through `preferred_audio_device()`.
//! /// - `set_preferred_audio_device(None)` clears the preference back to `Ok(None)`.
//! /// Panics on any contract violation.
//! pub fn verify_user_state_progress_and_audio_pref<U: UserStatePort>(user_state: &U);
//!
//! /// Verifies scoped secret vault isolation, deletion, and `SecretValue` redaction:
//! /// - `put_secret(scope_a, key, secret)` round-trips via `get_secret(scope_a, key)` with
//! ///   matching `.expose()` value.
//! /// - `get_secret(scope_b, key)` returns `Ok(None)` (no cross-scope leakage).
//! /// - `Debug` formatting and `serde_json::to_string` of `SecretValue` output `[REDACTED]`
//! ///   and do not leak the raw secret string.
//! /// - `delete_secret(scope_a, key)` removes the secret so subsequent `get_secret` is `Ok(None)`.
//! /// Panics on any contract violation.
//! pub fn verify_secret_vault_redaction<V: ScopedSecretVault>(vault: &V);
//! ```

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

use contracts::common::DeviceId;
use contracts::data::{
    BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta, ScopedSecretVault,
    SecretValue, UserStatePort, WatchProgress,
};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};

use ct_kernel_data::{
    verify_catalog_and_epg_batches, verify_secret_vault_redaction,
    verify_user_state_progress_and_audio_pref,
};

// ---------------------------------------------------------------------------
// CatalogIngestPort fakes
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FakeCatalogIngest {
    state: Mutex<FakeCatalogState>,
}

#[derive(Default)]
struct FakeCatalogState {
    revision: u64,
    catalog_batches: usize,
    epg_batches: usize,
}

impl CatalogIngestPort for FakeCatalogIngest {
    fn commit_catalog_batch(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        batch: Vec<MediaItem>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        let mut s = self.state.lock().expect("lock poisoned");
        s.revision += 1;
        s.catalog_batches += 1;
        Ok(BatchCommitReceipt {
            applied_count: batch.len(),
            tombstoned_count: 0,
            revision: s.revision,
        })
    }

    fn commit_epg_batch(
        &self,
        _provider: &ProviderId,
        _day_utc: &str,
        batch: Vec<EpgEntry>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        let mut s = self.state.lock().expect("lock poisoned");
        s.revision += 1;
        s.epg_batches += 1;
        Ok(BatchCommitReceipt {
            applied_count: batch.len(),
            tombstoned_count: 0,
            revision: s.revision,
        })
    }
}

struct WrongCountCatalogIngest;

impl CatalogIngestPort for WrongCountCatalogIngest {
    fn commit_catalog_batch(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        _batch: Vec<MediaItem>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Ok(BatchCommitReceipt {
            applied_count: 0,
            tombstoned_count: 0,
            revision: 1,
        })
    }

    fn commit_epg_batch(
        &self,
        _provider: &ProviderId,
        _day_utc: &str,
        batch: Vec<EpgEntry>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Ok(BatchCommitReceipt {
            applied_count: batch.len(),
            tombstoned_count: 0,
            revision: 2,
        })
    }
}

struct StaleRevisionCatalogIngest;

impl CatalogIngestPort for StaleRevisionCatalogIngest {
    fn commit_catalog_batch(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        batch: Vec<MediaItem>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Ok(BatchCommitReceipt {
            applied_count: batch.len(),
            tombstoned_count: 0,
            revision: 1,
        })
    }

    fn commit_epg_batch(
        &self,
        _provider: &ProviderId,
        _day_utc: &str,
        batch: Vec<EpgEntry>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Ok(BatchCommitReceipt {
            applied_count: batch.len(),
            tombstoned_count: 0,
            revision: 1,
        })
    }
}

struct RejectingCatalogIngest;

impl CatalogIngestPort for RejectingCatalogIngest {
    fn commit_catalog_batch(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        _batch: Vec<MediaItem>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Err(DataError::BatchRejected {
            reason: "simulated rejection".to_owned(),
        })
    }

    fn commit_epg_batch(
        &self,
        _provider: &ProviderId,
        _day_utc: &str,
        _batch: Vec<EpgEntry>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Err(DataError::BatchRejected {
            reason: "simulated rejection".to_owned(),
        })
    }
}

// ---------------------------------------------------------------------------
// UserStatePort fakes
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FakeUserState {
    state: Mutex<FakeUserStateInner>,
}

#[derive(Default)]
struct FakeUserStateInner {
    progress: HashMap<String, WatchProgress>,
    audio_device: Option<DeviceId>,
}

impl UserStatePort for FakeUserState {
    fn upsert_watch_progress(&self, progress: WatchProgress, _flush: bool) -> Result<(), DataError> {
        let mut s = self.state.lock().expect("lock poisoned");
        s.progress.insert(progress.media_id.clone(), progress);
        Ok(())
    }

    fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        let s = self.state.lock().expect("lock poisoned");
        Ok(s.progress.get(media_id).cloned())
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        let s = self.state.lock().expect("lock poisoned");
        Ok(s.audio_device.clone())
    }

    fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError> {
        let mut s = self.state.lock().expect("lock poisoned");
        s.audio_device = device_id;
        Ok(())
    }
}

struct DroppingProgressUserState {
    audio: Mutex<Option<DeviceId>>,
}

impl DroppingProgressUserState {
    fn new() -> Self {
        Self {
            audio: Mutex::new(None),
        }
    }
}

impl UserStatePort for DroppingProgressUserState {
    fn upsert_watch_progress(
        &self,
        _progress: WatchProgress,
        _flush: bool,
    ) -> Result<(), DataError> {
        Ok(())
    }

    fn get_watch_progress(&self, _media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        Ok(None)
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        Ok(self.audio.lock().expect("lock poisoned").clone())
    }

    fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError> {
        *self.audio.lock().expect("lock poisoned") = device_id;
        Ok(())
    }
}

#[derive(Default)]
struct IgnoringAudioPrefUserState {
    progress: Mutex<HashMap<String, WatchProgress>>,
}

impl UserStatePort for IgnoringAudioPrefUserState {
    fn upsert_watch_progress(&self, progress: WatchProgress, _flush: bool) -> Result<(), DataError> {
        self.progress
            .lock()
            .expect("lock poisoned")
            .insert(progress.media_id.clone(), progress);
        Ok(())
    }

    fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        Ok(self
            .progress
            .lock()
            .expect("lock poisoned")
            .get(media_id)
            .cloned())
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        Ok(None)
    }

    fn set_preferred_audio_device(&self, _device_id: Option<DeviceId>) -> Result<(), DataError> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// ScopedSecretVault fakes
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FakeSecretVault {
    entries: Mutex<HashMap<(String, String), SecretValue>>,
}

impl ScopedSecretVault for FakeSecretVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        Ok(self
            .entries
            .lock()
            .expect("lock poisoned")
            .get(&(scope.to_owned(), key.to_owned()))
            .cloned())
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        self.entries
            .lock()
            .expect("lock poisoned")
            .insert((scope.to_owned(), key.to_owned()), value);
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        self.entries
            .lock()
            .expect("lock poisoned")
            .remove(&(scope.to_owned(), key.to_owned()));
        Ok(())
    }
}

#[derive(Default)]
struct UnscopedSecretVault {
    entries: Mutex<HashMap<String, SecretValue>>,
}

impl ScopedSecretVault for UnscopedSecretVault {
    fn get_secret(&self, _scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        Ok(self
            .entries
            .lock()
            .expect("lock poisoned")
            .get(key)
            .cloned())
    }

    fn put_secret(&self, _scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        self.entries
            .lock()
            .expect("lock poisoned")
            .insert(key.to_owned(), value);
        Ok(())
    }

    fn delete_secret(&self, _scope: &str, key: &str) -> Result<(), DataError> {
        self.entries.lock().expect("lock poisoned").remove(key);
        Ok(())
    }
}

#[derive(Default)]
struct NoDeleteSecretVault {
    entries: Mutex<HashMap<(String, String), SecretValue>>,
}

impl ScopedSecretVault for NoDeleteSecretVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        Ok(self
            .entries
            .lock()
            .expect("lock poisoned")
            .get(&(scope.to_owned(), key.to_owned()))
            .cloned())
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        self.entries
            .lock()
            .expect("lock poisoned")
            .insert((scope.to_owned(), key.to_owned()), value);
        Ok(())
    }

    fn delete_secret(&self, _scope: &str, _key: &str) -> Result<(), DataError> {
        Ok(())
    }
}

#[derive(Default)]
struct CorruptSecretVault {
    entries: Mutex<HashMap<(String, String), SecretValue>>,
}

impl ScopedSecretVault for CorruptSecretVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        Ok(self
            .entries
            .lock()
            .expect("lock poisoned")
            .get(&(scope.to_owned(), key.to_owned()))
            .map(|_| SecretValue::new("corrupted-value")))
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        self.entries
            .lock()
            .expect("lock poisoned")
            .insert((scope.to_owned(), key.to_owned()), value);
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        self.entries
            .lock()
            .expect("lock poisoned")
            .remove(&(scope.to_owned(), key.to_owned()));
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Acceptance Tests
// ---------------------------------------------------------------------------

#[test]
fn catalog_and_epg_batches_pass_for_compliant_impl() {
    let catalog = FakeCatalogIngest::default();
    verify_catalog_and_epg_batches(&catalog);

    let state = catalog.state.lock().expect("lock poisoned");
    assert!(
        state.catalog_batches >= 1,
        "expected at least one catalog batch commit"
    );
    assert!(
        state.epg_batches >= 1,
        "expected at least one EPG batch commit"
    );
    assert!(
        state.revision >= 2,
        "expected monotonic revision across catalog and EPG commits"
    );
}

#[test]
fn catalog_and_epg_batches_reject_wrong_applied_count() {
    let catalog = WrongCountCatalogIngest;
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_catalog_and_epg_batches(&catalog);
    }));
    assert!(
        res.is_err(),
        "expected verify_catalog_and_epg_batches to panic on mismatched applied_count"
    );
}

#[test]
fn catalog_and_epg_batches_reject_non_monotonic_revision() {
    let catalog = StaleRevisionCatalogIngest;
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_catalog_and_epg_batches(&catalog);
    }));
    assert!(
        res.is_err(),
        "expected verify_catalog_and_epg_batches to panic on non-monotonic revision"
    );
}

#[test]
fn catalog_and_epg_batches_reject_batch_error() {
    let catalog = RejectingCatalogIngest;
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_catalog_and_epg_batches(&catalog);
    }));
    assert!(
        res.is_err(),
        "expected verify_catalog_and_epg_batches to panic on BatchRejected error"
    );
}

#[test]
fn user_state_progress_and_audio_pref_pass_for_compliant_impl() {
    let user_state = FakeUserState::default();
    verify_user_state_progress_and_audio_pref(&user_state);
}

#[test]
fn user_state_rejects_dropped_watch_progress() {
    let user_state = DroppingProgressUserState::new();
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_user_state_progress_and_audio_pref(&user_state);
    }));
    assert!(
        res.is_err(),
        "expected verify_user_state_progress_and_audio_pref to panic when watch progress is dropped"
    );
}

#[test]
fn user_state_rejects_ignored_audio_device_pref() {
    let user_state = IgnoringAudioPrefUserState::default();
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_user_state_progress_and_audio_pref(&user_state);
    }));
    assert!(
        res.is_err(),
        "expected verify_user_state_progress_and_audio_pref to panic when audio preference is ignored"
    );
}

#[test]
fn secret_vault_redaction_passes_for_compliant_impl() {
    let vault = FakeSecretVault::default();
    verify_secret_vault_redaction(&vault);
}

#[test]
fn secret_vault_rejects_cross_scope_leak() {
    let vault = UnscopedSecretVault::default();
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_secret_vault_redaction(&vault);
    }));
    assert!(
        res.is_err(),
        "expected verify_secret_vault_redaction to panic on cross-scope secret leakage"
    );
}

#[test]
fn secret_vault_rejects_noop_delete() {
    let vault = NoDeleteSecretVault::default();
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_secret_vault_redaction(&vault);
    }));
    assert!(
        res.is_err(),
        "expected verify_secret_vault_redaction to panic when delete_secret is a no-op"
    );
}

#[test]
fn secret_vault_rejects_corrupted_value() {
    let vault = CorruptSecretVault::default();
    let res = catch_unwind(AssertUnwindSafe(|| {
        verify_secret_vault_redaction(&vault);
    }));
    assert!(
        res.is_err(),
        "expected verify_secret_vault_redaction to panic when retrieved secret does not match"
    );
}