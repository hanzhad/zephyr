//! Auto-review regression tests for KA-7a (`LiveCatalogHttpPort` query handling).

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

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("zephyr_ka7a_review_{label}_{pid}_{seq}"));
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
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(val) => std::env::set_var(self.key, val),
            None => std::env::remove_var(self.key),
        }
    }
}

fn create_v1_sweettv_fixture(v1_dir: &Path) {
    let script = r#"
import sqlite3, sys, os

sw_path = os.path.join(sys.argv[1], "sweettv.db")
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
    "INSERT INTO titles (title_key, kind, title, duration, genres_json, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    ("vod-att", "movie", "AT&T News", 1800, '["News"]', 1700000020),
)
con.execute(
    "INSERT INTO titles (title_key, kind, title, duration, genres_json, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    ("vod-atlas", "movie", "Atlas", 3600, '["Drama"]', 1700000025),
)
con.execute(
    "INSERT INTO titles (title_key, kind, title, duration, genres_json, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    ("vod-cpp", "movie", "C++ Primer", 2400, '["Education"]', 1700000030),
)
con.execute(
    "INSERT INTO titles (title_key, kind, title, duration, genres_json, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    ("vod-dune", "movie", "Dune", 9000, '["Sci-Fi"]', 1700000040),
)
con.commit()
con.close()
"#;
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(v1_dir)
        .output()
        .expect("spawn python3");
    assert!(
        output.status.success(),
        "python3 failed ({}): stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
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

    let req = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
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

#[test]
fn catalog_search_preserves_percent_encoded_ampersand_plus_and_space() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let v1_dir = TempDir::new("amp_v1_src");
    let data_dir = TempDir::new("amp_data");
    create_v1_sweettv_fixture(v1_dir.path());

    let _env = EnvGuard::set_path("ZEPHYR_V1_DATA_DIR", v1_dir.path());

    let runtime =
        LiveRuntime::start("127.0.0.1:0", data_dir.path(), None).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("local_addr");

    let (status, headers, body_bytes) = http_get(addr, "/api/v1/catalog/search?q=AT%26T");
    let body = String::from_utf8(body_bytes).expect("utf-8 response");
    assert!(
        status.starts_with("HTTP/1.1 200"),
        "expected 200 OK, got {status:?} (body={body:?})"
    );
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("content-type: application/json"),
        "expected application/json content-type, got:\n{headers}"
    );
    assert!(
        body.contains("AT&T News"),
        "expected AT&T News for q=AT%26T, got: {body}"
    );
    assert!(
        !body.contains("Atlas"),
        "query must not be truncated at '&' to 'AT', got: {body}"
    );

    let (status_cpp, _, body_cpp_bytes) = http_get(addr, "/api/v1/catalog/search?q=C%2B%2B");
    let body_cpp = String::from_utf8(body_cpp_bytes).expect("utf-8 cpp response");
    assert!(
        status_cpp.starts_with("HTTP/1.1 200"),
        "expected 200 OK for q=C%2B%2B, got {status_cpp:?}"
    );
    assert!(
        body_cpp.contains("C++ Primer"),
        "expected C++ Primer for q=C%2B%2B, got: {body_cpp}"
    );

    let (status_space, _, body_space_bytes) =
        http_get(addr, "/api/v1/catalog/search?q=AT%26T%20News");
    let body_space = String::from_utf8(body_space_bytes).expect("utf-8 space response");
    assert!(
        status_space.starts_with("HTTP/1.1 200"),
        "expected 200 OK for q=AT%26T%20News, got {status_space:?}"
    );
    assert!(
        body_space.contains("AT&T News"),
        "expected AT&T News for q=AT%26T%20News, got: {body_space}"
    );

    let (status_prefix, _, body_prefix_bytes) =
        http_get(addr, "/api/v1/catalog/search?lang=uk&q=Dune");
    let body_prefix = String::from_utf8(body_prefix_bytes).expect("utf-8 prefix response");
    assert!(
        status_prefix.starts_with("HTTP/1.1 200"),
        "expected 200 OK for lang=uk&q=Dune, got {status_prefix:?}"
    );
    assert!(
        body_prefix.contains("Dune"),
        "expected Dune for lang=uk&q=Dune, got: {body_prefix}"
    );

    let (status_suffix, _, body_suffix_bytes) =
        http_get(addr, "/api/v1/catalog/search?q=Dune&limit=5");
    let body_suffix = String::from_utf8(body_suffix_bytes).expect("utf-8 suffix response");
    assert!(
        status_suffix.starts_with("HTTP/1.1 200"),
        "expected 200 OK for q=Dune&limit=5, got {status_suffix:?}"
    );
    assert!(
        body_suffix.contains("Dune"),
        "expected Dune for q=Dune&limit=5, got: {body_suffix}"
    );

    runtime.shutdown();
}
