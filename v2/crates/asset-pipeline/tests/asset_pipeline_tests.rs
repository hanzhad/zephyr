//! Acceptance tests for `asset-pipeline` (`AssetPipeline` and `ram_lru::LruPixelCache`).
//!
//! Expected public API in `asset_pipeline`:
//! ```text
//! pub use blob_cache::{BlobCacheError, BlobStorePort};
//! pub use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};
//!
//! pub mod ram_lru {
//!     use imgdec::DecodedImage;
//!
//!     pub struct LruPixelCache { ... }
//!     impl LruPixelCache {
//!         pub fn new(max_bytes: usize) -> Self;
//!         pub fn get(&mut self, key: &str) -> Option<DecodedImage>;
//!         pub fn put(&mut self, key: &str, image: DecodedImage) -> bool;
//!         pub fn remove(&mut self, key: &str) -> Option<DecodedImage>;
//!         pub fn len(&self) -> usize;
//!         pub fn is_empty(&self) -> bool;
//!         pub fn total_bytes(&self) -> usize;
//!         pub fn max_bytes(&self) -> usize;
//!         pub fn clear(&mut self);
//!     }
//! }
//!
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub enum AssetError {
//!     NotFound { key: String },
//!     DecodeFailed(ImageDecodeError),
//! }
//! impl std::fmt::Display for AssetError { ... }
//! impl std::error::Error for AssetError { ... }
//!
//! impl<B: BlobStorePort, D: ImageDecoderPort> AssetPipeline<B, D> {
//!     pub fn new(
//!         blob_store: B,
//!         decoder: D,
//!         ram_max_bytes: usize,
//!         max_width: u32,
//!         max_height: u32,
//!     ) -> Self;
//!     pub fn get_or_decode(&mut self, key: &str) -> Result<DecodedImage, AssetError>;
//!     pub fn invalidate_ram(&mut self, key: &str) -> bool;
//!     pub fn invalidate(&mut self, key: &str) -> bool;
//!     pub fn ram_bytes(&self) -> usize;
//!     pub fn ram_len(&self) -> usize;
//!     pub fn blob_store(&self) -> &B;
//!     pub fn blob_store_mut(&mut self) -> &mut B;
//! }
//! ```

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use asset_pipeline::ram_lru::LruPixelCache;
use asset_pipeline::{
    AssetError, AssetPipeline, BlobCacheError, BlobStorePort, DecodedImage, ImageDecodeError,
    ImageDecoderPort,
};

#[derive(Default)]
struct FakeBlobStore {
    entries: HashMap<String, Vec<u8>>,
    total_bytes: usize,
    get_calls: Arc<AtomicUsize>,
    remove_calls: Arc<AtomicUsize>,
}

impl FakeBlobStore {
    fn new(get_calls: Arc<AtomicUsize>, remove_calls: Arc<AtomicUsize>) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            get_calls,
            remove_calls,
        }
    }

    fn seed(&mut self, key: &str, bytes: Vec<u8>) {
        if let Some(old) = self.entries.insert(key.to_string(), bytes.clone()) {
            self.total_bytes -= old.len();
        }
        self.total_bytes += bytes.len();
    }
}

impl BlobStorePort for FakeBlobStore {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.get_calls.fetch_add(1, Ordering::SeqCst);
        self.entries.get(key).cloned()
    }

    fn put(&mut self, key: &str, bytes: Vec<u8>) -> Result<(), BlobCacheError> {
        self.seed(key, bytes);
        Ok(())
    }

    fn remove(&mut self, key: &str) -> Option<Vec<u8>> {
        self.remove_calls.fetch_add(1, Ordering::SeqCst);
        let removed = self.entries.remove(key)?;
        self.total_bytes -= removed.len();
        Some(removed)
    }

    fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

struct FakeDecoder {
    width: u32,
    height: u32,
    decode_calls: Arc<AtomicUsize>,
    seen_bounds: Arc<Mutex<Vec<(u32, u32)>>>,
    forced_error: Option<ImageDecodeError>,
}

impl FakeDecoder {
    fn new(
        width: u32,
        height: u32,
        decode_calls: Arc<AtomicUsize>,
        seen_bounds: Arc<Mutex<Vec<(u32, u32)>>>,
    ) -> Self {
        Self {
            width,
            height,
            decode_calls,
            seen_bounds,
            forced_error: None,
        }
    }

