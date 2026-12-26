//! Acceptance tests for `contracts::provider`, `contracts::data`, and `contracts::kernel`.
//!
//! # Expected Module & Type Contract
//!
//! ## `contracts::provider`
//! - `pub struct ProviderId(pub String)` (`Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//! - `pub enum MediaKind { LiveChannel, Movie, Series, Episode }`
//!   (`Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//! - `pub enum DrmScheme { None, Widevine, PlayReady, FairPlay }`
//!   (`Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//! - `pub struct ProviderCapabilities { pub supports_live: bool, pub supports_vod: bool,
//!     pub supports_epg: bool, pub allowed_asset_hosts: Vec<String>,
//!     pub supported_drm: Vec<DrmScheme> }`
//! - `pub struct MediaItem { pub id: String, pub provider: ProviderId, pub kind: MediaKind,
//!     pub title: String, pub category: Option<String>, pub poster_asset: Option<AssetId>,
//!     pub duration_sec: Option<u64>, pub drm_scheme: DrmScheme }`
//! - `pub struct ResolvedStream { pub media_id: String, pub uri: String,
//!     pub drm_scheme: DrmScheme, pub expires_at_epoch_sec: Option<u64>, pub is_live: bool }`
//! - `pub struct EpgEntry { pub channel_id: String, pub title: String,
//!     pub start_epoch_sec: u64, pub end_epoch_sec: u64, pub description: Option<String> }`
//! - `pub enum ProviderError { DrmUnsupported { scheme: DrmScheme },
//!     AuthRequired { provider: ProviderId }, VaultLocked { provider: ProviderId },
//!     RateLimited { retry_after_sec: Option<u64> }, Network { message: String },
//!     NotFound { resource: String } }`
//! - `pub trait MediaProvider: Send + Sync`:
//!   - `fn provider_id(&self) -> &ProviderId;`
//!   - `fn capabilities(&self) -> ProviderCapabilities;`
//!   - `fn fetch_catalog(&self, scope: &str) -> Result<Vec<MediaItem>, ProviderError>;`
//!   - `fn fetch_epg(&self, channel_id: &str, day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError>;`
//!   - `fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError>;`
//!
//! ## `contracts::data`
//! - `pub enum DataError { VaultLocked, Storage { message: String }, NotFound { resource: String },
//!     BatchRejected { reason: String }, AllowlistBlocked { host: String } }`
//! - `pub struct FreshnessMeta { pub fetched_at_epoch_sec: u64, pub ttl_sec: u64,
//!     pub etag: Option<String> }`
//! - `pub struct BatchCommitReceipt { pub applied_count: usize, pub tombstoned_count: usize,
//!     pub revision: u64 }`
//! - `pub struct WatchProgress { pub media_id: String, pub position_sec: u64,
//!     pub duration_sec: Option<u64>, pub updated_at_epoch_sec: u64 }`
//! - `pub struct SecretValue` (`Clone, PartialEq, Eq`, redacting `Debug` & `Serialize` impls):
//!   - `pub fn new(raw: impl Into<String>) -> Self`
//!   - `pub fn expose(&self) -> &str`
//! - `pub trait CatalogIngestPort: Send + Sync`:
//!   - `fn commit_catalog_batch(&self, provider: &ProviderId, scope: &str,
//!       batch: Vec<MediaItem>, freshness: FreshnessMeta) -> Result<BatchCommitReceipt, DataError>;`
//!   - `fn commit_epg_batch(&self, provider: &ProviderId, day_utc: &str,
//!       batch: Vec<EpgEntry>, freshness: FreshnessMeta) -> Result<BatchCommitReceipt, DataError>;`
//! - `pub trait UserStatePort: Send + Sync`:
//!   - `fn upsert_watch_progress(&self, progress: WatchProgress, flush: bool) -> Result<(), DataError>;`
//!   - `fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError>;`
//!   - `fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError>;`
//!   - `fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError>;`
//! - `pub trait ScopedSecretVault: Send + Sync`:
//!   - `fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError>;`
//!   - `fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError>;`
//!   - `fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError>;`
//! - `pub trait AssetLookupPort: Send + Sync`:
//!   - `fn lookup_asset(&self, id: &AssetId, variant: AssetVariant) -> Result<Option<Bytes>, DataError>;`
//! - `pub trait AssetWritePort: Send + Sync`:
//!   - `fn store_asset(&self, id: &AssetId, variant: AssetVariant, bytes: Bytes) -> Result<(), DataError>;`
//!
//! ## `contracts::kernel`
//! - `pub const KERNEL_PROTOCOL_VERSION: u32 = 1;`
//! - `pub struct KernelProtocol { pub version: u32 }` with `pub fn v1() -> Self`
//! - `pub enum AudioControlCmd { SetVolume { level_pct: u8 }, SetMute { muted: bool },
//!     SelectDevice { device_id: DeviceId } }` (exempt from `PlaybackGen` gating)
//! - `pub enum ClientCommand { Play { media_id: String, gen: PlaybackGen },
//!     Stop { expected_gen: PlaybackGen }, Pause { expected_gen: PlaybackGen },
//!     Resume { expected_gen: PlaybackGen },
//!     Seek { expected_gen: PlaybackGen, position_sec: u64 },
//!     AudioControl(AudioControlCmd), Resync { since_rev: u64 }, HardwareKey(KeyCode) }`
//! - `pub enum ToastKind { Info, Warning, Error, AudioFallback }`
//! - `pub enum PlaybackPhase { Idle, Resolving, Playing, Paused, Error }`
//! - `pub struct PlaybackSnapshot { pub phase: PlaybackPhase, pub gen: PlaybackGen,
//!     pub media_id: Option<String>, pub position_sec: u64 }`
//! - `pub struct AudioSnapshot { pub volume_pct: u8, pub muted: bool,
//!     pub active_route: AudioRoute, pub is_fallback: bool }`
//! - `pub enum CoreEvent { Toast { kind: ToastKind, message: String },
//!     PlaybackState { state_rev: u64, snapshot: PlaybackSnapshot },
//!     AudioState { state_rev: u64, snapshot: AudioSnapshot }, HardwareKey(KeyCode) }`

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant, DeviceId, KeyCode, PlaybackGen};
use contracts::data::{
    AssetLookupPort, AssetWritePort, BatchCommitReceipt, CatalogIngestPort, DataError,
    FreshnessMeta, ScopedSecretVault, SecretValue, UserStatePort, WatchProgress,
};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, KernelProtocol, PlaybackPhase,
    PlaybackSnapshot, ToastKind, KERNEL_PROTOCOL_VERSION,
};
use contracts::os::{AudioOutputKind, AudioRoute};
use contracts::provider::{
    DrmScheme, EpgEntry, MediaItem, MediaKind, MediaProvider, ProviderCapabilities, ProviderError,
    ProviderId, ResolvedStream,
};

