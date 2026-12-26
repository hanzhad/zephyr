//! Asset pipeline combining a byte-budgeted RAM LRU pixel cache over `blob-cache` and `imgdec`.

use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant};
use contracts::data::{
    AssetControlPort, AssetLookupPort, AssetManifestSink, AssetPixelReadPort, AssetPrefetchReq,
    AssetWritePort, DataError, DecodedRgba,
};

pub use blob_cache::{BlobCacheError, BlobStorePort};
pub use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};

/// Number of bounded background worker threads used for asset prefetching.
pub const PREFETCH_WORKERS: usize = 4;

/// Optional callback invoked by background prefetch workers to fetch encoded asset bytes.
pub type AssetFetcher = Arc<dyn Fn(&str) -> Result<Bytes, DataError> + Send + Sync>;

/// In-memory byte-budgeted LRU cache for decoded RGBA8 images.
pub mod ram_lru {
    use std::collections::{HashMap, VecDeque};

    use imgdec::DecodedImage;

    /// Pure-std LRU cache for [`DecodedImage`] values bounded by total RGBA8 byte size.
    #[derive(Debug, Clone)]
    pub struct LruPixelCache {
        max_bytes: usize,
        total_bytes: usize,
        entries: HashMap<String, DecodedImage>,
        order: VecDeque<String>,
    }

    impl LruPixelCache {
        pub fn new(max_bytes: usize) -> Self {
            Self {
                max_bytes,
                total_bytes: 0,
                entries: HashMap::new(),
                order: VecDeque::new(),
            }
        }

        pub fn get(&mut self, key: &str) -> Option<DecodedImage> {
            let image = self.entries.get(key)?.clone();
            self.touch(key);
            Some(image)
        }

        pub fn put(&mut self, key: &str, image: DecodedImage) -> bool {
            let entry_bytes = image.pixels_rgba8.len();
            if entry_bytes > self.max_bytes {
                return false;
            }
            if self.entries.contains_key(key) {
                self.remove(key);
            }
            let budget = self.max_bytes - entry_bytes;
            while self.total_bytes > budget {
                let Some(oldest) = self.order.pop_front() else { break };
                if let Some(removed) = self.entries.remove(&oldest) {
                    self.total_bytes -= removed.pixels_rgba8.len();
                }
            }
            let owned = key.to_owned();
            self.total_bytes += entry_bytes;
            self.entries.insert(owned.clone(), image);
            self.order.push_back(owned);
            true
        }

        pub fn remove(&mut self, key: &str) -> Option<DecodedImage> {
            let removed = self.entries.remove(key)?;
            self.total_bytes -= removed.pixels_rgba8.len();
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                self.order.remove(pos);
            }
            Some(removed)
        }

        pub fn len(&self) -> usize {
            self.entries.len()
        }

        pub fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }

        pub fn total_bytes(&self) -> usize {
            self.total_bytes
        }

        pub fn max_bytes(&self) -> usize {
            self.max_bytes
        }

        pub fn clear(&mut self) {
            self.entries.clear();
            self.order.clear();
            self.total_bytes = 0;
        }

        fn touch(&mut self, key: &str) {
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                if let Some(existing) = self.order.remove(pos) {
                    self.order.push_back(existing);
                }
            }
        }
    }
}

/// Error returned by [`AssetPipeline::get_or_decode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetError {
    NotFound { key: String },
    DecodeFailed(ImageDecodeError),
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { key } => write!(f, "asset blob not found for key '{key}'"),
            Self::DecodeFailed(err) => write!(f, "failed to decode asset: {err}"),
        }
    }
}

impl Error for AssetError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::NotFound { .. } => None,
            Self::DecodeFailed(err) => Some(err),
        }
    }
}

/// Read-through asset pipeline pairing a [`ram_lru::LruPixelCache`] with a blob store and decoder.
#[derive(Debug, Clone)]
pub struct AssetPipeline<B, D> {
    blob_store: B,
    decoder: D,
    ram_cache: ram_lru::LruPixelCache,
    max_width: u32,
    max_height: u32,
}

impl<B: BlobStorePort, D: ImageDecoderPort> AssetPipeline<B, D> {
    pub fn new(
        blob_store: B,
        decoder: D,
        ram_max_bytes: usize,
        max_width: u32,
        max_height: u32,
    ) -> Self {
        Self {
            blob_store,
            decoder,
            ram_cache: ram_lru::LruPixelCache::new(ram_max_bytes),
            max_width,
            max_height,
        }
    }