    fn failing(error: ImageDecodeError, decode_calls: Arc<AtomicUsize>) -> Self {
        Self {
            width: 1,
            height: 1,
            decode_calls,
            seen_bounds: Arc::new(Mutex::new(Vec::new())),
            forced_error: Some(error),
        }
    }
}

impl ImageDecoderPort for FakeDecoder {
    fn decode_rgba8(
        &self,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
    ) -> Result<DecodedImage, ImageDecodeError> {
        self.decode_calls.fetch_add(1, Ordering::SeqCst);
        self.seen_bounds
            .lock()
            .expect("bounds mutex poisoned")
            .push((max_width, max_height));

        if let Some(ref err) = self.forced_error {
            return Err(err.clone());
        }
        if bytes.is_empty() {
            return Err(ImageDecodeError::EmptyInput);
        }
        if self.width > max_width || self.height > max_height {
            return Err(ImageDecodeError::DimensionsOutOfBounds {
                width: self.width,
                height: self.height,
                max_width,
                max_height,
            });
        }

        let pixel_count = (self.width as usize) * (self.height as usize);
        let mut pixels_rgba8 = Vec::with_capacity(pixel_count * 4);
        for i in 0..pixel_count {
            let seed = bytes[i % bytes.len()];
            pixels_rgba8.push(seed);
            pixels_rgba8.push(seed.wrapping_add(1));
            pixels_rgba8.push(seed.wrapping_add(2));
            pixels_rgba8.push(0xFF);
        }
        Ok(DecodedImage {
            width: self.width,
            height: self.height,
            pixels_rgba8,
        })
    }
}

fn make_image(width: u32, height: u32, fill: u8) -> DecodedImage {
    let pixel_count = (width as usize) * (height as usize);
    DecodedImage {
        width,
        height,
        pixels_rgba8: vec![fill; pixel_count * 4],
    }
}

fn build_pipeline(
    width: u32,
    height: u32,
    ram_max_bytes: usize,
    max_width: u32,
    max_height: u32,
) -> (
    AssetPipeline<FakeBlobStore, FakeDecoder>,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    Arc<Mutex<Vec<(u32, u32)>>>,
) {
    let get_calls = Arc::new(AtomicUsize::new(0));
    let remove_calls = Arc::new(AtomicUsize::new(0));
    let decode_calls = Arc::new(AtomicUsize::new(0));
    let seen_bounds = Arc::new(Mutex::new(Vec::new()));

    let blobs = FakeBlobStore::new(Arc::clone(&get_calls), Arc::clone(&remove_calls));
    let decoder = FakeDecoder::new(
        width,
        height,
        Arc::clone(&decode_calls),
        Arc::clone(&seen_bounds),
    );
    let pipeline = AssetPipeline::new(blobs, decoder, ram_max_bytes, max_width, max_height);
    (pipeline, get_calls, remove_calls, decode_calls, seen_bounds)
}

#[test]
fn ram_lru_hit_miss_eviction_and_recency() {
    // Each 2x1 RGBA8 image is 8 bytes. Budget of 16 bytes fits exactly two entries.
    let mut cache = LruPixelCache::new(16);
    assert!(cache.is_empty());
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.total_bytes(), 0);
    assert_eq!(cache.max_bytes(), 16);
    assert_eq!(cache.get("missing"), None);

    assert!(cache.put("a", make_image(2, 1, 0x11)));
    assert!(cache.put("b", make_image(2, 1, 0x22)));
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.total_bytes(), 16);
    assert!(!cache.is_empty());

    // Accessing "a" marks it MRU, so inserting "c" must evict "b".
    assert_eq!(cache.get("a"), Some(make_image(2, 1, 0x11)));
    assert!(cache.put("c", make_image(2, 1, 0x33)));
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.total_bytes(), 16);
    assert_eq!(cache.get("b"), None);
    assert_eq!(cache.get("a"), Some(make_image(2, 1, 0x11)));
    assert_eq!(cache.get("c"), Some(make_image(2, 1, 0x33)));

    // Remove and clear release tracked bytes.
    assert_eq!(cache.remove("a"), Some(make_image(2, 1, 0x11)));
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.total_bytes(), 8);
    cache.clear();
    assert!(cache.is_empty());
    assert_eq!(cache.total_bytes(), 0);
}