fn sample_provider_id() -> ProviderId {
    ProviderId("sweettv".to_string())
}

fn sample_media_item(id: &str, drm_scheme: DrmScheme) -> MediaItem {
    MediaItem {
        id: id.to_string(),
        provider: sample_provider_id(),
        kind: MediaKind::LiveChannel,
        title: "Channel One".to_string(),
        category: Some("News".to_string()),
        poster_asset: Some(AssetId(format!("poster-{id}"))),
        duration_sec: None,
        drm_scheme,
    }
}

fn sample_epg_entry(channel_id: &str, start: u64, end: u64) -> EpgEntry {
    EpgEntry {
        channel_id: channel_id.to_string(),
        title: "Evening Broadcast".to_string(),
        start_epoch_sec: start,
        end_epoch_sec: end,
        description: Some("Live coverage".to_string()),
    }
}

struct FakeProvider {
    id: ProviderId,
}

impl MediaProvider for FakeProvider {
    fn provider_id(&self) -> &ProviderId {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_live: true,
            supports_vod: true,
            supports_epg: true,
            allowed_asset_hosts: vec!["cdn.example.test".to_string()],
            supported_drm: vec![DrmScheme::None],
        }
    }

    fn fetch_catalog(&self, scope: &str) -> Result<Vec<MediaItem>, ProviderError> {
        match scope {
            "live" => Ok(vec![sample_media_item("ch-1", DrmScheme::None)]),
            "auth" => Err(ProviderError::AuthRequired {
                provider: self.id.clone(),
            }),
            "rate" => Err(ProviderError::RateLimited {
                retry_after_sec: Some(15),
            }),
            "net" => Err(ProviderError::Network {
                message: "timeout".to_string(),
            }),
            other => Err(ProviderError::NotFound {
                resource: other.to_string(),
            }),
        }
    }

    fn fetch_epg(&self, channel_id: &str, day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError> {
        if day_utc == "2026-12-26" {
            Ok(vec![sample_epg_entry(channel_id, 1_766_700_000, 1_766_703_600)])
        } else {
            Err(ProviderError::NotFound {
                resource: format!("{channel_id}:{day_utc}"),
            })
        }
    }

    fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError> {
        match media_id {
            "ch-1" => Ok(ResolvedStream {
                media_id: media_id.to_string(),
                uri: "https://cdn.example.test/live/ch-1.m3u8".to_string(),
                drm_scheme: DrmScheme::None,
                expires_at_epoch_sec: Some(1_766_707_200),
                is_live: true,
            }),
            "drm-1" => Err(ProviderError::DrmUnsupported {
                scheme: DrmScheme::Widevine,
            }),
            other => Err(ProviderError::NotFound {
                resource: other.to_string(),
            }),
        }
    }
}

