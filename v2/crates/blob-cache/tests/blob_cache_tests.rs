//! Acceptance tests for `blob-cache` (`BlobStorePort` and `MemBlobCache`).
//!
//! Expected public API in `blob_cache`:
//! ```text
//! pub trait BlobStorePort {
//!     fn get(&mut self, key: &str) -> Option<Vec<u8>>;
//!     fn put(&mut self, key: &str, bytes: Vec<u8>) -> Result<(), BlobCacheError>;
//!     fn remove(&mut self, key: &str) -> Option<Vec<u8>>;
//!     fn total_bytes(&self) -> usize;
//! }
//!
//! impl MemBlobCache {
//!     pub fn new(max_bytes: usize) -> Self;
//! }
//! impl BlobStorePort for MemBlobCache { ... }
//! ```

use blob_cache::{BlobStorePort, MemBlobCache};

fn exercise_port_contract<S: BlobStorePort>(store: &mut S) {
    assert_eq!(store.total_bytes(), 0);
    assert_eq!(store.get("missing"), None);

    assert!(store.put("a", vec![1, 2, 3]).is_ok());
    assert_eq!(store.total_bytes(), 3);
    assert_eq!(store.get("a"), Some(vec![1, 2, 3]));

    assert!(store.put("b", vec![4, 5]).is_ok());
    assert_eq!(store.total_bytes(), 5);

    assert_eq!(store.remove("a"), Some(vec![1, 2, 3]));
    assert_eq!(store.total_bytes(), 2);
    assert_eq!(store.get("a"), None);

    assert_eq!(store.remove("a"), None);
    assert_eq!(store.total_bytes(), 2);
}

#[test]
fn put_get_remove_and_total_bytes_via_trait() {
    let mut cache = MemBlobCache::new(64);
    exercise_port_contract(&mut cache);
}

#[test]
fn lru_evicts_least_recently_used_when_exceeding_max_bytes() {
    let mut cache = MemBlobCache::new(10);

    assert!(cache.put("a", vec![1; 4]).is_ok());
    assert!(cache.put("b", vec![2; 4]).is_ok());
    assert_eq!(cache.total_bytes(), 8);

    // Adding 4 bytes brings total to 12 (> 10), so "a" (LRU) must be evicted.
    assert!(cache.put("c", vec![3; 4]).is_ok());
    assert_eq!(cache.total_bytes(), 8);
    assert_eq!(cache.get("a"), None);
    assert_eq!(cache.get("b"), Some(vec![2; 4]));
    assert_eq!(cache.get("c"), Some(vec![3; 4]));
}

#[test]
fn get_updates_recency_so_accessed_entry_survives_eviction() {
    let mut cache = MemBlobCache::new(10);

    assert!(cache.put("a", vec![1; 4]).is_ok());
    assert!(cache.put("b", vec![2; 4]).is_ok());

    // Accessing "a" marks it as most recently used; "b" becomes LRU.
    assert_eq!(cache.get("a"), Some(vec![1; 4]));

    assert!(cache.put("c", vec![3; 4]).is_ok());
    assert_eq!(cache.total_bytes(), 8);
    assert_eq!(cache.get("b"), None);
    assert_eq!(cache.get("a"), Some(vec![1; 4]));
    assert_eq!(cache.get("c"), Some(vec![3; 4]));
}

#[test]
fn evicts_multiple_entries_to_fit_larger_value() {
    let mut cache = MemBlobCache::new(10);

    assert!(cache.put("a", vec![1; 3]).is_ok());
    assert!(cache.put("b", vec![2; 3]).is_ok());
    assert!(cache.put("c", vec![3; 3]).is_ok());
    assert_eq!(cache.total_bytes(), 9);

    // Inserting 7 bytes requires evicting both "a" and "b" so total is 10.
    assert!(cache.put("d", vec![4; 7]).is_ok());
    assert_eq!(cache.total_bytes(), 10);
    assert_eq!(cache.get("a"), None);
    assert_eq!(cache.get("b"), None);
    assert_eq!(cache.get("c"), Some(vec![3; 3]));
    assert_eq!(cache.get("d"), Some(vec![4; 7]));
}

#[test]
fn rejects_single_entry_larger_than_max_bytes_without_evicting_existing() {
    let mut cache = MemBlobCache::new(8);

    assert!(cache.put("a", vec![1; 4]).is_ok());
    assert_eq!(cache.total_bytes(), 4);

    assert!(cache.put("huge", vec![9; 9]).is_err());
    assert_eq!(cache.total_bytes(), 4);
    assert_eq!(cache.get("huge"), None);
    assert_eq!(cache.get("a"), Some(vec![1; 4]));
}

#[test]
fn overwrite_existing_key_updates_value_total_bytes_and_recency() {
    let mut cache = MemBlobCache::new(8);

    assert!(cache.put("a", vec![1; 4]).is_ok());
    assert!(cache.put("b", vec![2; 4]).is_ok());
    assert_eq!(cache.total_bytes(), 8);

    // Overwriting "a" shrinks it to 3 bytes and marks it most recently used.
    assert!(cache.put("a", vec![7; 3]).is_ok());
    assert_eq!(cache.total_bytes(), 7);

    // Inserting 5 bytes exceeds 8 (7 + 5 = 12), so "b" (LRU) is evicted.
    assert!(cache.put("c", vec![3; 5]).is_ok());
    assert_eq!(cache.total_bytes(), 8);
    assert_eq!(cache.get("b"), None);
    assert_eq!(cache.get("a"), Some(vec![7; 3]));
    assert_eq!(cache.get("c"), Some(vec![3; 5]));
}

#[test]
fn zero_capacity_cache_rejects_non_empty_entry_and_stays_empty() {
    let mut cache = MemBlobCache::new(0);

    assert!(cache.put("a", vec![1]).is_err());
    assert_eq!(cache.total_bytes(), 0);
    assert_eq!(cache.get("a"), None);
}

#[test]
fn remove_frees_budget_preventing_eviction() {
    let mut cache = MemBlobCache::new(8);

    assert!(cache.put("a", vec![1; 4]).is_ok());
    assert!(cache.put("b", vec![2; 4]).is_ok());
    assert_eq!(cache.remove("a"), Some(vec![1; 4]));
    assert_eq!(cache.total_bytes(), 4);

    assert!(cache.put("c", vec![3; 4]).is_ok());
    assert_eq!(cache.total_bytes(), 8);
    assert_eq!(cache.get("b"), Some(vec![2; 4]));
    assert_eq!(cache.get("c"), Some(vec![3; 4]));
}
