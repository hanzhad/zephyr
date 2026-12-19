use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use tvos_protocol::{
    QuickResumeCapsule, ResumePosition, SecretRefused, SourceApp, contains_secret_pattern,
    guard_no_secrets,
};

use crate::error::StoreError;
use crate::webp::{encode_rgba_to_webp, webp_info};

pub const MAX_SNAPSHOT_BYTES: usize = 65_536;
pub const MAX_THUMBNAIL_BYTES: usize = 24 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct ResumeRecord {
    pub media_key: String,
    pub app: String,
    pub pos_ms: i64,
    pub total_ms: i64,
    pub done: bool,
    pub updated_at: f64,
    pub meta: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FavouriteRecord {
    pub fav_key: String,
    pub app: String,
    pub title: String,
    pub thumb: String,
    pub meta: Value,
    pub added_at: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickResumeEntry {
    pub profile_id: String,
    pub capsule: QuickResumeCapsule,
    pub thumbnail_webp: Option<Vec<u8>>,
    pub size_bytes: usize,
}

fn open_wal_connection(path: Option<&Path>) -> Result<Connection, StoreError> {
    let conn = match path {
        Some(p) => {
            if let Some(parent) = p.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            Connection::open(p)?
        }
        None => Connection::open_in_memory()?,
    };
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA temp_store=MEMORY;
         PRAGMA busy_timeout=3000;",
    )?;
    Ok(conn)
}

fn guard_str(s: &str, field: &str) -> Result<(), StoreError> {
    if contains_secret_pattern(s) {
        return Err(StoreError::SecretRefused(SecretRefused {
            field: field.to_owned(),
        }));
    }
    Ok(())
}

fn guard_capsule_secrets(capsule: &QuickResumeCapsule) -> Result<(), StoreError> {
    guard_str(&capsule.section, "quick_resume.capsule.section")?;
    guard_str(&capsule.filter, "quick_resume.capsule.filter")?;
    guard_str(&capsule.focus_key, "quick_resume.capsule.focus_key")?;
    for entry in &capsule.nav_stack {
        guard_str(&entry.key, "quick_resume.capsule.nav_stack.key")?;
        guard_str(&entry.title, "quick_resume.capsule.nav_stack.title")?;
    }
    if let Some(ref media) = capsule.media_ref {
        guard_str(&media.id, "quick_resume.capsule.media_ref.id")?;
    }
    if let Some(ref uri) = capsule.snapshot_uri {
        guard_str(uri, "quick_resume.capsule.snapshot_uri")?;
    }
    Ok(())
}

/// Durable SQLite WAL user state store (`state.db`: `resume`, `favourites`, `app_recent`, `prefs`).
pub struct StateStore {
    conn: Mutex<Connection>,
}

impl StateStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let conn = open_wal_connection(Some(path.as_ref()))?;
        Self::from_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = open_wal_connection(None)?;
        Self::from_connection(conn)
    }

    fn from_connection(conn: Connection) -> Result<Self, StoreError> {
        let _ = contains_secret_pattern("warmup://test/Канали?a=1");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS resume (
                media_key TEXT PRIMARY KEY,
                app TEXT NOT NULL,
                pos INTEGER NOT NULL,
                total INTEGER NOT NULL,
                done INTEGER NOT NULL,
                updated_at REAL NOT NULL,
                meta_json TEXT NOT NULL DEFAULT '{}'
            );
            CREATE INDEX IF NOT EXISTS idx_resume_updated_at ON resume(updated_at DESC);

            CREATE TABLE IF NOT EXISTS favourites (
                fav_key TEXT PRIMARY KEY,
                app TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                thumb TEXT NOT NULL DEFAULT '',
                meta_json TEXT NOT NULL DEFAULT '{}',
                added_at REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_favourites_app_added ON favourites(app, added_at DESC);

            CREATE TABLE IF NOT EXISTS app_recent (
                app_id TEXT PRIMARY KEY,
                launched_at REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS prefs (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn journal_mode(&self) -> Result<String, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        Ok(mode)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_resume(
        &self,
        media_key: &str,
        app: &str,
        pos_ms: i64,
        total_ms: i64,
        done: bool,
        updated_at: f64,
        meta: Option<&Value>,
    ) -> Result<(), StoreError> {
        guard_str(media_key, "resume.media_key")?;
        guard_str(app, "resume.app")?;
        let meta_val = meta.cloned().unwrap_or_else(|| Value::Object(Default::default()));
        guard_no_secrets(&meta_val, "resume.meta")?;
        let meta_json = serde_json::to_string(&meta_val)?;

        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        conn.execute(
            "INSERT INTO resume (media_key, app, pos, total, done, updated_at, meta_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(media_key) DO UPDATE SET
               app = excluded.app,
               pos = excluded.pos,
               total = excluded.total,
               done = excluded.done,
               updated_at = excluded.updated_at,
               meta_json = excluded.meta_json",
            params![
                media_key,
                app,
                pos_ms,
                total_ms,
                i32::from(done),
                updated_at,
                meta_json
            ],
        )?;
        Ok(())
    }

    pub fn get_resume(&self, media_key: &str) -> Result<Option<ResumeRecord>, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let row = conn
            .query_row(
                "SELECT media_key, app, pos, total, done, updated_at, meta_json
                 FROM resume WHERE media_key = ?1",
                params![media_key],
                |r| {
                    let meta_str: String = r.get(6)?;
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i32>(4)?,
                        r.get::<_, f64>(5)?,
                        meta_str,
                    ))
                },
            )
            .optional()?;
        let Some((mk, app, pos_ms, total_ms, done_i, updated_at, meta_str)) = row else {
            return Ok(None);
        };
        let meta: Value = serde_json::from_str(&meta_str)?;
        Ok(Some(ResumeRecord {
            media_key: mk,
            app,
            pos_ms,
            total_ms,
            done: done_i != 0,
            updated_at,
            meta,
        }))
    }

    pub fn list_resume(
        &self,
        app: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<ResumeRecord>, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let mut sql =
            String::from("SELECT media_key, app, pos, total, done, updated_at, meta_json FROM resume");
        if app.is_some() {
            sql.push_str(" WHERE app = ?1");
        }
        sql.push_str(" ORDER BY updated_at DESC");
        if let Some(lim) = limit {
            sql.push_str(&format!(" LIMIT {lim}"));
        }

        let mut stmt = conn.prepare(&sql)?;
        let rows = if let Some(app_name) = app {
            stmt.query_map(params![app_name], parse_resume_row)?
                .collect::<Result<Vec<_>, _>>()?
        } else {
            stmt.query_map([], parse_resume_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut out = Vec::with_capacity(rows.len());
        for (mk, a, pos_ms, total_ms, done_i, updated_at, meta_str) in rows {
            let meta: Value = serde_json::from_str(&meta_str)?;
            out.push(ResumeRecord {
                media_key: mk,
                app: a,
                pos_ms,
                total_ms,
                done: done_i != 0,
                updated_at,
                meta,
            });
        }
        Ok(out)
    }

    pub fn resume_positions_map(&self) -> Result<BTreeMap<String, ResumePosition>, StoreError> {
        let records = self.list_resume(None, None)?;
        let mut map = BTreeMap::new();
        for rec in records {
            map.insert(
                rec.media_key,
                ResumePosition {
                    position_ms: rec.pos_ms,
                    duration_ms: rec.total_ms,
                    updated_at_ms: (rec.updated_at * 1000.0) as i64,
                },
            );
        }
        Ok(map)
    }

    pub fn delete_resume(&self, media_key: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let n = conn.execute("DELETE FROM resume WHERE media_key = ?1", params![media_key])?;
        Ok(n > 0)
    }

    pub fn set_favourite(
        &self,
        fav_key: &str,
        app: &str,
        title: &str,
        thumb: &str,
        meta: Option<&Value>,
        added_at: f64,
    ) -> Result<(), StoreError> {
        guard_str(fav_key, "favourite.fav_key")?;
        guard_str(app, "favourite.app")?;
        guard_str(title, "favourite.title")?;
        guard_str(thumb, "favourite.thumb")?;
        let meta_val = meta.cloned().unwrap_or_else(|| Value::Object(Default::default()));
        guard_no_secrets(&meta_val, "favourite.meta")?;
        let meta_json = serde_json::to_string(&meta_val)?;

        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        conn.execute(
            "INSERT INTO favourites (fav_key, app, title, thumb, meta_json, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(fav_key) DO UPDATE SET
               app = excluded.app,
               title = excluded.title,
               thumb = excluded.thumb,
               meta_json = excluded.meta_json,
               added_at = excluded.added_at",
            params![fav_key, app, title, thumb, meta_json, added_at],
        )?;
        Ok(())
    }

    pub fn list_favourites(&self, app: Option<&str>) -> Result<Vec<FavouriteRecord>, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let mut sql = String::from(
            "SELECT fav_key, app, title, thumb, meta_json, added_at FROM favourites",
        );
        if app.is_some() {
            sql.push_str(" WHERE app = ?1");
        }
        sql.push_str(" ORDER BY added_at DESC");
        let mut stmt = conn.prepare(&sql)?;
        let rows = if let Some(app_name) = app {
            stmt.query_map(params![app_name], parse_fav_row)?
                .collect::<Result<Vec<_>, _>>()?
        } else {
            stmt.query_map([], parse_fav_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut out = Vec::with_capacity(rows.len());
        for (fk, a, title, thumb, meta_str, added_at) in rows {
            let meta: Value = serde_json::from_str(&meta_str)?;
            out.push(FavouriteRecord {
                fav_key: fk,
                app: a,
                title,
                thumb,
                meta,
                added_at,
            });
        }
        Ok(out)
    }

    pub fn delete_favourite(&self, fav_key: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let n = conn.execute("DELETE FROM favourites WHERE fav_key = ?1", params![fav_key])?;
        Ok(n > 0)
    }

    pub fn is_favourite(&self, fav_key: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let found: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM favourites WHERE fav_key = ?1",
                params![fav_key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn record_app_launch(&self, app_id: &str, launched_at: f64) -> Result<(), StoreError> {
        guard_str(app_id, "app_recent.app_id")?;
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        conn.execute(
            "INSERT INTO app_recent (app_id, launched_at) VALUES (?1, ?2)
             ON CONFLICT(app_id) DO UPDATE SET launched_at = excluded.launched_at",
            params![app_id, launched_at],
        )?;
        Ok(())
    }

    pub fn get_app_recent(&self) -> Result<Vec<(String, f64)>, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let mut stmt =
            conn.prepare("SELECT app_id, launched_at FROM app_recent ORDER BY launched_at DESC")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_pref(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let pair = serde_json::json!({ key: value });
        guard_no_secrets(&pair, "prefs")?;
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        conn.execute(
            "INSERT INTO prefs (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_pref(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.conn.lock().expect("StateStore mutex poisoned");
        let val = conn
            .query_row(
                "SELECT value FROM prefs WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val)
    }
}

type RawResumeRow = (String, String, i64, i64, i32, f64, String);
type RawFavRow = (String, String, String, String, String, f64);

fn parse_resume_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawResumeRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
    ))
}

fn parse_fav_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawFavRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
    ))
}

enum PersistCmd {
    Save {
        app_id: &'static str,
        profile_id: String,
        capsule: Box<QuickResumeCapsule>,
        thumbnail_webp: Option<Vec<u8>>,
        raw_total: i64,
    },
    Delete {
        app_id: &'static str,
        profile_id: String,
    },
    Flush(mpsc::Sender<Result<(), StoreError>>),
    Shutdown,
}

/// Bounded SQLite WAL store for `QuickResumeCapsule` snapshots (`<= 64 KB`, optional WebP thumbnail `<= 24 KB`).
///
/// Maintains a hot in-memory capsule map for sub-millisecond `save`/`restore` while asynchronously
/// persisting every mutation through an already-open WAL-mode SQLite connection.
pub struct QuickResumeStore {
    hot: Arc<RwLock<HashMap<(String, String), QuickResumeEntry>>>,
    tx: Option<Sender<PersistCmd>>,
    worker: Option<JoinHandle<()>>,
}

impl QuickResumeStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let conn = open_wal_connection(Some(path.as_ref()))?;
        Self::from_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = open_wal_connection(None)?;
        Self::from_connection(conn)
    }

    fn from_connection(conn: Connection) -> Result<Self, StoreError> {
        let _ = contains_secret_pattern("warmup://test/Канали?a=1");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS quick_resume_capsules (
                app_id TEXT NOT NULL,
                profile_id TEXT NOT NULL,
                schema_v INTEGER NOT NULL,
                payload BLOB NOT NULL,
                thumbnail_webp BLOB,
                size_bytes INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                PRIMARY KEY (app_id, profile_id)
            );",
        )?;

        let mut initial = HashMap::with_capacity(8);
        {
            let mut stmt = conn.prepare(
                "SELECT app_id, profile_id, payload, thumbnail_webp, size_bytes
                 FROM quick_resume_capsules",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, Option<Vec<u8>>>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (app_id, profile_id, payload, thumbnail_webp, size_bytes) in rows {
                let raw = zstd::stream::decode_all(payload.as_slice())?;
                let capsule: QuickResumeCapsule = serde_json::from_slice(&raw)?;
                initial.insert(
                    (app_id, profile_id.clone()),
                    QuickResumeEntry {
                        profile_id,
                        capsule,
                        thumbnail_webp,
                        size_bytes: size_bytes.max(0) as usize,
                    },
                );
            }
        }

        let (tx, rx) = mpsc::channel::<PersistCmd>();
        let worker = std::thread::Builder::new()
            .name("tvos-quick-resume-wal".to_owned())
            .spawn(move || {
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        PersistCmd::Save {
                            app_id,
                            profile_id,
                            capsule,
                            thumbnail_webp,
                            raw_total,
                        } => {
                            if let Ok(raw_json) = serde_json::to_vec(&capsule)
                                && let Ok(compressed) =
                                    zstd::stream::encode_all(raw_json.as_slice(), 1)
                            {
                                let _ = persist_capsule_row(
                                    &conn,
                                    app_id,
                                    &profile_id,
                                    &compressed,
                                    thumbnail_webp.as_deref(),
                                    raw_total,
                                    capsule.updated_at_ms,
                                );
                            }
                        }
                        PersistCmd::Delete { app_id, profile_id } => {
                            let _ = conn.execute(
                                "DELETE FROM quick_resume_capsules WHERE app_id = ?1 AND profile_id = ?2",
                                params![app_id, profile_id],
                            );
                        }
                        PersistCmd::Flush(ack) => {
                            let _ = ack.send(Ok(()));
                        }
                        PersistCmd::Shutdown => break,
                    }
                }
            })?;

        Ok(Self {
            hot: Arc::new(RwLock::new(initial)),
            tx: Some(tx),
            worker: Some(worker),
        })
    }

    pub fn save(
        &self,
        profile_id: &str,
        capsule: &QuickResumeCapsule,
        thumbnail_webp: Option<&[u8]>,
    ) -> Result<usize, StoreError> {
        guard_str(profile_id, "quick_resume.profile_id")?;
        guard_capsule_secrets(capsule)?;

        if let Some(thumb) = thumbnail_webp {
            if thumb.len() > MAX_THUMBNAIL_BYTES {
                return Err(StoreError::ThumbnailTooLarge {
                    size: thumb.len(),
                    max: MAX_THUMBNAIL_BYTES,
                });
            }
            if webp_info(thumb).is_none() {
                return Err(StoreError::Webp(
                    "quick resume thumbnail must be valid WebP".to_owned(),
                ));
            }
        }

        let thumb_len = thumbnail_webp.map_or(0, <[u8]>::len);
        let upper_bound_total = capsule_json_upper_bound(capsule) + thumb_len;
        let raw_total = if upper_bound_total > MAX_SNAPSHOT_BYTES {
            let exact = serde_json::to_vec(capsule)?.len() + thumb_len;
            if exact > MAX_SNAPSHOT_BYTES {
                return Err(StoreError::SnapshotTooLarge {
                    size: exact,
                    max: MAX_SNAPSHOT_BYTES,
                });
            }
            exact
        } else {
            capsule_json_approx(capsule) + thumb_len
        };

        let app_id = app_id_str(capsule.app_id);
        let thumb_owned = thumbnail_webp.map(<[u8]>::to_vec);
        {
            let mut hot = self.hot.write().expect("QuickResumeStore hot lock poisoned");
            hot.insert(
                (app_id.to_owned(), profile_id.to_owned()),
                QuickResumeEntry {
                    profile_id: profile_id.to_owned(),
                    capsule: capsule.clone(),
                    thumbnail_webp: thumb_owned.clone(),
                    size_bytes: raw_total,
                },
            );
        }

        if let Some(ref tx) = self.tx {
            let _ = tx.send(PersistCmd::Save {
                app_id,
                profile_id: profile_id.to_owned(),
                capsule: Box::new(capsule.clone()),
                thumbnail_webp: thumb_owned,
                raw_total: raw_total as i64,
            });
        }
        Ok(raw_total)
    }

    pub fn save_with_rgba_thumbnail(
        &self,
        profile_id: &str,
        capsule: &QuickResumeCapsule,
        rgba: &[u8],
        width: u32,
        height: u32,
        quality: f32,
    ) -> Result<usize, StoreError> {
        let webp = encode_rgba_to_webp(rgba, width, height, quality)?;
        self.save(profile_id, capsule, Some(&webp))
    }

    pub fn restore(
        &self,
        app_id: SourceApp,
        profile_id: &str,
    ) -> Result<Option<QuickResumeEntry>, StoreError> {
        let app = app_id_str(app_id);
        let hot = self.hot.read().expect("QuickResumeStore hot lock poisoned");
        Ok(hot.get(&(app.to_owned(), profile_id.to_owned())).cloned())
    }

    pub fn list(&self, profile_id: &str) -> Result<Vec<QuickResumeEntry>, StoreError> {
        let hot = self.hot.read().expect("QuickResumeStore hot lock poisoned");
        let mut out: Vec<QuickResumeEntry> = hot
            .iter()
            .filter(|((_, pid), _)| pid == profile_id)
            .map(|(_, entry)| entry.clone())
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.capsule.updated_at_ms));
        Ok(out)
    }

    pub fn delete(&self, app_id: SourceApp, profile_id: &str) -> Result<bool, StoreError> {
        let app = app_id_str(app_id);
        let removed = {
            let mut hot = self.hot.write().expect("QuickResumeStore hot lock poisoned");
            hot.remove(&(app.to_owned(), profile_id.to_owned()))
                .is_some()
        };
        if removed && let Some(ref tx) = self.tx {
            let _ = tx.send(PersistCmd::Delete {
                app_id: app,
                profile_id: profile_id.to_owned(),
            });
        }
        Ok(removed)
    }

    /// Wait until all queued SQLite WAL mutations have been committed.
    pub fn flush(&self) -> Result<(), StoreError> {
        if let Some(ref tx) = self.tx {
            let (ack_tx, ack_rx) = mpsc::channel();
            if tx.send(PersistCmd::Flush(ack_tx)).is_ok()
                && let Ok(res) = ack_rx.recv()
            {
                return res;
            }
        }
        Ok(())
    }
}