#[derive(Default)]
struct FakeCatalogStore {
    catalog: Mutex<Vec<MediaItem>>,
    epg: Mutex<Vec<EpgEntry>>,
    revision: Mutex<u64>,
}

impl CatalogIngestPort for FakeCatalogStore {
    fn commit_catalog_batch(
        &self,
        _provider: &ProviderId,
        scope: &str,
        batch: Vec<MediaItem>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        if scope.is_empty() || batch.iter().any(|item| item.title.is_empty()) {
            return Err(DataError::BatchRejected {
                reason: "empty scope or item title".to_string(),
            });
        }
        let mut catalog = self.catalog.lock().expect("lock catalog");
        let tombstoned_count = catalog.len();
        let applied_count = batch.len();
        *catalog = batch;
        let mut rev = self.revision.lock().expect("lock rev");
        *rev += 1;
        Ok(BatchCommitReceipt {
            applied_count,
            tombstoned_count,
            revision: *rev,
        })
    }

    fn commit_epg_batch(
        &self,
        _provider: &ProviderId,
        day_utc: &str,
        batch: Vec<EpgEntry>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        if batch.iter().any(|e| e.end_epoch_sec <= e.start_epoch_sec) || day_utc.is_empty() {
            return Err(DataError::BatchRejected {
                reason: "invalid epg interval".to_string(),
            });
        }
        let mut epg = self.epg.lock().expect("lock epg");
        let tombstoned_count = epg.len();
        let applied_count = batch.len();
        *epg = batch;
        let mut rev = self.revision.lock().expect("lock rev");
        *rev += 1;
        Ok(BatchCommitReceipt {
            applied_count,
            tombstoned_count,
            revision: *rev,
        })
    }
}

#[derive(Default)]
struct FakeUserState {
    progress: Mutex<HashMap<String, (WatchProgress, bool)>>,
    preferred_audio: Mutex<Option<DeviceId>>,
}

impl UserStatePort for FakeUserState {
    fn upsert_watch_progress(&self, progress: WatchProgress, flush: bool) -> Result<(), DataError> {
        self.progress
            .lock()
            .expect("lock progress")
            .insert(progress.media_id.clone(), (progress, flush));
        Ok(())
    }

    fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        Ok(self
            .progress
            .lock()
            .expect("lock progress")
            .get(media_id)
            .map(|(p, _)| p.clone()))
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        Ok(self.preferred_audio.lock().expect("lock audio").clone())
    }

    fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError> {
        *self.preferred_audio.lock().expect("lock audio") = device_id;
        Ok(())
    }
}

#[derive(Default)]
struct FakeScopedVault {
    locked: Mutex<bool>,
    entries: Mutex<HashMap<(String, String), SecretValue>>,
}

impl ScopedSecretVault for FakeScopedVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        if *self.locked.lock().expect("lock vault flag") {
            return Err(DataError::VaultLocked);
        }
        Ok(self
            .entries
            .lock()
            .expect("lock vault entries")
            .get(&(scope.to_string(), key.to_string()))
            .cloned())
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        if *self.locked.lock().expect("lock vault flag") {
            return Err(DataError::VaultLocked);
        }
        self.entries
            .lock()
            .expect("lock vault entries")
            .insert((scope.to_string(), key.to_string()), value);
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        if *self.locked.lock().expect("lock vault flag") {
            return Err(DataError::VaultLocked);
        }
        self.entries
            .lock()
            .expect("lock vault entries")
            .remove(&(scope.to_string(), key.to_string()));
        Ok(())
    }
}

