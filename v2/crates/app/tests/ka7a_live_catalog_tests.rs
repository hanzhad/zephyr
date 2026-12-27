//! Failing test-writer acceptance tests for KA-7a: wiring real `SqliteCatalogStore`,
//! `SqliteUserStateStore`, read-only V1 import (`sweettv.db`, `state.db`, `quick_resume.db`),
//! and `CatalogHttpPort` (`GET /api/v1/catalog/search?q=...`) into `LiveRuntime::start`.
//!
//! Synthetic V1 fixtures are written strictly to unique temporary directories and pointed
//! to via `ZEPHYR_V1_DATA_DIR`. These tests never touch `/var/lib/zephyr/`.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use app::LiveRuntime;

static ENV_LOCK: Mutex<()> = Mutex::new(());
static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("zephyr_ka7a_{label}_{pid}_{seq}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct EnvGuard {
    key: &'static str,
    prev: Option<OsString>,
}

impl EnvGuard {
    fn set_path(key: &'static str, val: &Path) -> Self {
        let prev = std::env::var_os(key);
        std::env::set_var(key, val);
        Self { key, prev }
    }

    fn remove(key: &'static str) -> Self {
        let prev = std::env::var_os(key);
        std::env::remove_var(key);
        Self { key, prev }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(val) => std::env::set_var(self.key, val),
            None => std::env::remove_var(self.key),
        }
    }
}

fn run_python(script: &str, args: &[&str]) -> String {
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .args(args)
        .output()
        .expect("spawn python3");
    assert!(
        output.status.success(),
        "python3 failed ({}): stdout={} stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8 python3 stdout")
}

