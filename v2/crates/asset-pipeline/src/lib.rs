//! Asset pipeline combining a byte-budgeted RAM LRU pixel cache over `blob-cache` and `imgdec`.

use std::error::Error;
use std::fmt;

pub use blob_cache::{BlobCacheError, BlobStorePort};
pub use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};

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
        /// Keys ordered from least recently used (front) to most recently used (back).
        order: VecDeque<String>,
    }

    impl LruPixelCache {
        /// Creates an empty cache that retains at most `max_bytes` of decoded pixel data.
        pub fn new(max_bytes: usize) -> Self {
            Self {
                max_bytes,
                total_bytes: 0,
                entries: HashMap::new(),
                order: VecDeque::new(),
            }
        }

        /// Returns a cloned image for `key` if present, marking it most recently used.
        pub fn get(&mut self, key: &str) -> Option<DecodedImage> {
            let image = self.entries.get(key)?.clone();
            self.touch(key);
            Some(image)
        }

        /// Inserts `image` under `key`, evicting least-recently-used entries as needed.
        ///
        /// Returns `false` without evicting existing entries if `image.pixels_rgba8.len() > max_bytes`.
        pub fn put(&mut self, key: &str, image: DecodedImage) -> bool {
            let entry_bytes = image.pixels_rgba8.len();
            if entry_bytes > self.max_bytes {
                return false;
            }

            if self.entries.contains_key(key) {
                self.remove(key);
            }

            let budget_after_insert = self.max_bytes - entry_bytes;
            while self.total_bytes > budget_after_insert {
                let Some(oldest_key) = self.order.pop_front() else {
                    break;
                };
                if let Some(removed) = self.entries.remove(&oldest_key) {
                    self.total_bytes -= removed.pixels_rgba8.len();
                }
            }

            let owned_key = key.to_owned();
            self.total_bytes += entry_bytes;
            self.entries.insert(owned_key.clone(), image);
            self.order.push_back(owned_key);
            true
        }

        /// Removes and returns the cached image for `key` if present.
        pub fn remove(&mut self, key: &str) -> Option<DecodedImage> {
            let removed = self.entries.remove(key)?;
            self.total_bytes -= removed.pixels_rgba8.len();
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                self.order.remove(pos);
            }
            Some(removed)
        }

        /// Returns the number of cached images.
        pub fn len(&self) -> usize {
            self.entries.len()
        }

        /// Returns `true` if no images are cached.
        pub fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }

        /// Returns the total byte size of all cached RGBA8 pixel buffers.
        pub fn total_bytes(&self) -> usize {
            self.total_bytes
        }

        /// Returns the configured maximum byte budget.
        pub fn max_bytes(&self) -> usize {
            self.max_bytes
        }

        /// Removes all cached images and resets tracked byte usage to zero.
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
    /// No encoded blob was found for `key` in the underlying [`BlobStorePort`].
    NotFound { key: String },
    /// Decoding the blob via [`ImageDecoderPort`] failed.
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
    /// Creates a new pipeline with the given blob store, decoder, RAM budget, and dimension bounds.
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

    /// Returns the decoded image for `key` from RAM if warm, otherwise fetches and decodes it.
    pub fn get_or_decode(&mut self, key: &str) -> Result<DecodedImage, AssetError> {
        if let Some(image) = self.ram_cache.get(key) {
            return Ok(image);
        }

        let bytes = self
            .blob_store
            .get(key)
            .ok_or_else(|| AssetError::NotFound {
                key: key.to_owned(),
            })?;

        let decoded = self
            .decoder
            .decode_rgba8(&bytes, self.max_width, self.max_height)
            .map_err(AssetError::DecodeFailed)?;

        let _ = self.ram_cache.put(key, decoded.clone());
        Ok(decoded)
    }

    /// Evicts `key` from the RAM LRU cache only. Returns `true` if it was present.
    pub fn invalidate_ram(&mut self, key: &str) -> bool {
        self.ram_cache.remove(key).is_some()
    }

    /// Evicts `key` from both the RAM LRU cache and the underlying blob store.
    ///
    /// Returns `true` if `key` was present in either layer.
    pub fn invalidate(&mut self, key: &str) -> bool {
        let removed_ram = self.ram_cache.remove(key).is_some();
        let removed_blob = self.blob_store.remove(key).is_some();
        removed_ram || removed_blob
    }

    /// Returns the total byte size of images currently cached in RAM.
    pub fn ram_bytes(&self) -> usize {
        self.ram_cache.total_bytes()
    }

    /// Returns the number of images currently cached in RAM.
    pub fn ram_len(&self) -> usize {
        self.ram_cache.len()
    }

    /// Returns a shared reference to the underlying blob store.
    pub fn blob_store(&self) -> &B {
        &self.blob_store
    }

    /// Returns a mutable reference to the underlying blob store.
    pub fn blob_store_mut(&mut self) -> &mut B {
        &mut self.blob_store
    }
}