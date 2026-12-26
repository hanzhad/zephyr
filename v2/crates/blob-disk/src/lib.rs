//! Disk-backed, byte-budgeted LRU blob cache with atomic writes and path-traversal protection.

use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MANIFEST_FILE: &str = "manifest.bin";
const MANIFEST_MAGIC: &[u8; 4] = b"ZBD1";
const HEADER_BYTES: usize = 4 + 8 + 8;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Error returned by [`DiskBlobCache`] operations.
#[derive(Debug)]
pub enum DiskBlobError {
    /// The provided key is empty or contains disallowed path characters or segments.
    InvalidKey { key: String },
    /// The blob exceeds the cache's configured maximum byte capacity.
    EntryTooLarge {
        entry_bytes: usize,
        max_bytes: usize,
    },
    /// An underlying filesystem operation failed.
    Io(io::Error),
    /// The persisted manifest file is malformed or unreadable.
    CorruptManifest(String),
}

impl fmt::Display for DiskBlobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKey { key } => write!(f, "invalid blob cache key: {key:?}"),
            Self::EntryTooLarge {
                entry_bytes,
                max_bytes,
            } => write!(
                f,
                "blob entry of {entry_bytes} bytes exceeds cache capacity of {max_bytes} bytes"
            ),
            Self::Io(err) => write!(f, "disk blob cache I/O error: {err}"),
            Self::CorruptManifest(msg) => write!(f, "corrupt blob cache manifest: {msg}"),
        }
    }
}

impl Error for DiskBlobError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for DiskBlobError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Debug, Clone, Copy)]
struct EntryMeta {
    id: u64,
    size: usize,
}

/// Persistent, disk-backed LRU blob cache bounded by total stored byte size.
#[derive(Debug)]
pub struct DiskBlobCache {
    dir: PathBuf,
    max_bytes: usize,
    total_bytes: usize,
    next_id: u64,
    entries: HashMap<String, EntryMeta>,
    /// Keys ordered from least recently used (front) to most recently used (back).
    order: VecDeque<String>,
}

impl DiskBlobCache {
    /// Opens or creates a disk blob cache stored in `dir` bounded by `max_bytes`.
    pub fn open(dir: impl AsRef<Path>, max_bytes: usize) -> Result<Self, DiskBlobError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;

        let mut cache = Self {
            dir,
            max_bytes,
            total_bytes: 0,
            next_id: 1,
            entries: HashMap::new(),
            order: VecDeque::new(),
        };

        cache.cleanup_temp_files();
        cache.load_manifest()?;

        let mut dirty = false;
        let mut evicted_ids = Vec::new();
        while cache.total_bytes > cache.max_bytes {
            let Some(oldest_key) = cache.order.pop_front() else {
                break;
            };
            if let Some(meta) = cache.entries.remove(&oldest_key) {
                cache.total_bytes -= meta.size;
                evicted_ids.push(meta.id);
                dirty = true;
            }
        }
        if dirty {
            cache.persist_manifest()?;
            for id in evicted_ids {
                remove_file_if_exists(&cache.blob_path(id));
            }
        }

