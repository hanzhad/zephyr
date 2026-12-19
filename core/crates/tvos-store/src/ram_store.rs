use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use tvos_protocol::{
    ChannelSummary, EpgProgram, ImageProvider, QuickResumeCapsule, contains_secret_pattern,
    guard_no_secrets,
};

use crate::error::StoreError;
use crate::snapshot::{CatalogSnapshot, load_catalog_snapshot_file, save_catalog_snapshot_file};
use crate::webp::{decode_webp_to_rgba, encode_rgba_to_webp, normalize_to_webp};

pub const DEFAULT_TMPFS_DIR: &str = "/dev/shm/tvos-core";
pub const DEFAULT_RAM_BUDGET_BYTES: usize = 45 * 1024 * 1024;
pub const MIN_RAM_BUDGET_BYTES: usize = 40 * 1024 * 1024;
pub const MAX_RAM_BUDGET_BYTES: usize = 50 * 1024 * 1024;
pub const DEFAULT_IMAGE_CACHE_CAP_BYTES: usize = 25 * 1024 * 1024;
pub const DEFAULT_WEBP_QUALITY: f32 = 82.0;

/// Normalize an image URI and strip Cloudflare `/cdn-cgi/image/<params>/` resize prefixes.
pub fn normalize_image_uri(uri: &str) -> String {
    static CF_FULL_RE: OnceLock<Regex> = OnceLock::new();
    static CF_REL_RE: OnceLock<Regex> = OnceLock::new();

    let cf_full = CF_FULL_RE.get_or_init(|| {
        Regex::new(r"^(https?://[^/]+)/cdn-cgi/image/[^/]+/(https?://.+|.+)$")
            .expect("valid cloudflare full url regex")
    });
    let cf_rel = CF_REL_RE.get_or_init(|| {
        Regex::new(r"^/cdn-cgi/image/[^/]+/(.+)$").expect("valid cloudflare relative path regex")
    });

    let mut current = uri.trim().to_owned();
    if current.is_empty() {
        return current;
    }

    for _ in 0..4 {
        if let Some(caps) = cf_full.captures(&current) {
            let origin = &caps[1];
            let rest = &caps[2];
            if rest.starts_with("http://") || rest.starts_with("https://") {
                current = rest.to_owned();
            } else {
                current = format!("{origin}/{}", rest.trim_start_matches('/'));
            }
            continue;
        }
        if let Some(caps) = cf_rel.captures(&current) {
            let rest = &caps[1];
            if rest.starts_with("http://") || rest.starts_with("https://") {
                current = rest.to_owned();
            } else {
                current = format!("/{}", rest.trim_start_matches('/'));
            }
            continue;
        }
        break;
    }

    current
}

#[derive(Debug, Clone)]
pub struct RamStoreConfig {
    pub tmpfs_dir: PathBuf,
    pub total_budget_bytes: usize,
    pub image_budget_bytes: usize,
    pub webp_quality: f32,
}

impl Default for RamStoreConfig {
    fn default() -> Self {
        Self {
            tmpfs_dir: PathBuf::from(DEFAULT_TMPFS_DIR),
            total_budget_bytes: DEFAULT_RAM_BUDGET_BYTES,
            image_budget_bytes: DEFAULT_IMAGE_CACHE_CAP_BYTES,
            webp_quality: DEFAULT_WEBP_QUALITY,
        }
    }
}

impl RamStoreConfig {
    /// Create a production configuration enforcing the 40–50 MB RAM budget range.
    pub fn new(tmpfs_dir: impl Into<PathBuf>, total_budget_bytes: usize) -> Result<Self, StoreError> {
        if !(MIN_RAM_BUDGET_BYTES..=MAX_RAM_BUDGET_BYTES).contains(&total_budget_bytes) {
            return Err(StoreError::InvalidArgument(format!(
                "total_budget_bytes {total_budget_bytes} must be between {MIN_RAM_BUDGET_BYTES} and {MAX_RAM_BUDGET_BYTES}"
            )));
        }
        Ok(Self {
            tmpfs_dir: tmpfs_dir.into(),
            total_budget_bytes,
            image_budget_bytes: DEFAULT_IMAGE_CACHE_CAP_BYTES.min(total_budget_bytes),
            webp_quality: DEFAULT_WEBP_QUALITY,
        })
    }