    pub fn get_or_decode(&mut self, key: &str) -> Result<DecodedImage, AssetError> {
        if let Some(image) = self.ram_cache.get(key) {
            return Ok(image);
        }
        let bytes = self.blob_store.get(key).ok_or_else(|| AssetError::NotFound {
            key: key.to_owned(),
        })?;
        let decoded = self
            .decoder
            .decode_rgba8(&bytes, self.max_width, self.max_height)
            .map_err(AssetError::DecodeFailed)?;
        let _ = self.ram_cache.put(key, decoded.clone());
        Ok(decoded)
    }

    pub fn invalidate_ram(&mut self, key: &str) -> bool {
        self.ram_cache.remove(key).is_some()
    }

    pub fn invalidate(&mut self, key: &str) -> bool {
        let removed_ram = self.ram_cache.remove(key).is_some();
        let removed_blob = self.blob_store.remove(key).is_some();
        removed_ram || removed_blob
    }

    pub fn ram_bytes(&self) -> usize {
        self.ram_cache.total_bytes()
    }

    pub fn ram_len(&self) -> usize {
        self.ram_cache.len()
    }

    pub fn blob_store(&self) -> &B {
        &self.blob_store
    }

    pub fn blob_store_mut(&mut self) -> &mut B {
        &mut self.blob_store
    }
}

struct PrefetchQueue {
    items: VecDeque<AssetPrefetchReq>,
    shutdown: bool,
}

struct SharedState<B, D> {
    blob_store: Mutex<B>,
    decoder: D,
    ram_cache: Mutex<ram_lru::LruPixelCache>,
    manifest: RwLock<HashMap<String, String>>,
    queue: Mutex<PrefetchQueue>,
    cv: Condvar,
    allowed_hosts: Vec<String>,
    fetcher: Option<AssetFetcher>,
    max_width: u32,
    max_height: u32,
}

impl<B: BlobStorePort, D: ImageDecoderPort> SharedState<B, D> {
    fn decode_from_l2(&self, key: &str) -> Result<Option<DecodedRgba>, DataError> {
        if let Some(img) = self.ram_cache.lock().unwrap().get(key) {
            return Ok(Some(DecodedRgba {
                width: img.width,
                height: img.height,
                pixels: Bytes::from(img.pixels_rgba8),
            }));
        }
        let Some(bytes) = self.blob_store.lock().unwrap().get(key) else {
            return Ok(None);
        };
        let decoded = self
            .decoder
            .decode_rgba8(&bytes, self.max_width, self.max_height)
            .map_err(|e| DataError::Storage {
                message: e.to_string(),
            })?;
        let _ = self.ram_cache.lock().unwrap().put(key, decoded.clone());
        Ok(Some(DecodedRgba {
            width: decoded.width,
            height: decoded.height,
            pixels: Bytes::from(decoded.pixels_rgba8),
        }))
    }
}

/// Thread-safe (`&self`, `Send + Sync`) asset pipeline backed by L1 RAM LRU, L2 blob store,
/// a host allowlist, and a bounded 4-worker background prefetch pool.
pub struct SharedAssetPipeline<B, D> {
    state: Arc<SharedState<B, D>>,
    workers: Vec<JoinHandle<()>>,
}

impl<B: BlobStorePort + Send + 'static, D: ImageDecoderPort + 'static> SharedAssetPipeline<B, D> {
    pub fn new(
        blob_store: B,
        decoder: D,
        ram_max_bytes: usize,
        max_width: u32,
        max_height: u32,
        allowed_hosts: Vec<String>,
        fetcher: Option<AssetFetcher>,
    ) -> Self {
        let state = Arc::new(SharedState {
            blob_store: Mutex::new(blob_store),
            decoder,
            ram_cache: Mutex::new(ram_lru::LruPixelCache::new(ram_max_bytes)),
            manifest: RwLock::new(HashMap::new()),
            queue: Mutex::new(PrefetchQueue {
                items: VecDeque::new(),
                shutdown: false,
            }),
            cv: Condvar::new(),
            allowed_hosts: allowed_hosts.into_iter().map(|h| h.to_ascii_lowercase()).collect(),
            fetcher,
            max_width,
            max_height,
        });

        let mut workers = Vec::with_capacity(PREFETCH_WORKERS);
        for _ in 0..PREFETCH_WORKERS {
            let shared = Arc::clone(&state);
            workers.push(thread::spawn(move || loop {
                let req = {
                    let mut q = shared.queue.lock().unwrap();
                    while q.items.is_empty() && !q.shutdown {
                        q = shared.cv.wait(q).unwrap();
                    }
                    if q.shutdown && q.items.is_empty() {
                        break;
                    }
                    q.items.pop_front()
                };
                let Some(req) = req else { continue };
                let Some(ref fetcher) = shared.fetcher else { continue };
                if let Ok(bytes) = fetcher(&req.url) {
                    let key = asset_key(&req.id, req.variant);
                    let _ = shared.blob_store.lock().unwrap().put(&key, bytes.to_vec());
                    let _ = shared.ram_cache.lock().unwrap().remove(&key);
                    let _ = shared.decode_from_l2(&key);
                }
            }));
        }

        Self { state, workers }
    }