        Ok(cache)
    }

    /// Returns the blob for `key` if present, updating its recency in the cache.
    pub fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        if validate_key(key).is_err() {
            return None;
        }
        let meta = *self.entries.get(key)?;
        let bytes = fs::read(self.blob_path(meta.id)).ok()?;
        self.touch(key);
        let _ = self.persist_manifest();
        Some(bytes)
    }

    /// Stores `bytes` under `key` atomically, evicting least-recently-used entries as needed.
    pub fn put(&mut self, key: &str, bytes: Vec<u8>) -> Result<(), DiskBlobError> {
        validate_key(key)?;
        let entry_bytes = bytes.len();
        if entry_bytes > self.max_bytes {
            return Err(DiskBlobError::EntryTooLarge {
                entry_bytes,
                max_bytes: self.max_bytes,
            });
        }

        let prev_next_id = self.next_id;
        let new_id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let new_path = self.blob_path(new_id);
        if let Err(err) = atomic_write(&self.dir, &new_path, &bytes) {
            self.next_id = prev_next_id;
            return Err(err.into());
        }

        let prev_pos = self.order.iter().position(|k| k == key);
        let prev_meta = if let Some(pos) = prev_pos {
            self.order.remove(pos);
            self.entries.remove(key).map(|meta| {
                self.total_bytes -= meta.size;
                meta
            })
        } else {
            None
        };

        let budget_after_insert = self.max_bytes - entry_bytes;
        let mut evicted: Vec<(String, EntryMeta)> = Vec::new();
        while self.total_bytes > budget_after_insert {
            let Some(oldest_key) = self.order.pop_front() else {
                break;
            };
            if let Some(meta) = self.entries.remove(&oldest_key) {
                self.total_bytes -= meta.size;
                evicted.push((oldest_key, meta));
            }
        }

        let owned_key = key.to_owned();
        self.entries.insert(
            owned_key.clone(),
            EntryMeta {
                id: new_id,
                size: entry_bytes,
            },
        );
        self.order.push_back(owned_key);
        self.total_bytes += entry_bytes;

        if let Err(err) = self.persist_manifest() {
            // Roll back in-memory state and remove the staged blob file.
            self.order.pop_back();
            self.entries.remove(key);
            self.total_bytes -= entry_bytes;
            for (evicted_key, meta) in evicted.into_iter().rev() {
                self.total_bytes += meta.size;
                self.entries.insert(evicted_key.clone(), meta);
                self.order.push_front(evicted_key);
            }
            if let (Some(pos), Some(meta)) = (prev_pos, prev_meta) {
                let insert_at = pos.min(self.order.len());
                self.order.insert(insert_at, key.to_owned());
                self.entries.insert(key.to_owned(), meta);
                self.total_bytes += meta.size;
            }
            self.next_id = prev_next_id;
            remove_file_if_exists(&new_path);
            return Err(err);
        }

        if let Some(meta) = prev_meta {
            remove_file_if_exists(&self.blob_path(meta.id));
        }
        for (_, meta) in evicted {
            remove_file_if_exists(&self.blob_path(meta.id));
        }

        Ok(())
    }

    /// Removes and returns the blob for `key` if present.
    pub fn remove(&mut self, key: &str) -> Option<Vec<u8>> {
        if validate_key(key).is_err() {
            return None;
        }
        let meta = self.entries.remove(key)?;
        self.total_bytes -= meta.size;
        let prev_pos = self.order.iter().position(|k| k == key);
        if let Some(pos) = prev_pos {
            self.order.remove(pos);
        }

        let path = self.blob_path(meta.id);
        let data = fs::read(&path).ok();
        let _ = self.persist_manifest();
        remove_file_if_exists(&path);
        data
    }

    /// Returns `true` if `key` is currently stored in the cache.
    pub fn contains(&self, key: &str) -> bool {
        validate_key(key).is_ok() && self.entries.contains_key(key)
    }

    /// Returns the total size in bytes of all stored blobs.
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    fn blob_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("blob_{id:016x}"))
    }

    fn manifest_path(&self) -> PathBuf {
        self.dir.join(MANIFEST_FILE)
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            if let Some(existing) = self.order.remove(pos) {
                self.order.push_back(existing);
            }
        }
    }

    fn cleanup_temp_files(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.ends_with(".tmp") || name.ends_with(".part") || name.contains(".tmp.") {
                let _ = fs::remove_file(path);
            }
        }
    }

    fn load_manifest(&mut self) -> Result<(), DiskBlobError> {
        let path = self.manifest_path();
        if !path.exists() {
            return Ok(());
        }
        let data = fs::read(&path)?;
        if data.len() < HEADER_BYTES || &data[..4] != MANIFEST_MAGIC {
            return Err(DiskBlobError::CorruptManifest(
                "invalid manifest header".to_owned(),
            ));
        }

        let next_id = read_u64(&data, 4)?;
        let count = read_u64(&data, 12)?;
        let mut cursor = HEADER_BYTES;
        let mut max_seen_id = 0u64;
        let mut needs_persist = false;

        for _ in 0..count {
            let id = read_u64(&data, cursor)?;
            cursor += 8;
            let size_u64 = read_u64(&data, cursor)?;
            cursor += 8;
            let key_len_u64 = read_u64(&data, cursor)?;
            cursor += 8;

            let key_len = usize::try_from(key_len_u64)
                .map_err(|_| DiskBlobError::CorruptManifest("key length overflow".to_owned()))?;
            let end = cursor
                .checked_add(key_len)
                .ok_or_else(|| DiskBlobError::CorruptManifest("entry bounds overflow".to_owned()))?;
            if end > data.len() {
                return Err(DiskBlobError::CorruptManifest(
                    "truncated manifest entry".to_owned(),
                ));
            }

            let key = std::str::from_utf8(&data[cursor..end])
                .map_err(|_| DiskBlobError::CorruptManifest("non-utf8 key".to_owned()))?
                .to_owned();
            cursor = end;
            validate_key(&key)?;

            max_seen_id = max_seen_id.max(id);
            let blob_path = self.blob_path(id);
            if let Ok(meta) = fs::metadata(&blob_path) {
                let actual_size = usize::try_from(meta.len()).map_err(|_| {
                    DiskBlobError::CorruptManifest("blob size overflow".to_owned())
                })?;
                if u64::try_from(actual_size).ok() != Some(size_u64) {
                    needs_persist = true;
                }
                if let Some(old) = self.entries.insert(
                    key.clone(),
                    EntryMeta {
                        id,
                        size: actual_size,
                    },
                ) {
                    self.total_bytes -= old.size;
                    if let Some(pos) = self.order.iter().position(|k| k == &key) {
                        self.order.remove(pos);
                    }
                    needs_persist = true;
                }
                self.order.push_back(key);
                self.total_bytes += actual_size;
            } else {
                needs_persist = true;
            }
        }

        if cursor != data.len() {
            return Err(DiskBlobError::CorruptManifest(
                "unexpected trailing bytes in manifest".to_owned(),
            ));
        }

        self.next_id = next_id.max(max_seen_id.saturating_add(1)).max(1);
        if needs_persist {
            self.persist_manifest()?;
        }
        Ok(())
    }

    fn persist_manifest(&self) -> Result<(), DiskBlobError> {
        let mut buf = Vec::with_capacity(HEADER_BYTES + self.order.len() * 32);
        buf.extend_from_slice(MANIFEST_MAGIC);
        buf.extend_from_slice(&self.next_id.to_le_bytes());
        buf.extend_from_slice(&(self.order.len() as u64).to_le_bytes());

        for key in &self.order {
            if let Some(meta) = self.entries.get(key) {
                let key_bytes = key.as_bytes();
                buf.extend_from_slice(&meta.id.to_le_bytes());
                buf.extend_from_slice(&(meta.size as u64).to_le_bytes());
                buf.extend_from_slice(&(key_bytes.len() as u64).to_le_bytes());
                buf.extend_from_slice(key_bytes);
            }
        }

        atomic_write(&self.dir, &self.manifest_path(), &buf)?;
        Ok(())
    }
}

fn validate_key(key: &str) -> Result<(), DiskBlobError> {
    if key.is_empty()
        || key == "."
        || key == ".."
        || key.contains('/')
        || key.contains('\\')
        || key.contains('\0')
    {
        return Err(DiskBlobError::InvalidKey {
            key: key.to_owned(),
        });
    }
    let mut components = Path::new(key).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(DiskBlobError::InvalidKey {
            key: key.to_owned(),
        }),
    }
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64, DiskBlobError> {
    let end = offset
        .checked_add(8)
        .ok_or_else(|| DiskBlobError::CorruptManifest("integer offset overflow".to_owned()))?;
    let slice = data
        .get(offset..end)
        .ok_or_else(|| DiskBlobError::CorruptManifest("truncated manifest integer".to_owned()))?;
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(slice);
    Ok(u64::from_le_bytes(bytes))
}

fn atomic_write(dir: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_path = dir.join(format!(".staging.tmp.{pid}.{seq}"));

    let write_result = (|| -> io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

fn remove_file_if_exists(path: &Path) {
    let _ = fs::remove_file(path);
}
