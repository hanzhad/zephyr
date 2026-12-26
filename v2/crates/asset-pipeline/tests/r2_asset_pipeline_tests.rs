//! Acceptance tests for Wave 1 slice R2 (`asset-pipeline`).
//!
//! Verifies `&self` `Send + Sync` contracts for:
//! - `AssetPixelReadPort` (L1 RAM LRU + L2 disk decode, `Ok(None)` on cache miss)
//! - `AssetLookupPort` & `AssetWritePort`
//! - `AssetManifestSink::register_url`
//! - `AssetControlPort::prefetch_assets` (non-blocking enqueue, bounded 4-worker pool)
//! - Host-allowlist blocking returning `Err(DataError::AllowlistBlocked { .. })`

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use asset_pipeline::{AssetFetcher, SharedAssetPipeline, PREFETCH_WORKERS};
use blob_cache::MemBlobCache;
use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant};
use contracts::data::{
    AssetControlPort, AssetLookupPort, AssetManifestSink, AssetPixelReadPort, AssetPrefetchReq,
    AssetWritePort, DataError,
};
use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};

#[derive(Clone)]
struct CountingDecoder {
    calls: Arc<AtomicUsize>,
    width: u32,
    height: u32,
}

impl CountingDecoder {
    fn new(width: u32, height: u32) -> Self {
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
            width,
            height,
        }
    }
}

impl ImageDecoderPort for CountingDecoder {
    fn decode_rgba8(
        &self,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
    ) -> Result<DecodedImage, ImageDecodeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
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
        let n = (self.width * self.height) as usize;
        let mut pixels = Vec::with_capacity(n * 4);
        for i in 0..n {
            let b = bytes[i % bytes.len()];
            pixels.extend_from_slice(&[b, b.wrapping_add(1), b.wrapping_add(2), 0xFF]);
        }
        Ok(DecodedImage {
            width: self.width,
            height: self.height,
            pixels_rgba8: pixels,
        })
    }
}

fn assert_all_ports<T>()
where
    T: AssetPixelReadPort
        + AssetControlPort
        + AssetManifestSink
        + AssetLookupPort
        + AssetWritePort
        + Send
        + Sync,
{
}

#[test]
fn shared_pipeline_implements_all_ports_send_sync_with_ref_self() {
    assert_all_ports::<SharedAssetPipeline<MemBlobCache, CountingDecoder>>();
    assert_eq!(PREFETCH_WORKERS, 4);

    let pipeline = Arc::new(SharedAssetPipeline::new(
        MemBlobCache::new(64 * 1024),
        CountingDecoder::new(2, 2),
        64 * 1024,
        128,
        128,
        vec!["cdn.example.com".to_string()],
        None,
    ));
    assert_eq!(pipeline.worker_count(), 4);

    let id = AssetId("movie-1".to_string());
    // Cache miss returns Ok(None) immediately with zero network I/O.
    assert_eq!(pipeline.lookup_asset(&id, AssetVariant::Poster), Ok(None));
    assert_eq!(
        pipeline.read_decoded_rgba(&id, AssetVariant::Poster),
        Ok(None)
    );

    // Register URL via AssetManifestSink.
    pipeline.register_url(&id, AssetVariant::Poster, "https://cdn.example.com/p1.png");
    assert_eq!(
        pipeline.registered_url(&id, AssetVariant::Poster).as_deref(),
        Some("https://cdn.example.com/p1.png")
    );

    // Write via AssetWritePort, read back via AssetLookupPort and AssetPixelReadPort across threads.
    pipeline
        .store_asset(&id, AssetVariant::Poster, Bytes::from_static(&[1, 2, 3, 4]))
        .expect("store_asset must succeed");
    assert_eq!(
        pipeline.lookup_asset(&id, AssetVariant::Poster),
        Ok(Some(Bytes::from_static(&[1, 2, 3, 4])))
    );

    let p_clone = Arc::clone(&pipeline);
    let id_clone = id.clone();
    let handle = thread::spawn(move || {
        p_clone
            .read_decoded_rgba(&id_clone, AssetVariant::Poster)
            .expect("read_decoded_rgba on worker thread")
            .expect("decoded image must exist")
    });
    let rgba = handle.join().expect("thread join");
    assert_eq!(rgba.width, 2);
    assert_eq!(rgba.height, 2);
    assert_eq!(rgba.pixels.len(), 2 * 2 * 4);
}