fn create_v1_fixtures(v1_dir: &Path) {
    let script = r#"
import sqlite3, sys, os

v1_dir = sys.argv[1]

# 1. sweettv.db
sw_path = os.path.join(v1_dir, "sweettv.db")
con = sqlite3.connect(sw_path)
con.executescript("""
CREATE TABLE IF NOT EXISTS channel_categories (
    cat_id INTEGER PRIMARY KEY,
    caption TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS channels (
    cid TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    number INTEGER NOT NULL DEFAULT 0,
    slug TEXT NOT NULL DEFAULT '',
    icon_url TEXT NOT NULL DEFAULT '',
    icon_v2_url TEXT NOT NULL DEFAULT '',
    banner_url TEXT NOT NULL DEFAULT '',
    catchup INTEGER NOT NULL DEFAULT 0,
    catchup_duration INTEGER NOT NULL DEFAULT 0,
    epg_days_future INTEGER NOT NULL DEFAULT 3,
    available INTEGER NOT NULL DEFAULT 1,
    is_fast_channel INTEGER NOT NULL DEFAULT 0,
    quality INTEGER NOT NULL DEFAULT 0,
    category_json TEXT NOT NULL DEFAULT '[]',
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS titles (
    title_key TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    subtitle TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    poster TEXT NOT NULL DEFAULT '',
    banner TEXT NOT NULL DEFAULT '',
    wide_art TEXT NOT NULL DEFAULT '',
    year INTEGER NOT NULL DEFAULT 0,
    duration INTEGER NOT NULL DEFAULT 0,
    imdb REAL NOT NULL DEFAULT 0.0,
    age_rating TEXT NOT NULL DEFAULT '',
    genres_json TEXT NOT NULL DEFAULT '[]',
    genre_names_json TEXT NOT NULL DEFAULT '[]',
    countries_json TEXT NOT NULL DEFAULT '[]',
    seasons_meta_json TEXT NOT NULL DEFAULT '[]',
    owner_id INTEGER NOT NULL DEFAULT 0,
    released INTEGER NOT NULL DEFAULT 1,
    vod_url TEXT NOT NULL DEFAULT '',
    seasons_count INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS programmes (
    cid TEXT NOT NULL,
    epg_id TEXT NOT NULL,
    title TEXT NOT NULL,
    base_title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    show_id TEXT NOT NULL DEFAULT '',
    season_num INTEGER NOT NULL DEFAULT 0,
    episode_num INTEGER NOT NULL DEFAULT 0,
    time_start INTEGER NOT NULL,
    time_stop INTEGER NOT NULL,
    day_key TEXT NOT NULL,
    image_url TEXT NOT NULL DEFAULT '',
    preview_url TEXT NOT NULL DEFAULT '',
    can_archive INTEGER NOT NULL DEFAULT 0,
    available INTEGER NOT NULL DEFAULT 1,
    source TEXT NOT NULL DEFAULT 'epg',
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (cid, epg_id)
);
""")
con.execute(
    "INSERT INTO channels (cid, name, category_json, updated_at) VALUES (?, ?, ?, ?)",
    ("ch-101", "UA Перший", '["News"]', 1700000010),
)
con.execute(
    "INSERT INTO titles (title_key, kind, title, duration, genres_json, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    ("vod-dune", "movie", "Dune Part Two", 9960, '["Sci-Fi"]', 1700000020),
)
con.execute(
    "INSERT INTO titles (title_key, kind, title, duration, genres_json, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    ("vod-inter", "movie", "Interstellar", 10140, '["Sci-Fi"]', 1700000025),
)
con.execute(
    "INSERT INTO programmes (cid, epg_id, title, base_title, description, time_start, time_stop, day_key, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    ("ch-101", "epg-1", "Evening News", "Evening News", "Daily summary", 1700001000, 1700004600, "2026-12-27", 1700000030),
)
con.commit()
con.close()

# 2. state.db
st_path = os.path.join(v1_dir, "state.db")
con = sqlite3.connect(st_path)
con.executescript("""
CREATE TABLE IF NOT EXISTS resume (
    media_key TEXT PRIMARY KEY,
    app TEXT NOT NULL,
    pos INTEGER NOT NULL,
    total INTEGER NOT NULL,
    done INTEGER NOT NULL,
    updated_at REAL NOT NULL,
    meta_json TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS favourites (
    fav_key TEXT PRIMARY KEY,
    app TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    thumb TEXT NOT NULL DEFAULT '',
    meta_json TEXT NOT NULL DEFAULT '{}',
    added_at REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS app_recent (
    app_id TEXT PRIMARY KEY,
    launched_at REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS prefs (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
""")
con.execute(
    "INSERT INTO resume (media_key, app, pos, total, done, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    ("vod-dune", "sweettv", 120, 9960, 0, 1700000100.0),
)
con.execute(
    "INSERT INTO favourites (fav_key, app, title, added_at) VALUES (?, ?, ?, ?)",
    ("ch-101", "sweettv", "UA Перший", 1700000110.0),
)
con.execute(
    "INSERT INTO app_recent (app_id, launched_at) VALUES (?, ?)",
    ("sweettv", 1700000200.0),
)
con.execute(
    "INSERT INTO prefs (key, value) VALUES (?, ?)",
    ("lang", "uk"),
)
con.commit()
con.close()

# 3. quick_resume.db
qr_path = os.path.join(v1_dir, "quick_resume.db")
con = sqlite3.connect(qr_path)
con.executescript("""
CREATE TABLE IF NOT EXISTS quick_resume_capsules (
    app_id TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    schema_v INTEGER NOT NULL,
    payload BLOB NOT NULL,
    thumbnail_webp BLOB,
    size_bytes INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (app_id, profile_id)
);
""")
payload = b'{"screen":"home"}'
con.execute(
    "INSERT INTO quick_resume_capsules (app_id, profile_id, schema_v, payload, thumbnail_webp, size_bytes, updated_at_ms) VALUES (?, ?, ?, ?, ?, ?, ?)",
    ("sweettv", "default", 1, payload, None, len(payload), 1700000300000),
)
con.commit()
con.close()
"#;
    run_python(script, &[v1_dir.to_str().expect("utf-8 v1_dir")]);
}

fn sqlite_scalar_i64(db_path: &Path, query: &str) -> i64 {
    let script = r#"
import sqlite3, sys
con = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
row = con.execute(sys.argv[2]).fetchone()
con.close()
print(row[0] if row else 0)
"#;
    let out = run_python(script, &[db_path.to_str().expect("utf-8 db_path"), query]);
    out.trim().parse::<i64>().expect("parse sqlite scalar i64")
}

fn assert_no_sidecars(v1_dir: &Path, filename: &str) {
    for suffix in ["-wal", "-shm"] {
        let sidecar = v1_dir.join(format!("{filename}{suffix}"));
        assert!(
            !sidecar.exists(),
            "read-only V1 import must not create sidecar {}",
            sidecar.display()
        );
    }
}

fn assert_valid_sqlite_file(path: &Path) {
    assert!(
        path.is_file(),
        "expected SQLite database file to exist at {}",
        path.display()
    );
    let bytes = fs::read(path).expect("read SQLite file");
    assert!(
        bytes.len() >= SQLITE_MAGIC.len() && &bytes[..SQLITE_MAGIC.len()] == SQLITE_MAGIC,
        "file {} does not start with SQLite magic header",
        path.display()
    );
}