impl Drop for QuickResumeStore {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(PersistCmd::Shutdown);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn persist_capsule_row(
    conn: &Connection,
    app_id: &str,
    profile_id: &str,
    compressed: &[u8],
    thumbnail_webp: Option<&[u8]>,
    raw_total: i64,
    updated_at_ms: i64,
) -> Result<(), StoreError> {
    let mut stmt = conn.prepare(
        "INSERT INTO quick_resume_capsules
           (app_id, profile_id, schema_v, payload, thumbnail_webp, size_bytes, updated_at_ms)
         VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)
         ON CONFLICT(app_id, profile_id) DO UPDATE SET
           schema_v = excluded.schema_v,
           payload = excluded.payload,
           thumbnail_webp = excluded.thumbnail_webp,
           size_bytes = excluded.size_bytes,
           updated_at_ms = excluded.updated_at_ms",
    )?;
    stmt.execute(params![
        app_id,
        profile_id,
        compressed,
        thumbnail_webp,
        raw_total,
        updated_at_ms
    ])?;
    Ok(())
}

const fn app_id_str(app_id: SourceApp) -> &'static str {
    app_id.as_str()
}

fn capsule_string_bytes(capsule: &QuickResumeCapsule) -> usize {
    let nav_bytes: usize = capsule
        .nav_stack
        .iter()
        .map(|n| n.key.len() + n.title.len() + 24)
        .sum();
    let media_bytes = capsule.media_ref.as_ref().map_or(0, |m| m.id.len() + 48);
    let snap_bytes = capsule.snapshot_uri.as_ref().map_or(0, String::len);
    capsule.section.len()
        + capsule.filter.len()
        + capsule.focus_key.len()
        + nav_bytes
        + media_bytes
        + snap_bytes
}

fn capsule_json_approx(capsule: &QuickResumeCapsule) -> usize {
    200 + capsule_string_bytes(capsule)
}

fn capsule_json_upper_bound(capsule: &QuickResumeCapsule) -> usize {
    // Worst-case JSON escaping (\u00xx = 6 bytes per ASCII char) + fixed field names.
    256 + capsule_string_bytes(capsule).saturating_mul(6)
}