#[test]
fn ram_lru_rejects_oversized_entry_without_evicting_existing() {
    let mut cache = LruPixelCache::new(8);
    assert!(cache.put("small", make_image(2, 1, 0xAA)));
    assert_eq!(cache.total_bytes(), 8);

    // 4x1 RGBA8 image is 16 bytes (> max_bytes 8).
    assert!(!cache.put("huge", make_image(4, 1, 0xBB)));
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.total_bytes(), 8);
    assert_eq!(cache.get("small"), Some(make_image(2, 1, 0xAA)));
    assert_eq!(cache.get("huge"), None);
}

#[test]
fn cache_through_decode_hits_ram_on_second_request() {
    let (mut pipeline, get_calls, _remove_calls, decode_calls, seen_bounds) =
        build_pipeline(2, 1, 64, 128, 64);
    pipeline.blob_store_mut().seed("poster:1", vec![10, 20]);

    let first = pipeline
        .get_or_decode("poster:1")
        .expect("first decode must succeed");
    assert_eq!(first.width, 2);
    assert_eq!(first.height, 1);
    assert_eq!(first.pixels_rgba8, vec![10, 11, 12, 0xFF, 20, 21, 22, 0xFF]);
    assert_eq!(get_calls.load(Ordering::SeqCst), 1);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 1);
    assert_eq!(*seen_bounds.lock().unwrap(), vec![(128, 64)]);
    assert_eq!(pipeline.ram_len(), 1);
    assert_eq!(pipeline.ram_bytes(), 8);

    // Second request must be served from RAM LRU without touching blob store or decoder.
    let second = pipeline
        .get_or_decode("poster:1")
        .expect("second read must hit RAM cache");
    assert_eq!(second, first);
    assert_eq!(get_calls.load(Ordering::SeqCst), 1);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn missing_blob_returns_not_found_without_calling_decoder() {
    let (mut pipeline, get_calls, _remove_calls, decode_calls, _seen_bounds) =
        build_pipeline(2, 1, 64, 64, 64);

    let err = pipeline
        .get_or_decode("poster:missing")
        .expect_err("missing blob must return AssetError::NotFound");
    assert_eq!(
        err,
        AssetError::NotFound {
            key: "poster:missing".to_string()
        }
    );
    assert_eq!(get_calls.load(Ordering::SeqCst), 1);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 0);
    assert_eq!(pipeline.ram_len(), 0);
    assert_eq!(pipeline.ram_bytes(), 0);
}

#[test]
fn pipeline_ram_eviction_causes_redecode_on_subsequent_access() {
    // Each 2x1 RGBA8 image is 8 bytes; budget of 16 bytes fits two entries.
    let (mut pipeline, get_calls, _remove_calls, decode_calls, _seen_bounds) =
        build_pipeline(2, 1, 16, 64, 64);
    pipeline.blob_store_mut().seed("k1", vec![1, 2]);
    pipeline.blob_store_mut().seed("k2", vec![3, 4]);
    pipeline.blob_store_mut().seed("k3", vec![5, 6]);

    let img1 = pipeline.get_or_decode("k1").unwrap();
    let _img2 = pipeline.get_or_decode("k2").unwrap();
    // Touch k1 so k2 becomes least-recently-used.
    assert_eq!(pipeline.get_or_decode("k1").unwrap(), img1);
    assert_eq!(get_calls.load(Ordering::SeqCst), 2);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 2);

    // Loading k3 evicts k2, keeping k1 and k3 resident.
    let _img3 = pipeline.get_or_decode("k3").unwrap();
    assert_eq!(pipeline.ram_len(), 2);
    assert_eq!(pipeline.ram_bytes(), 16);
    assert_eq!(get_calls.load(Ordering::SeqCst), 3);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 3);

    // k1 is still a RAM hit.
    assert_eq!(pipeline.get_or_decode("k1").unwrap(), img1);
    assert_eq!(get_calls.load(Ordering::SeqCst), 3);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 3);

    // k2 was evicted and must be fetched and decoded again.
    let _img2_again = pipeline.get_or_decode("k2").unwrap();
    assert_eq!(get_calls.load(Ordering::SeqCst), 4);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 4);
}