fn http_get(addr: SocketAddr, target: &str) -> (String, String, Vec<u8>) {
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect HTTP server");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("set HTTP read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .expect("set HTTP write timeout");

    let req = format!(
        "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).expect("write HTTP GET");
    stream.flush().expect("flush HTTP GET");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read HTTP response");

    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP response header terminator");
    let header_text = String::from_utf8_lossy(&raw[..split]).into_owned();
    let body = raw[split + 4..].to_vec();
    let status_line = header_text.lines().next().unwrap_or_default().to_owned();
    (status_line, header_text, body)
}

fn parse_json_array_len(body: &str) -> usize {
    let script = r#"
import json, sys
data = json.loads(sys.argv[1])
assert isinstance(data, list), f"expected JSON list, got {type(data).__name__}"
print(len(data))
"#;
    let out = run_python(script, &[body]);
    out.trim().parse::<usize>().expect("parse json array len")
}

#[test]
fn live_runtime_start_creates_catalog_and_userstate_dbs() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EnvGuard::remove("ZEPHYR_V1_DATA_DIR");

    let data_dir = TempDir::new("create_dbs");
    let runtime =
        LiveRuntime::start("127.0.0.1:0", data_dir.path(), None).expect("start LiveRuntime");

    let catalog_db = data_dir.path().join("catalog.db");
    let userstate_db = data_dir.path().join("userstate.db");
    assert_valid_sqlite_file(&catalog_db);
    assert_valid_sqlite_file(&userstate_db);

    runtime.shutdown();
}

#[test]
fn live_runtime_imports_v1_dbs_read_only_and_idempotently() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let v1_dir = TempDir::new("v1_src");
    let data_dir = TempDir::new("v1_data");
    create_v1_fixtures(v1_dir.path());

    let sweettv_path = v1_dir.path().join("sweettv.db");
    let state_path = v1_dir.path().join("state.db");
    let qr_path = v1_dir.path().join("quick_resume.db");

    let sweettv_before = fs::read(&sweettv_path).expect("snapshot sweettv.db");
    let state_before = fs::read(&state_path).expect("snapshot state.db");
    let qr_before = fs::read(&qr_path).expect("snapshot quick_resume.db");

    let _env = EnvGuard::set_path("ZEPHYR_V1_DATA_DIR", v1_dir.path());

    // First startup: imports all three V1 DBs read-only.
    let runtime1 =
        LiveRuntime::start("127.0.0.1:0", data_dir.path(), None).expect("start LiveRuntime #1");
    runtime1.shutdown();

    assert_eq!(
        fs::read(&sweettv_path).expect("re-read sweettv.db"),
        sweettv_before,
        "sweettv.db must remain byte-for-byte unchanged"
    );
    assert_eq!(
        fs::read(&state_path).expect("re-read state.db"),
        state_before,
        "state.db must remain byte-for-byte unchanged"
    );
    assert_eq!(
        fs::read(&qr_path).expect("re-read quick_resume.db"),
        qr_before,
        "quick_resume.db must remain byte-for-byte unchanged"
    );
    for db_name in ["sweettv.db", "state.db", "quick_resume.db"] {
        assert_no_sidecars(v1_dir.path(), db_name);
    }

    let catalog_db = data_dir.path().join("catalog.db");
    let userstate_db = data_dir.path().join("userstate.db");
    assert_valid_sqlite_file(&catalog_db);
    assert_valid_sqlite_file(&userstate_db);

    let catalog_items_1 = sqlite_scalar_i64(
        &catalog_db,
        "SELECT COUNT(*) FROM catalog_items WHERE tombstoned = 0",
    );
    let epg_entries_1 = sqlite_scalar_i64(
        &catalog_db,
        "SELECT COUNT(*) FROM epg_entries WHERE tombstoned = 0",
    );
    let watch_progress_1 =
        sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM watch_progress");
    let favorites_1 = sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM favorites");
    let recent_items_1 = sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM recent_items");
    let settings_1 = sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM settings");
    let capsules_1 = sqlite_scalar_i64(
        &userstate_db,
        "SELECT COUNT(*) FROM quick_resume_capsules",
    );

    assert_eq!(catalog_items_1, 3, "expected 1 channel + 2 VOD titles imported");
    assert_eq!(epg_entries_1, 1, "expected 1 EPG entry imported");
    assert_eq!(watch_progress_1, 1, "expected 1 resume row imported");
    assert_eq!(favorites_1, 1, "expected 1 favorite row imported");
    assert_eq!(recent_items_1, 1, "expected 1 recent row imported");
    assert_eq!(settings_1, 1, "expected 1 pref row imported");
    assert_eq!(capsules_1, 1, "expected 1 quick_resume capsule imported");

    // Second startup against the same data_dir and v1_dir: must be idempotent.
    let runtime2 =
        LiveRuntime::start("127.0.0.1:0", data_dir.path(), None).expect("start LiveRuntime #2");
    runtime2.shutdown();

    assert_eq!(
        fs::read(&sweettv_path).expect("re-read sweettv.db after #2"),
        sweettv_before
    );
    assert_eq!(
        fs::read(&state_path).expect("re-read state.db after #2"),
        state_before
    );
    assert_eq!(
        fs::read(&qr_path).expect("re-read quick_resume.db after #2"),
        qr_before
    );
    for db_name in ["sweettv.db", "state.db", "quick_resume.db"] {
        assert_no_sidecars(v1_dir.path(), db_name);
    }

    assert_eq!(
        sqlite_scalar_i64(
            &catalog_db,
            "SELECT COUNT(*) FROM catalog_items WHERE tombstoned = 0",
        ),
        catalog_items_1,
        "second startup must not duplicate catalog_items"
    );
    assert_eq!(
        sqlite_scalar_i64(
            &catalog_db,
            "SELECT COUNT(*) FROM epg_entries WHERE tombstoned = 0",
        ),
        epg_entries_1,
        "second startup must not duplicate epg_entries"
    );
    assert_eq!(
        sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM watch_progress"),
        watch_progress_1
    );
    assert_eq!(
        sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM favorites"),
        favorites_1
    );
    assert_eq!(
        sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM recent_items"),
        recent_items_1
    );
    assert_eq!(
        sqlite_scalar_i64(&userstate_db, "SELECT COUNT(*) FROM settings"),
        settings_1
    );
    assert_eq!(
        sqlite_scalar_i64(
            &userstate_db,
            "SELECT COUNT(*) FROM quick_resume_capsules",
        ),
        capsules_1
    );
}