#[derive(Default)]
struct FakeAssetStore {
    blobs: Mutex<HashMap<(AssetId, AssetVariant), Bytes>>,
}

impl AssetLookupPort for FakeAssetStore {
    fn lookup_asset(&self, id: &AssetId, variant: AssetVariant) -> Result<Option<Bytes>, DataError> {
        Ok(self
            .blobs
            .lock()
            .expect("lock blobs")
            .get(&(id.clone(), variant))
            .cloned())
    }
}

impl AssetWritePort for FakeAssetStore {
    fn store_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
        bytes: Bytes,
    ) -> Result<(), DataError> {
        self.blobs
            .lock()
            .expect("lock blobs")
            .insert((id.clone(), variant), bytes);
        Ok(())
    }
}

#[test]
fn provider_trait_and_error_matrix_work() {
    let provider: &dyn MediaProvider = &FakeProvider {
        id: sample_provider_id(),
    };

    assert_eq!(provider.provider_id(), &sample_provider_id());
    assert!(provider.capabilities().supports_live);
    assert_eq!(provider.capabilities().supported_drm, vec![DrmScheme::None]);

    let items = provider.fetch_catalog("live").expect("live catalog");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "ch-1");

    let epg = provider.fetch_epg("ch-1", "2026-12-26").expect("epg");
    assert_eq!(epg.len(), 1);
    assert!(epg[0].end_epoch_sec > epg[0].start_epoch_sec);

    let stream = provider.resolve_stream("ch-1").expect("resolved stream");
    assert!(stream.is_live);
    assert_eq!(stream.drm_scheme, DrmScheme::None);

    assert_eq!(
        provider.resolve_stream("drm-1"),
        Err(ProviderError::DrmUnsupported {
            scheme: DrmScheme::Widevine
        })
    );
    assert_eq!(
        provider.fetch_catalog("auth"),
        Err(ProviderError::AuthRequired {
            provider: sample_provider_id()
        })
    );
    assert_eq!(
        provider.fetch_catalog("rate"),
        Err(ProviderError::RateLimited {
            retry_after_sec: Some(15)
        })
    );
    assert_eq!(
        provider.fetch_catalog("net"),
        Err(ProviderError::Network {
            message: "timeout".to_string()
        })
    );
    assert_eq!(
        provider.fetch_catalog("missing"),
        Err(ProviderError::NotFound {
            resource: "missing".to_string()
        })
    );
}

#[test]
fn catalog_ingest_batches_are_atomic() {
    let store = FakeCatalogStore::default();
    let port: &dyn CatalogIngestPort = &store;
    let freshness = FreshnessMeta {
        fetched_at_epoch_sec: 1_766_700_000,
        ttl_sec: 300,
        etag: Some("\"v1\"".to_string()),
    };

    let receipt = port
        .commit_catalog_batch(
            &sample_provider_id(),
            "live",
            vec![sample_media_item("ch-1", DrmScheme::None)],
            freshness.clone(),
        )
        .expect("initial catalog commit");
    assert_eq!(receipt.applied_count, 1);
    assert_eq!(receipt.tombstoned_count, 0);
    assert_eq!(receipt.revision, 1);

    // Invalid batch must fail without overwriting committed data.
    let mut bad = sample_media_item("ch-bad", DrmScheme::None);
    bad.title.clear();
    let err = port.commit_catalog_batch(&sample_provider_id(), "live", vec![bad], freshness.clone());
    assert!(matches!(err, Err(DataError::BatchRejected { .. })));
    assert_eq!(store.catalog.lock().expect("lock catalog").len(), 1);
    assert_eq!(store.catalog.lock().expect("lock catalog")[0].id, "ch-1");

    let epg_receipt = port
        .commit_epg_batch(
            &sample_provider_id(),
            "2026-12-26",
            vec![sample_epg_entry("ch-1", 100, 200)],
            freshness.clone(),
        )
        .expect("epg commit");
    assert_eq!(epg_receipt.applied_count, 1);
    assert_eq!(epg_receipt.revision, 2);

    let bad_epg = port.commit_epg_batch(
        &sample_provider_id(),
        "2026-12-26",
        vec![sample_epg_entry("ch-1", 200, 100)],
        freshness,
    );
    assert!(matches!(bad_epg, Err(DataError::BatchRejected { .. })));
    assert_eq!(store.epg.lock().expect("lock epg").len(), 1);
}