    /// Create a configuration with custom byte budgets for deterministic unit tests.
    pub fn for_testing(
        tmpfs_dir: impl Into<PathBuf>,
        total_budget_bytes: usize,
        image_budget_bytes: usize,
    ) -> Result<Self, StoreError> {
        if total_budget_bytes == 0 {
            return Err(StoreError::InvalidArgument(
                "total_budget_bytes must be > 0".to_owned(),
            ));
        }
        if image_budget_bytes > total_budget_bytes {
            return Err(StoreError::InvalidArgument(
                "image_budget_bytes cannot exceed total_budget_bytes".to_owned(),
            ));
        }
        Ok(Self {
            tmpfs_dir: tmpfs_dir.into(),
            total_budget_bytes,
            image_budget_bytes,
            webp_quality: DEFAULT_WEBP_QUALITY,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RamStats {
    pub channel_bytes: usize,
    pub epg_bytes: usize,
    pub logo_bytes: usize,
    pub poster_bytes: usize,
    pub capsule_bytes: usize,
    pub total_bytes: usize,
    pub budget_bytes: usize,
    pub image_budget_bytes: usize,
    pub channel_count: usize,
    pub epg_channel_count: usize,
    pub logo_count: usize,
    pub poster_count: usize,
    pub capsule_count: usize,
    pub evicted_posters: u64,
    pub evicted_epg_slices: u64,
}

#[derive(Debug, Clone)]
struct PosterEntry {
    webp: Vec<u8>,
    bytes: usize,
    generation: u64,
}

/// Circular LRU cache for WebP-compressed posters.
#[derive(Debug, Default)]
pub struct ImageCache {
    entries: HashMap<String, PosterEntry>,
    lru_ring: VecDeque<(u64, String)>,
    next_gen: u64,
    total_bytes: usize,
    evicted_count: u64,
}

impl ImageCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bytes_used(&self) -> usize {
        self.total_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn evicted_count(&self) -> u64 {
        self.evicted_count
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn get(&mut self, key: &str) -> Option<&[u8]> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.next_gen = self.next_gen.wrapping_add(1);
        let epoch = self.next_gen;
        let entry = self.entries.get_mut(key)?;
        entry.generation = epoch;
        self.lru_ring.push_back((epoch, key.to_owned()));
        self.compact_if_needed();
        self.entries.get(key).map(|e| e.webp.as_slice())
    }

    pub fn insert(&mut self, key: String, webp: Vec<u8>) {
        let entry_bytes = key.len() + webp.len();
        self.next_gen = self.next_gen.wrapping_add(1);
        let epoch = self.next_gen;
        if let Some(prev) = self.entries.insert(
            key.clone(),
            PosterEntry {
                webp,
                bytes: entry_bytes,
                generation: epoch,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes);
        }
        self.total_bytes += entry_bytes;
        self.lru_ring.push_back((epoch, key));
        self.compact_if_needed();
    }

    pub fn remove(&mut self, key: &str) -> Option<Vec<u8>> {
        let removed = self.entries.remove(key)?;
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        Some(removed.webp)
    }

    pub fn evict_oldest(&mut self) -> Option<(String, usize)> {
        while let Some((epoch, key)) = self.lru_ring.pop_front() {
            let is_live = self
                .entries
                .get(&key)
                .is_some_and(|entry| entry.generation == epoch);
            if is_live && let Some(removed) = self.entries.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                self.evicted_count += 1;
                return Some((key, removed.bytes));
            }
        }
        None
    }

    fn compact_if_needed(&mut self) {
        if self.lru_ring.len() > self.entries.len().saturating_mul(4).max(64) {
            let entries = &self.entries;
            self.lru_ring.retain(|(epoch, key)| {
                entries.get(key).is_some_and(|entry| entry.generation == *epoch)
            });
        }
    }
}

#[derive(Debug, Clone)]
struct EpgSliceEntry {
    programs: Vec<EpgProgram>,
    bytes: usize,
    generation: u64,
}

#[derive(Debug, Clone)]
struct CapsuleEntry {
    capsule: QuickResumeCapsule,
    thumbnail_webp: Option<Vec<u8>>,
    bytes: usize,
}

struct RamStoreInner {
    config: RamStoreConfig,
    channels: Vec<ChannelSummary>,
    channel_bytes: usize,
    epg_slices: BTreeMap<String, EpgSliceEntry>,
    epg_lru: VecDeque<(u64, String)>,
    epg_gen: u64,
    epg_bytes: usize,
    evicted_epg_slices: u64,
    active_channel_id: Option<String>,
    logos: BTreeMap<String, Vec<u8>>,
    logo_bytes: usize,
    posters: ImageCache,
    capsules: BTreeMap<String, CapsuleEntry>,
    capsule_bytes: usize,
}

impl RamStoreInner {
    fn total_bytes(&self) -> usize {
        self.channel_bytes
            + self.epg_bytes
            + self.logo_bytes
            + self.posters.bytes_used()
            + self.capsule_bytes
    }

    fn enforce_budgets(&mut self) {
        while self.posters.bytes_used() > self.config.image_budget_bytes
            || self.total_bytes() > self.config.total_budget_bytes
        {
            if self.posters.evict_oldest().is_none() {
                break;
            }
        }

        if self.total_bytes() <= self.config.total_budget_bytes {
            return;
        }

        let mut deferred_active: Vec<(u64, String)> = Vec::new();
        while self.total_bytes() > self.config.total_budget_bytes {
            let Some((epoch, cid)) = self.epg_lru.pop_front() else {
                break;
            };
            let is_live = self
                .epg_slices
                .get(&cid)
                .is_some_and(|entry| entry.generation == epoch);
            if !is_live {
                continue;
            }
            if self.active_channel_id.as_deref() == Some(cid.as_str()) {
                deferred_active.push((epoch, cid));
                continue;
            }
            if let Some(removed) = self.epg_slices.remove(&cid) {
                self.epg_bytes = self.epg_bytes.saturating_sub(removed.bytes);
                self.evicted_epg_slices += 1;
            }
        }
        for item in deferred_active {
            self.epg_lru.push_back(item);
        }
    }

    fn resolve_webp_mut(&mut self, uri: &str) -> Option<Vec<u8>> {
        let norm = normalize_image_uri(uri);
        if norm.is_empty() {
            return None;
        }
        for candidate in cache_uri_candidates(&norm) {
            if let Some(logo) = self.logos.get(&candidate) {
                return Some(logo.clone());
            }
            if let Some(poster) = self.posters.get(&candidate) {
                return Some(poster.to_vec());
            }
        }
        None
    }

    fn stats(&self) -> RamStats {
        RamStats {
            channel_bytes: self.channel_bytes,
            epg_bytes: self.epg_bytes,
            logo_bytes: self.logo_bytes,
            poster_bytes: self.posters.bytes_used(),
            capsule_bytes: self.capsule_bytes,
            total_bytes: self.total_bytes(),
            budget_bytes: self.config.total_budget_bytes,
            image_budget_bytes: self.config.image_budget_bytes,
            channel_count: self.channels.len(),
            epg_channel_count: self.epg_slices.len(),
            logo_count: self.logos.len(),
            poster_count: self.posters.len(),
            capsule_count: self.capsules.len(),
            evicted_posters: self.posters.evicted_count(),
            evicted_epg_slices: self.evicted_epg_slices,
        }
    }
}

/// RAM-first in-memory store with `tmpfs` snapshot backing, WebP compression, and circular LRU eviction.
pub struct RamStore {
    inner: Mutex<RamStoreInner>,
}

impl RamStore {
    pub fn new(config: RamStoreConfig) -> Result<Self, StoreError> {
        std::fs::create_dir_all(&config.tmpfs_dir)?;
        Ok(Self {
            inner: Mutex::new(RamStoreInner {
                config,
                channels: Vec::new(),
                channel_bytes: 0,
                epg_slices: BTreeMap::new(),
                epg_lru: VecDeque::new(),
                epg_gen: 0,
                epg_bytes: 0,
                evicted_epg_slices: 0,
                active_channel_id: None,
                logos: BTreeMap::new(),
                logo_bytes: 0,
                posters: ImageCache::new(),
                capsules: BTreeMap::new(),
                capsule_bytes: 0,
            }),
        })
    }

    pub fn with_default_tmpfs() -> Result<Self, StoreError> {
        Self::new(RamStoreConfig::default())
    }

    pub fn tmpfs_dir(&self) -> PathBuf {
        self.lock().config.tmpfs_dir.clone()
    }

    pub fn catalog_snapshot_path(&self) -> PathBuf {
        self.lock().config.tmpfs_dir.join("catalog.zst")
    }

    pub fn ram_bytes_used(&self) -> usize {
        self.lock().total_bytes()
    }

    pub fn stats(&self) -> RamStats {
        self.lock().stats()
    }

    pub fn set_active_channel(&self, channel_id: Option<&str>) {
        let mut inner = self.lock();
        inner.active_channel_id = channel_id.map(str::to_owned);
    }

    /// Encode and store a poster image (PNG, JPEG, or WebP) in the circular LRU cache.
    ///
    /// Cloudflare `/cdn-cgi/image/.../` prefixes are stripped during URI normalization.
    pub fn put_image(&self, uri: &str, image_bytes: &[u8]) -> Result<String, StoreError> {
        let norm = normalize_image_uri(uri);
        if norm.is_empty() {
            return Err(StoreError::InvalidArgument(
                "image URI must not be empty".to_owned(),
            ));
        }
        if contains_secret_pattern(&norm) {
            return Err(StoreError::SecretRefused(tvos_protocol::SecretRefused {
                field: "image_uri".to_owned(),
            }));
        }
        let quality = self.lock().config.webp_quality;
        let webp = normalize_to_webp(image_bytes, quality)?;
        self.insert_poster_webp(norm, webp)
    }

    /// Encode raw RGBA8888 pixels to WebP via `libwebp` and store in the poster LRU cache.
    pub fn put_image_rgba(
        &self,
        uri: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<String, StoreError> {
        let norm = normalize_image_uri(uri);
        if norm.is_empty() {
            return Err(StoreError::InvalidArgument(
                "image URI must not be empty".to_owned(),
            ));
        }
        if contains_secret_pattern(&norm) {
            return Err(StoreError::SecretRefused(tvos_protocol::SecretRefused {
                field: "image_uri".to_owned(),
            }));
        }
        let quality = self.lock().config.webp_quality;
        let webp = encode_rgba_to_webp(rgba, width, height, quality)?;
        self.insert_poster_webp(norm, webp)
    }

    fn insert_poster_webp(&self, key: String, webp: Vec<u8>) -> Result<String, StoreError> {
        let entry_bytes = key.len() + webp.len();
        let mut inner = self.lock();
        let effective_image_cap = inner
            .config
            .image_budget_bytes
            .min(inner.config.total_budget_bytes);
        if entry_bytes > effective_image_cap {
            return Err(StoreError::BudgetExceeded {
                needed: entry_bytes,
                limit: effective_image_cap,
            });
        }
        let prev = inner.posters.remove(&key);
        inner.posters.insert(key.clone(), webp);
        inner.enforce_budgets();

        if inner.total_bytes() > inner.config.total_budget_bytes {
            let needed = inner.total_bytes();
            let limit = inner.config.total_budget_bytes;
            inner.posters.remove(&key);
            if let Some(old_webp) = prev {
                inner.posters.insert(key, old_webp);
            }
            return Err(StoreError::BudgetExceeded { needed, limit });
        }
        Ok(key)
    }

    /// Store a channel logo compressed as WebP (persisted in `catalog.zst`).
    pub fn put_logo(&self, uri: &str, image_bytes: &[u8]) -> Result<String, StoreError> {
        let norm = normalize_image_uri(uri);
        if norm.is_empty() {
            return Err(StoreError::InvalidArgument(
                "logo URI must not be empty".to_owned(),
            ));
        }
        if contains_secret_pattern(&norm) {
            return Err(StoreError::SecretRefused(tvos_protocol::SecretRefused {
                field: "logo_uri".to_owned(),
            }));
        }
        let quality = self.lock().config.webp_quality;
        let webp = normalize_to_webp(image_bytes, quality)?;
        self.insert_logo_webp(norm, webp)
    }

    /// Encode raw RGBA8888 pixels to WebP via `libwebp` and store as a channel logo.
    pub fn put_logo_rgba(
        &self,
        uri: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<String, StoreError> {
        let norm = normalize_image_uri(uri);
        if norm.is_empty() {
            return Err(StoreError::InvalidArgument(
                "logo URI must not be empty".to_owned(),
            ));
        }
        if contains_secret_pattern(&norm) {
            return Err(StoreError::SecretRefused(tvos_protocol::SecretRefused {
                field: "logo_uri".to_owned(),
            }));
        }
        let quality = self.lock().config.webp_quality;
        let webp = encode_rgba_to_webp(rgba, width, height, quality)?;
        self.insert_logo_webp(norm, webp)
    }

    fn insert_logo_webp(&self, key: String, webp: Vec<u8>) -> Result<String, StoreError> {
        let new_bytes = key.len() + webp.len();
        let mut inner = self.lock();
        let prev = inner.logos.insert(key.clone(), webp);
        if let Some(ref old) = prev {
            inner.logo_bytes = inner.logo_bytes.saturating_sub(key.len() + old.len());
        }
        inner.logo_bytes += new_bytes;
        inner.enforce_budgets();

        if inner.total_bytes() > inner.config.total_budget_bytes {
            let needed = inner.total_bytes();
            let limit = inner.config.total_budget_bytes;
            inner.logos.remove(&key);
            inner.logo_bytes = inner.logo_bytes.saturating_sub(new_bytes);
            if let Some(old) = prev {
                inner.logo_bytes += key.len() + old.len();
                inner.logos.insert(key, old);
            }
            return Err(StoreError::BudgetExceeded { needed, limit });
        }
        Ok(key)
    }

    /// Return compressed WebP bytes for a logo or poster URI (promoting posters in LRU).
    pub fn get_webp(&self, uri: &str) -> Option<Vec<u8>> {
        self.lock().resolve_webp_mut(uri)
    }

    pub fn has_poster(&self, uri: &str) -> bool {
        let norm = normalize_image_uri(uri);
        let inner = self.lock();
        cache_uri_candidates(&norm)
            .into_iter()
            .any(|c| inner.posters.contains(&c))
    }

    pub fn set_channels(&self, channels: Vec<ChannelSummary>) -> Result<(), StoreError> {
        let val = serde_json::to_value(&channels)?;
        guard_no_secrets(&val, "channels")?;

        let new_bytes: usize = channels.iter().map(estimate_channel_bytes).sum();
        let mut inner = self.lock();
        let old_channels = std::mem::replace(&mut inner.channels, channels);
        let old_bytes = std::mem::replace(&mut inner.channel_bytes, new_bytes);
        inner.enforce_budgets();

        if inner.total_bytes() > inner.config.total_budget_bytes {
            let needed = inner.total_bytes();
            let limit = inner.config.total_budget_bytes;
            inner.channels = old_channels;
            inner.channel_bytes = old_bytes;
            return Err(StoreError::BudgetExceeded { needed, limit });
        }
        Ok(())
    }

    pub fn channels(&self) -> Vec<ChannelSummary> {
        self.lock().channels.clone()
    }

    pub fn put_epg_slice(
        &self,
        channel_id: &str,
        programs: Vec<EpgProgram>,
    ) -> Result<(), StoreError> {
        if contains_secret_pattern(channel_id) {
            return Err(StoreError::SecretRefused(tvos_protocol::SecretRefused {
                field: "channel_id".to_owned(),
            }));
        }
        let val = serde_json::to_value(&programs)?;
        guard_no_secrets(&val, "epg_programs")?;

        let slice_bytes = estimate_epg_slice_bytes(channel_id, &programs);
        let mut inner = self.lock();
        if slice_bytes > inner.config.total_budget_bytes {
            return Err(StoreError::BudgetExceeded {
                needed: slice_bytes,
                limit: inner.config.total_budget_bytes,
            });
        }
        inner.epg_gen = inner.epg_gen.wrapping_add(1);
        let epoch = inner.epg_gen;
        let prev = inner.epg_slices.insert(
            channel_id.to_owned(),
            EpgSliceEntry {
                programs,
                bytes: slice_bytes,
                generation: epoch,
            },
        );
        if let Some(ref old) = prev {
            inner.epg_bytes = inner.epg_bytes.saturating_sub(old.bytes);
        }
        inner.epg_bytes += slice_bytes;
        inner.epg_lru.push_back((epoch, channel_id.to_owned()));
        inner.enforce_budgets();

        if inner.total_bytes() > inner.config.total_budget_bytes {
            let needed = inner.total_bytes();
            let limit = inner.config.total_budget_bytes;
            if let Some(removed) = inner.epg_slices.remove(channel_id) {
                inner.epg_bytes = inner.epg_bytes.saturating_sub(removed.bytes);
            }
            if let Some(old) = prev {
                inner.epg_bytes += old.bytes;
                inner.epg_slices.insert(channel_id.to_owned(), old);
            }
            return Err(StoreError::BudgetExceeded { needed, limit });
        }
        Ok(())
    }

    pub fn get_epg_slice(&self, channel_id: &str) -> Option<Vec<EpgProgram>> {
        let mut inner = self.lock();
        if !inner.epg_slices.contains_key(channel_id) {
            return None;
        }
        inner.epg_gen = inner.epg_gen.wrapping_add(1);
        let epoch = inner.epg_gen;
        let slice = inner.epg_slices.get_mut(channel_id)?;
        slice.generation = epoch;
        let cloned = slice.programs.clone();
        inner.epg_lru.push_back((epoch, channel_id.to_owned()));
        Some(cloned)
    }

    pub fn put_capsule(
        &self,
        key: &str,
        capsule: QuickResumeCapsule,
        thumbnail_webp: Option<Vec<u8>>,
    ) -> Result<(), StoreError> {
        if contains_secret_pattern(key) {
            return Err(StoreError::SecretRefused(tvos_protocol::SecretRefused {
                field: "capsule_key".to_owned(),
            }));
        }
        let val = serde_json::to_value(&capsule)?;
        guard_no_secrets(&val, "capsule")?;

        let entry_bytes = key.len()
            + estimate_capsule_bytes(&capsule)
            + thumbnail_webp.as_ref().map_or(0, Vec::len);
        let mut inner = self.lock();
        let prev = inner.capsules.insert(
            key.to_owned(),
            CapsuleEntry {
                capsule,
                thumbnail_webp,
                bytes: entry_bytes,
            },
        );
        if let Some(ref old) = prev {
            inner.capsule_bytes = inner.capsule_bytes.saturating_sub(old.bytes);
        }
        inner.capsule_bytes += entry_bytes;
        inner.enforce_budgets();

        if inner.total_bytes() > inner.config.total_budget_bytes {
            let needed = inner.total_bytes();
            let limit = inner.config.total_budget_bytes;
            inner.capsules.remove(key);
            inner.capsule_bytes = inner.capsule_bytes.saturating_sub(entry_bytes);
            if let Some(old) = prev {
                inner.capsule_bytes += old.bytes;
                inner.capsules.insert(key.to_owned(), old);
            }
            return Err(StoreError::BudgetExceeded { needed, limit });
        }
        Ok(())
    }

    pub fn get_capsule(&self, key: &str) -> Option<(QuickResumeCapsule, Option<Vec<u8>>)> {
        let inner = self.lock();
        inner
            .capsules
            .get(key)
            .map(|e| (e.capsule.clone(), e.thumbnail_webp.clone()))
    }

    /// Export channels, 7-day EPG slices, and compressed WebP logos into an atomic `catalog.zst` file.
    pub fn save_catalog_snapshot(
        &self,
        path: Option<&Path>,
        created_at_ms: i64,
    ) -> Result<usize, StoreError> {
        let (target_path, snapshot) = {
            let inner = self.lock();
            let target = path
                .map(Path::to_path_buf)
                .unwrap_or_else(|| inner.config.tmpfs_dir.join("catalog.zst"));
            let epg_slices = inner
                .epg_slices
                .iter()
                .map(|(cid, entry)| (cid.clone(), entry.programs.clone()))
                .collect();
            let snap = CatalogSnapshot {
                version: 1,
                created_at_ms,
                channels: inner.channels.clone(),
                epg_slices,
                logos: inner.logos.clone(),
            };
            (target, snap)
        };
        save_catalog_snapshot_file(&target_path, &snapshot)
    }

    /// Cold-load `catalog.zst` into `RamStore` (replacing channels, EPG slices, and logos).
    pub fn load_catalog_snapshot(&self, path: Option<&Path>) -> Result<CatalogSnapshot, StoreError> {
        let target_path = {
            let inner = self.lock();
            path.map(Path::to_path_buf)
                .unwrap_or_else(|| inner.config.tmpfs_dir.join("catalog.zst"))
        };
        let snap = load_catalog_snapshot_file(&target_path)?;
        self.apply_snapshot(&snap)?;
        Ok(snap)
    }

    pub fn apply_snapshot(&self, snap: &CatalogSnapshot) -> Result<(), StoreError> {
        let channel_bytes: usize = snap.channels.iter().map(estimate_channel_bytes).sum();
        let logo_bytes: usize = snap.logos.iter().map(|(k, v)| k.len() + v.len()).sum();

        let mut inner = self.lock();
        let active_epg_bytes = inner
            .active_channel_id
            .as_ref()
            .and_then(|cid| {
                snap.epg_slices
                    .get(cid)
                    .map(|progs| estimate_epg_slice_bytes(cid, progs))
            })
            .unwrap_or(0);
        let min_required = channel_bytes + logo_bytes + inner.capsule_bytes + active_epg_bytes;
        if min_required > inner.config.total_budget_bytes {
            return Err(StoreError::BudgetExceeded {
                needed: min_required,
                limit: inner.config.total_budget_bytes,
            });
        }

        let old_channels = std::mem::replace(&mut inner.channels, snap.channels.clone());
        let old_channel_bytes = std::mem::replace(&mut inner.channel_bytes, channel_bytes);
        let old_logos = std::mem::replace(&mut inner.logos, snap.logos.clone());
        let old_logo_bytes = std::mem::replace(&mut inner.logo_bytes, logo_bytes);
        let old_epg_slices = std::mem::take(&mut inner.epg_slices);
        let old_epg_lru = std::mem::take(&mut inner.epg_lru);
        let old_epg_bytes = std::mem::replace(&mut inner.epg_bytes, 0);

        for (cid, progs) in &snap.epg_slices {
            let slice_bytes = estimate_epg_slice_bytes(cid, progs);
            inner.epg_gen = inner.epg_gen.wrapping_add(1);
            let epoch = inner.epg_gen;
            inner.epg_slices.insert(
                cid.clone(),
                EpgSliceEntry {
                    programs: progs.clone(),
                    bytes: slice_bytes,
                    generation: epoch,
                },
            );
            inner.epg_bytes += slice_bytes;
            inner.epg_lru.push_back((epoch, cid.clone()));
        }

        inner.enforce_budgets();
        if inner.total_bytes() > inner.config.total_budget_bytes {
            let needed = inner.total_bytes();
            let limit = inner.config.total_budget_bytes;
            inner.channels = old_channels;
            inner.channel_bytes = old_channel_bytes;
            inner.logos = old_logos;
            inner.logo_bytes = old_logo_bytes;
            inner.epg_slices = old_epg_slices;
            inner.epg_lru = old_epg_lru;
            inner.epg_bytes = old_epg_bytes;
            return Err(StoreError::BudgetExceeded { needed, limit });
        }
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RamStoreInner> {
        self.inner.lock().expect("RamStore mutex poisoned")
    }
}

impl ImageProvider for RamStore {
    fn get_rgba(&self, cache_uri: &str) -> Option<(u32, u32, Vec<u8>)> {
        let webp = self.get_webp(cache_uri)?;
        decode_webp_to_rgba(&webp).ok()
    }
}

fn cache_uri_candidates(norm: &str) -> Vec<String> {
    let mut candidates = vec![norm.to_owned()];
    if norm.starts_with("cache://") {
        if let Some(stripped) = norm.strip_suffix(".webp") {
            candidates.push(stripped.to_owned());
        } else {
            candidates.push(format!("{norm}.webp"));
        }
    }
    candidates
}

fn estimate_channel_bytes(ch: &ChannelSummary) -> usize {
    let cats_bytes: usize = ch.categories.as_ref().map_or(0, |cats| {
        cats.iter()
            .map(|s| std::mem::size_of::<String>() + s.len())
            .sum()
    });
    std::mem::size_of::<ChannelSummary>()
        + ch.id.len()
        + ch.title.len()
        + ch.logo_uri.len()
        + cats_bytes
}

fn estimate_epg_slice_bytes(channel_id: &str, programs: &[EpgProgram]) -> usize {
    let progs_bytes: usize = programs
        .iter()
        .map(|p| {
            std::mem::size_of::<EpgProgram>()
                + p.id.len()
                + p.channel_id.len()
                + p.title.len()
                + p.subtitle.as_ref().map_or(0, String::len)
                + p.poster_uri.as_ref().map_or(0, String::len)
        })
        .sum();
    channel_id.len() + progs_bytes
}

fn estimate_capsule_bytes(capsule: &QuickResumeCapsule) -> usize {
    let nav_bytes: usize = capsule
        .nav_stack
        .iter()
        .map(|n| std::mem::size_of_val(n) + n.key.len() + n.title.len())
        .sum();
    let media_bytes = capsule.media_ref.as_ref().map_or(0, |m| m.id.len());
    std::mem::size_of::<QuickResumeCapsule>()
        + capsule.section.len()
        + capsule.filter.len()
        + capsule.focus_key.len()
        + capsule.snapshot_uri.as_ref().map_or(0, String::len)
        + nav_bytes
        + media_bytes
}