#[test]
fn live_runtime_http_catalog_search_returns_json_matches_and_empty_list() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let v1_dir = TempDir::new("http_v1_src");
    let data_dir = TempDir::new("http_data");
    create_v1_fixtures(v1_dir.path());

    let _env = EnvGuard::set_path("ZEPHYR_V1_DATA_DIR", v1_dir.path());

    let runtime =
        LiveRuntime::start("127.0.0.1:0", data_dir.path(), None).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("local_addr");

    // ASCII query matching Dune Part Two.
    let (status, headers, body_bytes) = http_get(addr, "/api/v1/catalog/search?q=Dune");
    let body = String::from_utf8(body_bytes).expect("utf-8 search response");
    assert!(
        status.starts_with("HTTP/1.1 200"),
        "expected 200 OK for catalog search, got {status:?} (body={body:?})"
    );
    assert!(
        headers.to_ascii_lowercase().contains("content-type: application/json"),
        "expected application/json content-type, got headers:\n{headers}"
    );
    let match_count = parse_json_array_len(&body);
    assert!(match_count >= 1, "expected >= 1 result for q=Dune, got: {body}");
    assert!(
        body.contains("Dune Part Two") || body.contains("vod-dune"),
        "expected Dune item in search response, got: {body}"
    );
    assert!(
        !body.contains("Interstellar"),
        "unmatched item Interstellar must not appear in q=Dune response, got: {body}"
    );

    // Percent-encoded UTF-8 Cyrillic query matching "UA Перший".
    let (status, headers, body_bytes) =
        http_get(addr, "/api/v1/catalog/search?q=%D0%9F%D0%B5%D1%80%D1%88%D0%B8%D0%B9");
    let body = String::from_utf8(body_bytes).expect("utf-8 cyrillic search response");
    assert!(
        status.starts_with("HTTP/1.1 200"),
        "expected 200 OK for Cyrillic catalog search, got {status:?}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("content-type: application/json"),
        "expected application/json content-type for Cyrillic search, got:\n{headers}"
    );
    assert!(
        parse_json_array_len(&body) >= 1,
        "expected >= 1 result for Cyrillic query, got: {body}"
    );
    assert!(
        body.contains("UA Перший") || body.contains("ch-101"),
        "expected UA Перший channel in Cyrillic search response, got: {body}"
    );

    // Unmatched query must return 200 OK with empty JSON array [].
    let (status, headers, body_bytes) =
        http_get(addr, "/api/v1/catalog/search?q=NoSuchTitleZzz999");
    let body = String::from_utf8(body_bytes).expect("utf-8 empty search response");
    assert!(
        status.starts_with("HTTP/1.1 200"),
        "expected 200 OK for unmatched catalog search, got {status:?}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("content-type: application/json"),
        "expected application/json content-type for unmatched search, got:\n{headers}"
    );
    assert_eq!(
        parse_json_array_len(&body),
        0,
        "expected empty JSON list for unmatched query, got: {body}"
    );

    runtime.shutdown();
}
