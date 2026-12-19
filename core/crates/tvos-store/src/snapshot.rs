use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use tvos_protocol::{ChannelSummary, EpgProgram, contains_secret_pattern, guard_no_secrets};

use crate::error::StoreError;

const SNAPSHOT_MAGIC: &[u8; 8] = b"TVOSCAT1";
const SNAPSHOT_VERSION: u32 = 1;
const ZSTD_LEVEL: i32 = 1;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSnapshot {
    pub version: u32,
    pub created_at_ms: i64,
    pub channels: Vec<ChannelSummary>,
    pub epg_slices: BTreeMap<String, Vec<EpgProgram>>,
    pub logos: BTreeMap<String, Vec<u8>>,
}

impl CatalogSnapshot {
    pub fn validate_no_secrets(&self) -> Result<(), StoreError> {
        let ch_val = serde_json::to_value(&self.channels)?;
        guard_no_secrets(&ch_val, "snapshot.channels")?;
        let epg_val = serde_json::to_value(&self.epg_slices)?;
        guard_no_secrets(&epg_val, "snapshot.epg_slices")?;
        for key in self.logos.keys() {
            if contains_secret_pattern(key) {
                return Err(StoreError::SecretRefused(tvos_protocol::SecretRefused {
                    field: "snapshot.logos".to_owned(),
                }));
            }
        }
        Ok(())
    }

    pub fn encode_zstd(&self) -> Result<Vec<u8>, StoreError> {
        self.validate_no_secrets()?;
        let raw = self.encode_binary()?;
        zstd::stream::encode_all(raw.as_slice(), ZSTD_LEVEL).map_err(StoreError::Io)
    }

    pub fn decode_zstd(compressed: &[u8]) -> Result<Self, StoreError> {
        let raw = zstd::stream::decode_all(compressed).map_err(StoreError::Io)?;
        Self::decode_binary(&raw)
    }

    fn encode_binary(&self) -> Result<Vec<u8>, StoreError> {
        let estimated_epg: usize = self.epg_slices.values().map(Vec::len).sum();
        let estimated_logos: usize = self.logos.values().map(Vec::len).sum();
        let mut buf = Vec::with_capacity(
            64 + self.channels.len() * 64 + estimated_epg * 72 + estimated_logos,
        );

        buf.extend_from_slice(SNAPSHOT_MAGIC);
        write_u32(&mut buf, self.version);
        write_i64(&mut buf, self.created_at_ms);

        write_u32(&mut buf, self.channels.len() as u32);
        for ch in &self.channels {
            write_str(&mut buf, &ch.id)?;
            write_u32(&mut buf, ch.number);
            write_str(&mut buf, &ch.title)?;
            write_str(&mut buf, &ch.logo_uri)?;
            write_u32(&mut buf, ch.archive_hours);
            match &ch.categories {
                Some(cats) => {
                    buf.push(1);
                    write_u32(&mut buf, cats.len() as u32);
                    for c in cats {
                        write_str(&mut buf, c)?;
                    }
                }
                None => buf.push(0),
            }
            match ch.favourite {
                Some(true) => buf.push(2),
                Some(false) => buf.push(1),
                None => buf.push(0),
            }
        }

        write_u32(&mut buf, self.epg_slices.len() as u32);
        for (cid, progs) in &self.epg_slices {
            write_str(&mut buf, cid)?;
            write_u32(&mut buf, progs.len() as u32);
            for p in progs {
                write_str(&mut buf, &p.id)?;
                write_str(&mut buf, &p.channel_id)?;
                write_str(&mut buf, &p.title)?;
                write_opt_str(&mut buf, p.subtitle.as_deref())?;
                write_i64(&mut buf, p.start_ms);
                write_i64(&mut buf, p.end_ms);
                write_opt_str(&mut buf, p.poster_uri.as_deref())?;
                match p.can_archive {
                    Some(true) => buf.push(2),
                    Some(false) => buf.push(1),
                    None => buf.push(0),
                }
            }
        }

        write_u32(&mut buf, self.logos.len() as u32);
        for (key, webp) in &self.logos {
            write_str(&mut buf, key)?;
            write_bytes(&mut buf, webp)?;
        }

        Ok(buf)
    }