    pub fn registered_url(&self, id: &AssetId, variant: AssetVariant) -> Option<String> {
        self.state.manifest.read().unwrap().get(&asset_key(id, variant)).cloned()
    }

    pub fn ram_bytes(&self) -> usize {
        self.state.ram_cache.lock().unwrap().total_bytes()
    }

    pub fn ram_len(&self) -> usize {
        self.state.ram_cache.lock().unwrap().len()
    }

    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }

    fn check_url(&self, url: &str) -> Result<(), DataError> {
        let host = extract_url_host(url).ok_or_else(|| DataError::AllowlistBlocked {
            host: url.to_owned(),
        })?;
        let lower = host.to_ascii_lowercase();
        let allowed = self
            .state
            .allowed_hosts
            .iter()
            .any(|a| lower == *a || lower.ends_with(&format!(".{a}")));
        if allowed {
            Ok(())
        } else {
            Err(DataError::AllowlistBlocked { host: lower })
        }
    }
}

impl<B, D> Drop for SharedAssetPipeline<B, D> {
    fn drop(&mut self) {
        {
            let mut q = self.state.queue.lock().unwrap();
            q.shutdown = true;
            self.state.cv.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

impl<B: BlobStorePort + Send + 'static, D: ImageDecoderPort + 'static> AssetPixelReadPort
    for SharedAssetPipeline<B, D>
{
    fn read_decoded_rgba(
        &self,
        id: &AssetId,
        variant: AssetVariant,
    ) -> Result<Option<DecodedRgba>, DataError> {
        self.state.decode_from_l2(&asset_key(id, variant))
    }
}

impl<B: BlobStorePort + Send + 'static, D: ImageDecoderPort + 'static> AssetLookupPort
    for SharedAssetPipeline<B, D>
{
    fn lookup_asset(&self, id: &AssetId, variant: AssetVariant) -> Result<Option<Bytes>, DataError> {
        Ok(self
            .state
            .blob_store
            .lock()
            .unwrap()
            .get(&asset_key(id, variant))
            .map(Bytes::from))
    }
}

impl<B: BlobStorePort + Send + 'static, D: ImageDecoderPort + 'static> AssetWritePort
    for SharedAssetPipeline<B, D>
{
    fn store_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
        bytes: Bytes,
    ) -> Result<(), DataError> {
        let key = asset_key(id, variant);
        self.state
            .blob_store
            .lock()
            .unwrap()
            .put(&key, bytes.to_vec())
            .map_err(|e| DataError::Storage {
                message: e.to_string(),
            })?;
        let _ = self.state.ram_cache.lock().unwrap().remove(&key);
        Ok(())
    }
}

impl<B: BlobStorePort + Send + 'static, D: ImageDecoderPort + 'static> AssetManifestSink
    for SharedAssetPipeline<B, D>
{
    fn register_url(&self, id: &AssetId, variant: AssetVariant, url: &str) {
        self.state
            .manifest
            .write()
            .unwrap()
            .insert(asset_key(id, variant), url.to_owned());
    }
}

impl<B: BlobStorePort + Send + 'static, D: ImageDecoderPort + 'static> AssetControlPort
    for SharedAssetPipeline<B, D>
{
    fn prefetch_assets(&self, requests: &[AssetPrefetchReq]) -> Result<(), DataError> {
        for req in requests {
            self.check_url(&req.url)?;
        }
        let mut q = self.state.queue.lock().unwrap();
        for req in requests {
            q.items.push_back(req.clone());
        }
        self.state.cv.notify_all();
        Ok(())
    }
}

fn asset_key(id: &AssetId, variant: AssetVariant) -> String {
    format!("{}:{variant:?}", id.0)
}

fn extract_url_host(url: &str) -> Option<&str> {
    if url
        .bytes()
        .any(|b| b == b'\\' || b <= 0x20 || b == 0x7f)
    {
        return None;
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let host = if let Some(after_bracket) = hostport.strip_prefix('[') {
        let (ipv6, tail) = after_bracket.split_once(']')?;
        if ipv6.is_empty() {
            return None;
        }
        if !tail.is_empty() {
            let port = tail.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        ipv6
    } else {
        match hostport.split_once(':') {
            Some((h, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                h
            }
            None => hostport,
        }
    };
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}
