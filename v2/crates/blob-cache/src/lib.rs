//! In-memory byte-budgeted LRU blob cache and `BlobStorePort` trait.

use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::fmt;

/// Error returned by [`BlobStorePort::put`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlobCacheError {
    /// The blob exceeds the cache's configured maximum byte capacity.
    EntryTooLarge {
        entry_bytes: usize,
        max_bytes: usize,
    },
}

impl fmt::Display for BlobCacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EntryTooLarge {
                entry_bytes,
                max_bytes,
            } => write!(
                f,
                "blob entry of {entry_bytes} bytes exceeds cache capacity of {max_bytes} bytes"
            ),
        }
    }
}

impl Error for BlobCacheError {}

/// Port trait for keyed binary blob storage.
pub trait BlobStorePort {
    /// Returns the blob for `key` if present, updating recency when applicable.
    fn get(&mut self, key: &str) -> Option<Vec<u8>>;

    /// Stores `bytes` under `key`, evicting least-recently-used entries as needed.
    fn put(&mut self, key: &str, bytes: Vec<u8>) -> Result<(), BlobCacheError>;

    /// Removes and returns the blob for `key` if present.
    fn remove(&mut self, key: &str) -> Option<Vec<u8>>;

    /// Returns the total size in bytes of all stored blobs.
    fn total_bytes(&self) -> usize;
}

/// Pure-std in-memory LRU blob cache bounded by total stored byte size.
#[derive(Debug, Clone)]
pub struct MemBlobCache {
    max_bytes: usize,
    total_bytes: usize,
    entries: HashMap<String, Vec<u8>>,
    /// Keys ordered from least recently used (front) to most recently used (back).
    order: VecDeque<String>,
}

impl MemBlobCache {
    /// Creates an empty cache that retains at most `max_bytes` of blob data.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            total_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            if let Some(existing) = self.order.remove(pos) {
                self.order.push_back(existing);
            }
        }
    }
}

impl BlobStorePort for MemBlobCache {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        let value = self.entries.get(key)?.clone();
        self.touch(key);
        Some(value)
    }

    fn put(&mut self, key: &str, bytes: Vec<u8>) -> Result<(), BlobCacheError> {
        let entry_bytes = bytes.len();
        if entry_bytes > self.max_bytes {
            return Err(BlobCacheError::EntryTooLarge {
                entry_bytes,
                max_bytes: self.max_bytes,
            });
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
                self.total_bytes -= removed.len();
            }
        }

        let owned_key = key.to_owned();
        self.total_bytes += entry_bytes;
        self.entries.insert(owned_key.clone(), bytes);
        self.order.push_back(owned_key);
        Ok(())
    }

    fn remove(&mut self, key: &str) -> Option<Vec<u8>> {
        let removed = self.entries.remove(key)?;
        self.total_bytes -= removed.len();
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        Some(removed)
    }

    fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}