#[test]
fn user_state_port_tracks_progress_and_audio_preference() {
    let user_state = FakeUserState::default();
    let port: &dyn UserStatePort = &user_state;

    let progress = WatchProgress {
        media_id: "movie-42".to_string(),
        position_sec: 120,
        duration_sec: Some(5400),
        updated_at_epoch_sec: 1_766_700_120,
    };
    port.upsert_watch_progress(progress.clone(), false)
        .expect("debounced upsert");
    assert_eq!(
        port.get_watch_progress("movie-42").expect("read progress"),
        Some(progress.clone())
    );
    assert!(
        !user_state.progress.lock().expect("lock progress")["movie-42"].1,
        "periodic tick must pass flush=false"
    );

    port.upsert_watch_progress(progress, true)
        .expect("flushed upsert");
    assert!(user_state.progress.lock().expect("lock progress")["movie-42"].1);

    let bt = DeviceId("bt-speaker-1".to_string());
    assert_eq!(port.preferred_audio_device().expect("initial pref"), None);
    port.set_preferred_audio_device(Some(bt.clone()))
        .expect("set pref");
    assert_eq!(port.preferred_audio_device().expect("saved pref"), Some(bt));
}

#[test]
fn secret_vault_redacts_debug_and_serde_and_preserves_tokens_when_locked() {
    let canary = "CANARY_RAW_SECRET_9f8e7d6c";
    let secret = SecretValue::new(canary);

    let debug_text = format!("{secret:?}");
    assert!(
        !debug_text.contains(canary),
        "SecretValue Debug leaked raw secret: {debug_text}"
    );
    let json_text = serde_json::to_string(&secret).expect("serialize secret");
    assert!(
        !json_text.contains(canary),
        "SecretValue serde leaked raw secret: {json_text}"
    );
    assert_eq!(secret.expose(), canary);

    let vault = FakeScopedVault::default();
    let port: &dyn ScopedSecretVault = &vault;
    port.put_secret("sweettv", "refresh_token", secret)
        .expect("store secret");

    *vault.locked.lock().expect("lock flag") = true;
    assert_eq!(
        port.get_secret("sweettv", "refresh_token"),
        Err(DataError::VaultLocked)
    );
    assert_eq!(
        port.delete_secret("sweettv", "refresh_token"),
        Err(DataError::VaultLocked)
    );

    *vault.locked.lock().expect("lock flag") = false;
    let recovered = port
        .get_secret("sweettv", "refresh_token")
        .expect("get after unlock")
        .expect("secret preserved across lock");
    assert_eq!(recovered.expose(), canary);

    port.delete_secret("sweettv", "refresh_token")
        .expect("delete secret");
    assert_eq!(
        port.get_secret("sweettv", "refresh_token")
            .expect("after delete"),
        None
    );
}

#[test]
fn asset_lookup_and_write_ports_use_zero_copy_bytes() {
    let store = FakeAssetStore::default();
    let writer: &dyn AssetWritePort = &store;
    let reader: &dyn AssetLookupPort = &store;

    let id = AssetId("ch-1-logo".to_string());
    let payload = Bytes::from_static(&[0xde, 0xad, 0xbe, 0xef]);

    assert_eq!(
        reader.lookup_asset(&id, AssetVariant::Logo).expect("miss"),
        None
    );
    writer
        .store_asset(&id, AssetVariant::Logo, payload.clone())
        .expect("write asset");
    let hit = reader
        .lookup_asset(&id, AssetVariant::Logo)
        .expect("hit")
        .expect("present");
    assert_eq!(hit, payload);
    assert_eq!(
        reader
            .lookup_asset(&id, AssetVariant::Poster)
            .expect("variant isolation"),
        None
    );
}