#[test]
fn l1_ram_hit_avoids_redecoding_on_subsequent_reads() {
    let decoder = CountingDecoder::new(4, 2);
    let calls = Arc::clone(&decoder.calls);
    let pipeline = SharedAssetPipeline::new(
        MemBlobCache::new(64 * 1024),
        decoder,
        64 * 1024,
        128,
        128,
        vec!["cdn.example.com".to_string()],
        None,
    );

    let id = AssetId("show-42".to_string());
    pipeline
        .store_asset(&id, AssetVariant::Thumb, Bytes::from_static(&[9, 8, 7]))
        .expect("store");

    let first = pipeline
        .read_decoded_rgba(&id, AssetVariant::Thumb)
        .expect("first read")
        .expect("present");
    let second = pipeline
        .read_decoded_rgba(&id, AssetVariant::Thumb)
        .expect("second read")
        .expect("present");

    assert_eq!(first, second);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Updating the stored blob invalidates stale L1 pixels.
    pipeline
        .store_asset(&id, AssetVariant::Thumb, Bytes::from_static(&[42, 43, 44]))
        .expect("overwrite");
    let third = pipeline
        .read_decoded_rgba(&id, AssetVariant::Thumb)
        .expect("third read")
        .expect("present");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(third.pixels[0], 42);
}

#[test]
fn host_allowlist_blocks_disallowed_hosts_and_schemes() {
    let fetch_called = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&fetch_called);
    let fetcher: AssetFetcher = Arc::new(move |_url| {
        flag.store(true, Ordering::SeqCst);
        Ok(Bytes::from_static(&[1, 2, 3]))
    });

    let pipeline = SharedAssetPipeline::new(
        MemBlobCache::new(64 * 1024),
        CountingDecoder::new(2, 2),
        64 * 1024,
        128,
        128,
        vec!["cdn.example.com".to_string()],
        Some(fetcher),
    );

    let blocked = [
        AssetPrefetchReq {
            id: AssetId("evil".to_string()),
            variant: AssetVariant::Backdrop,
            url: "https://evil.invalid/img.png".to_string(),
        },
    ];
    let err = pipeline
        .prefetch_assets(&blocked)
        .expect_err("disallowed host must be blocked");
    assert!(
        matches!(err, DataError::AllowlistBlocked { .. }),
        "expected AllowlistBlocked, got {err:?}"
    );

    let bad_scheme = [AssetPrefetchReq {
        id: AssetId("local".to_string()),
        variant: AssetVariant::Logo,
        url: "file:///etc/passwd".to_string(),
    }];
    let err2 = pipeline
        .prefetch_assets(&bad_scheme)
        .expect_err("non-http(s) scheme must be blocked");
    assert!(
        matches!(err2, DataError::AllowlistBlocked { .. }),
        "expected AllowlistBlocked, got {err2:?}"
    );

    assert!(!fetch_called.load(Ordering::SeqCst));
}

#[test]
fn prefetch_assets_enqueues_non_blocking_on_bounded_4_worker_pool() {
    let gate = Arc::new(Barrier::new(2));
    let fetched = Arc::new(Mutex::new(Vec::<String>::new()));

    let gate_worker = Arc::clone(&gate);
    let fetched_worker = Arc::clone(&fetched);
    let first_blocked = Arc::new(AtomicBool::new(false));
    let first_flag = Arc::clone(&first_blocked);

    let fetcher: AssetFetcher = Arc::new(move |url| {
        if !first_flag.swap(true, Ordering::SeqCst) {
            // Wait until the caller confirms prefetch_assets returned immediately.
            gate_worker.wait();
        }
        fetched_worker.lock().unwrap().push(url.to_string());
        Ok(Bytes::from_static(&[5, 6, 7, 8]))
    });

    let pipeline = SharedAssetPipeline::new(
        MemBlobCache::new(64 * 1024),
        CountingDecoder::new(2, 2),
        64 * 1024,
        128,
        128,
        vec!["cdn.example.com".to_string()],
        Some(fetcher),
    );

    let reqs = vec![
        AssetPrefetchReq {
            id: AssetId("item-1".to_string()),
            variant: AssetVariant::Poster,
            url: "https://cdn.example.com/1.png".to_string(),
        },
        AssetPrefetchReq {
            id: AssetId("item-2".to_string()),
            variant: AssetVariant::Poster,
            url: "https://cdn.example.com/2.png".to_string(),
        },
    ];

    let start = Instant::now();
    pipeline
        .prefetch_assets(&reqs)
        .expect("allowed prefetch enqueue must succeed");
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "prefetch_assets must return immediately without blocking on worker fetch"
    );

    // Release the worker barrier and wait for both assets to warm L1 + L2.
    gate.wait();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let a = pipeline
            .read_decoded_rgba(&AssetId("item-1".to_string()), AssetVariant::Poster)
            .expect("read item-1");
        let b = pipeline
            .read_decoded_rgba(&AssetId("item-2".to_string()), AssetVariant::Poster)
            .expect("read item-2");
        if a.is_some() && b.is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for background prefetch workers"
        );
        thread::sleep(Duration::from_millis(10));
    }

    assert_eq!(fetched.lock().unwrap().len(), 2);
}
