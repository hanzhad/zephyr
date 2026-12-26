//! Acceptance tests for `blob-disk` (`DiskBlobCache`).
//!
//! Expected public API in `blob_disk`:
//! ```text
//! impl DiskBlobCache {
//!     pub fn open(dir: impl AsRef<Path>, max_bytes: usize) -> Result<Self, DiskBlobError>;
//!     pub fn get(&mut self, key: &str) -> Option<Vec<u8>>;
//!     pub fn put(&mut self, key: &str, bytes: Vec<u8>) -> Result<(), DiskBlobError>;
//!     pub fn remove(&mut self, key: &str) -> Option<Vec<u8>>;
//!     pub fn contains(&self, key: &str) -> bool;
//!     pub fn total_bytes(&self) -> usize;
//! }
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use blob_disk::DiskBlobCache;

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("zephyr_blob_disk_{label}_{pid}_{id}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn has_temp_artifacts(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if has_temp_artifacts(&path) {
                return true;
            }
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".tmp") || name.ends_with(".part") || name.contains(".tmp.") {
            return true;
        }
    }
    false
}

#[test]
fn put_get_contains_remove_and_total_bytes() {
    let dir = TempDir::new("crud");
    let mut cache = DiskBlobCache::open(&dir.path, 64).expect("open cache");

    assert_eq!(cache.total_bytes(), 0);
    assert!(!cache.contains("missing"));
    assert_eq!(cache.get("missing"), None);

    assert!(cache.put("alpha", vec![1, 2, 3]).is_ok());
    assert!(cache.contains("alpha"));
    assert_eq!(cache.total_bytes(), 3);
    assert_eq!(cache.get("alpha"), Some(vec![1, 2, 3]));

    assert!(cache.put("beta", vec![4, 5]).is_ok());
    assert!(cache.contains("beta"));
    assert_eq!(cache.total_bytes(), 5);

    assert_eq!(cache.remove("alpha"), Some(vec![1, 2, 3]));
    assert!(!cache.contains("alpha"));
    assert_eq!(cache.get("alpha"), None);
    assert_eq!(cache.total_bytes(), 2);

    assert_eq!(cache.remove("alpha"), None);
    assert_eq!(cache.total_bytes(), 2);
}

#[test]
fn rejects_path_traversal_keys() {
    let parent = TempDir::new("traversal_parent");
    let cache_dir = parent.path.join("cache");
    let mut cache = DiskBlobCache::open(&cache_dir, 128).expect("open cache");

    let bad_keys = [
        "../escape",
        "nested/../../escape",
        "/etc/passwd",
        "..",
        "a\\..\\b",
        "",
    ];

    for key in bad_keys {
        assert!(
            cache.put(key, b"payload".to_vec()).is_err(),
            "expected path-traversal or invalid key {key:?} to be rejected"
        );
        assert!(!cache.contains(key));
        assert_eq!(cache.get(key), None);
    }

    assert_eq!(cache.total_bytes(), 0);
    assert!(
        !parent.path.join("escape").exists(),
        "must not write outside cache directory"
    );
}

#[test]
fn persists_entries_across_reopen() {
    let dir = TempDir::new("persist");

    {
        let mut cache = DiskBlobCache::open(&dir.path, 64).expect("open cache");
        assert!(cache.put("k1", vec![10, 20, 30]).is_ok());
        assert!(cache.put("k2", vec![40, 50]).is_ok());
        assert!(cache.put("k3", vec![60]).is_ok());
        assert_eq!(cache.remove("k2"), Some(vec![40, 50]));
        assert_eq!(cache.total_bytes(), 4);
    }

    let mut reopened = DiskBlobCache::open(&dir.path, 64).expect("reopen cache");
    assert_eq!(reopened.total_bytes(), 4);
    assert!(reopened.contains("k1"));
    assert_eq!(reopened.get("k1"), Some(vec![10, 20, 30]));
    assert!(!reopened.contains("k2"));
    assert_eq!(reopened.get("k2"), None);
    assert!(reopened.contains("k3"));
    assert_eq!(reopened.get("k3"), Some(vec![60]));
}

#[test]
fn enforces_max_bytes_eviction_and_persists_eviction() {
    let dir = TempDir::new("evict");

    {
        let mut cache = DiskBlobCache::open(&dir.path, 10).expect("open cache");
        assert!(cache.put("a", vec![1; 4]).is_ok());
        assert!(cache.put("b", vec![2; 4]).is_ok());
        assert_eq!(cache.total_bytes(), 8);

        // Adding 4 bytes brings total to 12 (> 10), so "a" must be evicted.
        assert!(cache.put("c", vec![3; 4]).is_ok());
        assert!(cache.total_bytes() <= 10);
        assert_eq!(cache.total_bytes(), 8);
        assert!(!cache.contains("a"));
        assert_eq!(cache.get("a"), None);
        assert!(cache.contains("b"));
        assert_eq!(cache.get("b"), Some(vec![2; 4]));
        assert!(cache.contains("c"));
        assert_eq!(cache.get("c"), Some(vec![3; 4]));
    }

    let mut reopened = DiskBlobCache::open(&dir.path, 10).expect("reopen cache");
    assert!(reopened.total_bytes() <= 10);
    assert!(!reopened.contains("a"));
    assert_eq!(reopened.get("b"), Some(vec![2; 4]));
    assert_eq!(reopened.get("c"), Some(vec![3; 4]));
}

#[test]
fn rejects_entry_larger_than_max_bytes_without_evicting_existing() {
    let dir = TempDir::new("oversized");
    let mut cache = DiskBlobCache::open(&dir.path, 8).expect("open cache");

    assert!(cache.put("keep", vec![1; 4]).is_ok());
    assert_eq!(cache.total_bytes(), 4);

    assert!(cache.put("huge", vec![9; 9]).is_err());
    assert_eq!(cache.total_bytes(), 4);
    assert!(!cache.contains("huge"));
    assert_eq!(cache.get("huge"), None);
    assert!(cache.contains("keep"));
    assert_eq!(cache.get("keep"), Some(vec![1; 4]));
}

#[test]
fn overwrite_existing_key_updates_value_and_total_bytes() {
    let dir = TempDir::new("overwrite");

    {
        let mut cache = DiskBlobCache::open(&dir.path, 12).expect("open cache");
        assert!(cache.put("item", vec![1; 6]).is_ok());
        assert_eq!(cache.total_bytes(), 6);

        assert!(cache.put("item", vec![7; 3]).is_ok());
        assert_eq!(cache.total_bytes(), 3);
        assert_eq!(cache.get("item"), Some(vec![7; 3]));
    }

    let mut reopened = DiskBlobCache::open(&dir.path, 12).expect("reopen cache");
    assert_eq!(reopened.total_bytes(), 3);
    assert_eq!(reopened.get("item"), Some(vec![7; 3]));
}

#[test]
fn zero_capacity_rejects_non_empty_entry() {
    let dir = TempDir::new("zero_cap");
    let mut cache = DiskBlobCache::open(&dir.path, 0).expect("open cache");

    assert!(cache.put("a", vec![1]).is_err());
    assert_eq!(cache.total_bytes(), 0);
    assert!(!cache.contains("a"));
}

#[test]
fn no_leftover_temp_files_after_put() {
    let dir = TempDir::new("atomic");
    let mut cache = DiskBlobCache::open(&dir.path, 64).expect("open cache");

    assert!(cache.put("poster", vec![42; 16]).is_ok());
    assert!(cache.put("poster", vec![43; 12]).is_ok());
    assert!(
        !has_temp_artifacts(&dir.path),
        "cache directory must not leave temporary staging files after put"
    );
}