#[test]
fn decode_errors_propagate_and_do_not_populate_ram_cache() {
    let get_calls = Arc::new(AtomicUsize::new(0));
    let remove_calls = Arc::new(AtomicUsize::new(0));
    let decode_calls = Arc::new(AtomicUsize::new(0));
    let mut blobs = FakeBlobStore::new(Arc::clone(&get_calls), Arc::clone(&remove_calls));
    blobs.seed("bad", vec![0xDE, 0xAD]);

    let expected_err = ImageDecodeError::InvalidInput {
        reason: "corrupt header".to_string(),
    };
    let decoder = FakeDecoder::failing(expected_err.clone(), Arc::clone(&decode_calls));
    let mut pipeline = AssetPipeline::new(blobs, decoder, 64, 64, 64);

    let err = pipeline
        .get_or_decode("bad")
        .expect_err("decoder error must propagate");
    assert_eq!(err, AssetError::DecodeFailed(expected_err));
    assert_eq!(decode_calls.load(Ordering::SeqCst), 1);
    assert_eq!(pipeline.ram_len(), 0);
    assert_eq!(pipeline.ram_bytes(), 0);

    // Empty blob input propagates EmptyInput via decoder too.
    let (mut pipeline2, _g, _r, _d, _b) = build_pipeline(2, 1, 64, 64, 64);
    pipeline2.blob_store_mut().seed("empty", vec![]);
    assert_eq!(
        pipeline2.get_or_decode("empty"),
        Err(AssetError::DecodeFailed(ImageDecodeError::EmptyInput))
    );
    assert_eq!(pipeline2.ram_len(), 0);

    // Dimensions exceeding pipeline bounds propagate DimensionsOutOfBounds.
    let (mut pipeline3, _g, _r, _d, _b) = build_pipeline(200, 100, 64 * 1024, 64, 64);
    pipeline3.blob_store_mut().seed("too-big", vec![1, 2, 3]);
    assert_eq!(
        pipeline3.get_or_decode("too-big"),
        Err(AssetError::DecodeFailed(
            ImageDecodeError::DimensionsOutOfBounds {
                width: 200,
                height: 100,
                max_width: 64,
                max_height: 64,
            }
        ))
    );
    assert_eq!(pipeline3.ram_len(), 0);
}

#[test]
fn invalidate_ram_and_invalidate_remove_keys_cleanly() {
    let (mut pipeline, get_calls, remove_calls, decode_calls, _seen_bounds) =
        build_pipeline(2, 1, 64, 64, 64);
    pipeline.blob_store_mut().seed("a", vec![1, 2]);
    pipeline.blob_store_mut().seed("b", vec![3, 4]);

    let _ = pipeline.get_or_decode("a").unwrap();
    let img_b = pipeline.get_or_decode("b").unwrap();
    assert_eq!(pipeline.ram_len(), 2);
    assert_eq!(pipeline.ram_bytes(), 16);

    // Unknown key invalidation is a clean no-op returning false.
    assert!(!pipeline.invalidate_ram("unknown"));
    assert!(!pipeline.invalidate("unknown"));
    assert_eq!(pipeline.ram_len(), 2);

    // invalidate_ram drops only "a" from RAM; blob remains so next read re-decodes.
    assert!(pipeline.invalidate_ram("a"));
    assert!(!pipeline.invalidate_ram("a"));
    assert_eq!(pipeline.ram_len(), 1);
    assert_eq!(pipeline.ram_bytes(), 8);
    assert_eq!(pipeline.get_or_decode("b").unwrap(), img_b);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 2);

    let _ = pipeline.get_or_decode("a").unwrap();
    assert_eq!(get_calls.load(Ordering::SeqCst), 3);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 3);

    // invalidate drops "a" from BOTH RAM and blob store; "b" stays warm in RAM.
    let removes_before = remove_calls.load(Ordering::SeqCst);
    assert!(pipeline.invalidate("a"));
    assert!(remove_calls.load(Ordering::SeqCst) > removes_before);
    assert_eq!(pipeline.ram_len(), 1);
    assert_eq!(pipeline.ram_bytes(), 8);
    assert_eq!(
        pipeline.get_or_decode("a"),
        Err(AssetError::NotFound {
            key: "a".to_string()
        })
    );
    assert_eq!(pipeline.get_or_decode("b").unwrap(), img_b);
    assert_eq!(decode_calls.load(Ordering::SeqCst), 3);
}