    fn decode_binary(raw: &[u8]) -> Result<Self, StoreError> {
        let mut cursor = BinReader::new(raw);
        let magic = cursor.read_exact(8)?;
        if magic != SNAPSHOT_MAGIC {
            return Err(StoreError::CorruptData(
                "invalid catalog snapshot magic".to_owned(),
            ));
        }
        let version = cursor.read_u32()?;
        if version != SNAPSHOT_VERSION {
            return Err(StoreError::CorruptData(format!(
                "unsupported snapshot version {version}"
            )));
        }
        let created_at_ms = cursor.read_i64()?;

        let ch_count = cursor.read_u32()? as usize;
        let mut channels = Vec::with_capacity(ch_count.min(16_384));
        for _ in 0..ch_count {
            let id = cursor.read_str()?;
            let number = cursor.read_u32()?;
            let title = cursor.read_str()?;
            let logo_uri = cursor.read_str()?;
            let archive_hours = cursor.read_u32()?;
            let categories = match cursor.read_u8()? {
                0 => None,
                1 => {
                    let n = cursor.read_u32()? as usize;
                    let mut cats = Vec::with_capacity(n.min(256));
                    for _ in 0..n {
                        cats.push(cursor.read_str()?);
                    }
                    Some(cats)
                }
                other => {
                    return Err(StoreError::CorruptData(format!(
                        "invalid categories tag {other}"
                    )));
                }
            };
            let favourite = match cursor.read_u8()? {
                0 => None,
                1 => Some(false),
                2 => Some(true),
                other => {
                    return Err(StoreError::CorruptData(format!(
                        "invalid favourite tag {other}"
                    )));
                }
            };
            channels.push(ChannelSummary {
                id,
                number,
                title,
                logo_uri,
                archive_hours,
                categories,
                favourite,
            });
        }

        let epg_ch_count = cursor.read_u32()? as usize;
        let mut epg_slices = BTreeMap::new();
        for _ in 0..epg_ch_count {
            let cid = cursor.read_str()?;
            let p_count = cursor.read_u32()? as usize;
            let mut progs = Vec::with_capacity(p_count.min(65_536));
            for _ in 0..p_count {
                let id = cursor.read_str()?;
                let channel_id = cursor.read_str()?;
                let title = cursor.read_str()?;
                let subtitle = cursor.read_opt_str()?;
                let start_ms = cursor.read_i64()?;
                let end_ms = cursor.read_i64()?;
                let poster_uri = cursor.read_opt_str()?;
                let can_archive = match cursor.read_u8()? {
                    0 => None,
                    1 => Some(false),
                    2 => Some(true),
                    other => {
                        return Err(StoreError::CorruptData(format!(
                            "invalid can_archive tag {other}"
                        )));
                    }
                };
                progs.push(EpgProgram {
                    id,
                    channel_id,
                    title,
                    subtitle,
                    start_ms,
                    end_ms,
                    poster_uri,
                    can_archive,
                });
            }
            epg_slices.insert(cid, progs);
        }

        let logo_count = cursor.read_u32()? as usize;
        let mut logos = BTreeMap::new();
        for _ in 0..logo_count {
            let key = cursor.read_str()?;
            let bytes = cursor.read_bytes()?;
            logos.insert(key, bytes);
        }

        if !cursor.is_empty() {
            return Err(StoreError::CorruptData(
                "trailing bytes after catalog snapshot".to_owned(),
            ));
        }

        Ok(Self {
            version,
            created_at_ms,
            channels,
            epg_slices,
            logos,
        })
    }
}

/// Atomically save a `catalog.zst` snapshot (`temp file + fsync + rename`).
pub fn save_catalog_snapshot_file(
    path: &Path,
    snapshot: &CatalogSnapshot,
) -> Result<usize, StoreError> {
    let compressed = snapshot.encode_zstd()?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".catalog.zst.tmp.{}.{seq}", std::process::id());
    let tmp_path: PathBuf = parent.join(tmp_name);

    let write_res = (|| -> Result<(), StoreError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(&compressed)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp_path, path)?;
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();

    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_res?;
    Ok(compressed.len())
}

/// Cold-load a `catalog.zst` snapshot from disk.
pub fn load_catalog_snapshot_file(path: &Path) -> Result<CatalogSnapshot, StoreError> {
    let compressed = std::fs::read(path)?;
    CatalogSnapshot::decode_zstd(&compressed)
}

fn write_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn write_i64(buf: &mut Vec<u8>, v: i64) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn write_bytes(buf: &mut Vec<u8>, bytes: &[u8]) -> Result<(), StoreError> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| StoreError::CorruptData("blob exceeds u32 length".to_owned()))?;
    write_u32(buf, len);
    buf.extend_from_slice(bytes);
    Ok(())
}

fn write_str(buf: &mut Vec<u8>, s: &str) -> Result<(), StoreError> {
    write_bytes(buf, s.as_bytes())
}

fn write_opt_str(buf: &mut Vec<u8>, s: Option<&str>) -> Result<(), StoreError> {
    match s {
        Some(v) => {
            buf.push(1);
            write_str(buf, v)?;
        }
        None => buf.push(0),
    }
    Ok(())
}

struct BinReader<'a> {
    buf: &'a [u8],
}

impl<'a> BinReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf }
    }

    fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    fn read_exact(&mut self, n: usize) -> Result<&'a [u8], StoreError> {
        if self.buf.len() < n {
            return Err(StoreError::CorruptData(
                "unexpected EOF in catalog snapshot".to_owned(),
            ));
        }
        let (head, tail) = self.buf.split_at(n);
        self.buf = tail;
        Ok(head)
    }

    fn read_u8(&mut self) -> Result<u8, StoreError> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, StoreError> {
        let bytes = self.read_exact(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_i64(&mut self) -> Result<i64, StoreError> {
        let b = self.read_exact(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_bytes(&mut self) -> Result<Vec<u8>, StoreError> {
        let len = self.read_u32()? as usize;
        Ok(self.read_exact(len)?.to_vec())
    }

    fn read_str(&mut self) -> Result<String, StoreError> {
        let len = self.read_u32()? as usize;
        let bytes = self.read_exact(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| StoreError::CorruptData("invalid UTF-8 in catalog snapshot".to_owned()))
    }

    fn read_opt_str(&mut self) -> Result<Option<String>, StoreError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_str()?)),
            other => Err(StoreError::CorruptData(format!(
                "invalid optional string tag {other}"
            ))),
        }
    }
}