#[test]
fn kernel_protocol_v1_and_audio_control_exemption_invariants() {
    assert_eq!(KERNEL_PROTOCOL_VERSION, 1);
    assert_eq!(KernelProtocol::v1().version, 1);

    let stop = ClientCommand::Stop {
        expected_gen: PlaybackGen(7),
    };
    let stop_json = serde_json::to_string(&stop).expect("serialize stop");
    assert!(
        stop_json.contains("expected_gen"),
        "Stop must be fenced by expected_gen"
    );

    let audio_cmds = [
        ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct: 65 }),
        ClientCommand::AudioControl(AudioControlCmd::SetMute { muted: true }),
        ClientCommand::AudioControl(AudioControlCmd::SelectDevice {
            device_id: DeviceId("hdmi-0".to_string()),
        }),
    ];
    for cmd in audio_cmds {
        let json = serde_json::to_string(&cmd).expect("serialize audio cmd");
        assert!(
            !json.contains("expected_gen"),
            "AudioControl must be exempt from PlaybackGen gating: {json}"
        );
        let decoded: ClientCommand = serde_json::from_str(&json).expect("deserialize audio cmd");
        assert_eq!(decoded, cmd);
    }
}

#[test]
fn serde_json_round_trips_for_provider_and_kernel_types() {
    let errors = vec![
        ProviderError::DrmUnsupported {
            scheme: DrmScheme::Widevine,
        },
        ProviderError::AuthRequired {
            provider: sample_provider_id(),
        },
        ProviderError::VaultLocked {
            provider: sample_provider_id(),
        },
        ProviderError::RateLimited {
            retry_after_sec: Some(30),
        },
        ProviderError::Network {
            message: "connection reset".to_string(),
        },
        ProviderError::NotFound {
            resource: "ch-999".to_string(),
        },
    ];
    for err in errors {
        let json = serde_json::to_string(&err).expect("serialize ProviderError");
        let back: ProviderError = serde_json::from_str(&json).expect("deserialize ProviderError");
        assert_eq!(back, err);
    }

    let item = sample_media_item("ch-42", DrmScheme::None);
    let item_json = serde_json::to_string(&item).expect("serialize MediaItem");
    let item_back: MediaItem = serde_json::from_str(&item_json).expect("deserialize MediaItem");
    assert_eq!(item_back, item);

    let commands = vec![
        ClientCommand::Play {
            media_id: "ch-42".to_string(),
            gen: PlaybackGen(3),
        },
        ClientCommand::Stop {
            expected_gen: PlaybackGen(3),
        },
        ClientCommand::Pause {
            expected_gen: PlaybackGen(3),
        },
        ClientCommand::Resume {
            expected_gen: PlaybackGen(3),
        },
        ClientCommand::Seek {
            expected_gen: PlaybackGen(3),
            position_sec: 45,
        },
        ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct: 80 }),
        ClientCommand::Resync { since_rev: 12 },
        ClientCommand::HardwareKey(KeyCode::Back),
    ];
    for cmd in commands {
        let json = serde_json::to_string(&cmd).expect("serialize ClientCommand");
        let back: ClientCommand = serde_json::from_str(&json).expect("deserialize ClientCommand");
        assert_eq!(back, cmd);
    }

    let events = vec![
        CoreEvent::Toast {
            kind: ToastKind::AudioFallback,
            message: "Switched to HDMI audio".to_string(),
        },
        CoreEvent::PlaybackState {
            state_rev: 14,
            snapshot: PlaybackSnapshot {
                phase: PlaybackPhase::Playing,
                gen: PlaybackGen(3),
                media_id: Some("ch-42".to_string()),
                position_sec: 45,
            },
        },
        CoreEvent::AudioState {
            state_rev: 15,
            snapshot: AudioSnapshot {
                volume_pct: 80,
                muted: false,
                active_route: AudioRoute {
                    kind: AudioOutputKind::Hdmi,
                    device_id: DeviceId("hdmi-0".to_string()),
                    label: "HDMI Audio".to_string(),
                },
                is_fallback: true,
            },
        },
        CoreEvent::HardwareKey(KeyCode::Back),
    ];
    for event in events {
        let json = serde_json::to_string(&event).expect("serialize CoreEvent");
        let back: CoreEvent = serde_json::from_str(&json).expect("deserialize CoreEvent");
        assert_eq!(back, event);
    }
}
