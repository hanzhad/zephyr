//! Acceptance tests for `sqlite-core` (Law 3: sole `rusqlite` wrapper).
//!
//! Expected public contract:
//! - `SqliteDb::open_in_memory() -> Result<SqliteDb, _>`
//! - `SqliteDb::open(path: &Path) -> Result<SqliteDb, _>` (enables WAL + Pi PRAGMAs)
//! - `Migration { version: u32, name: &'static str, sql: &'static str }`
//! - `SqliteDb::run_migrations(&self, migrations: &[Migration]) -> Result<_, _>`
//! - `SqliteDb::with_transaction<T, F>(&self, f: F) -> Result<T, _>`
//! - `tx.execute_batch(sql: &str) -> Result<(), _>`
//! - `SqliteDb::query_i64(&self, sql: &str) -> Result<i64, _>`
//! - `SqliteDb::query_string(&self, sql: &str) -> Result<String, _>`

use sqlite_core::{Migration, SqliteDb};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDbPath {
    path: PathBuf,
}

impl TempDbPath {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("zephyr_sqlite_core_{label}_{pid}_{nanos}.db"));
        Self { path }
    }
}

impl Drop for TempDbPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let wal = PathBuf::from(format!("{}-wal", self.path.display()));
        let shm = PathBuf::from(format!("{}-shm", self.path.display()));
        let _ = std::fs::remove_file(wal);
        let _ = std::fs::remove_file(shm);
    }
}

const MIGRATION_V1: Migration = Migration {
    version: 1,
    name: "create_items",
    sql: "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);",
};

const MIGRATION_V2: Migration = Migration {
    version: 2,
    name: "add_items_active",
    sql: "ALTER TABLE items ADD COLUMN active INTEGER NOT NULL DEFAULT 1;",
};

#[test]
fn open_in_memory_sets_busy_timeout_and_pi_pragmas() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");

    let busy_timeout = db
        .query_i64("PRAGMA busy_timeout;")
        .expect("query busy_timeout pragma");
    assert_eq!(busy_timeout, 3000, "Pi PRAGMA busy_timeout must be 3000ms");

    let mmap_size = db
        .query_i64("PRAGMA mmap_size;")
        .expect("query mmap_size pragma");
    assert_eq!(mmap_size, 0, "Pi PRAGMA mmap_size must be 0");
}

#[test]
fn open_file_enables_wal_mode_and_busy_timeout() {
    let temp = TempDbPath::new("wal");
    let db = SqliteDb::open(&temp.path).expect("open file database should succeed");

    let journal_mode = db
        .query_string("PRAGMA journal_mode;")
        .expect("query journal_mode pragma");
    assert_eq!(
        journal_mode.to_ascii_lowercase(),
        "wal",
        "file database must enable WAL journal mode"
    );

    let busy_timeout = db
        .query_i64("PRAGMA busy_timeout;")
        .expect("query busy_timeout pragma");
    assert_eq!(busy_timeout, 3000, "Pi PRAGMA busy_timeout must be 3000ms");
}

#[test]
fn run_migrations_applies_in_order_and_is_idempotent() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    let migrations = [MIGRATION_V1, MIGRATION_V2];

    db.run_migrations(&migrations)
        .expect("first run_migrations should succeed");
    db.run_migrations(&migrations)
        .expect("second run_migrations must be idempotent");

    db.with_transaction(|tx| {
        tx.execute_batch("INSERT INTO items (id, name) VALUES (1, 'alpha');")?;
        Ok(())
    })
    .expect("insert into migrated table should succeed");

    let active = db
        .query_i64("SELECT active FROM items WHERE id = 1;")
        .expect("query migrated column");
    assert_eq!(active, 1, "column added by migration v2 should default to 1");
}

#[test]
fn run_migrations_applies_only_newer_versions_incrementally() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");

    db.run_migrations(&[MIGRATION_V1])
        .expect("apply migration v1");
    db.with_transaction(|tx| {
        tx.execute_batch("INSERT INTO items (id, name) VALUES (1, 'seed');")?;
        Ok(())
    })
    .expect("insert seed row after v1");

    db.run_migrations(&[MIGRATION_V1, MIGRATION_V2])
        .expect("apply migration v2 without re-running v1");

    let active = db
        .query_i64("SELECT active FROM items WHERE id = 1;")
        .expect("query active column on pre-existing row");
    assert_eq!(active, 1);
}

#[test]
fn run_migrations_rejects_non_monotonic_or_duplicate_versions() {
    let db_dup = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    assert!(
        db_dup.run_migrations(&[MIGRATION_V1, MIGRATION_V1]).is_err(),
        "duplicate migration versions must be rejected"
    );

    let db_order = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    assert!(
        db_order
            .run_migrations(&[MIGRATION_V2, MIGRATION_V1])
            .is_err(),
        "decreasing (non-monotonic) migration versions must be rejected"
    );
}

#[test]
fn with_transaction_commits_on_ok() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    db.run_migrations(&[MIGRATION_V1])
        .expect("apply migration v1");

    db.with_transaction(|tx| {
        tx.execute_batch("INSERT INTO items (id, name) VALUES (1, 'alpha');")?;
        tx.execute_batch("INSERT INTO items (id, name) VALUES (2, 'beta');")?;
        Ok(())
    })
    .expect("transaction returning Ok should commit");

    let count = db
        .query_i64("SELECT COUNT(*) FROM items;")
        .expect("count committed rows");
    assert_eq!(count, 2, "both rows inserted inside Ok tx must persist");
}

#[test]
fn with_transaction_rolls_back_on_err() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    db.run_migrations(&[MIGRATION_V1])
        .expect("apply migration v1");

    db.with_transaction(|tx| {
        tx.execute_batch("INSERT INTO items (id, name) VALUES (1, 'baseline');")?;
        Ok(())
    })
    .expect("baseline commit should succeed");

    let res: Result<(), _> = db.with_transaction(|tx| {
        tx.execute_batch("INSERT INTO items (id, name) VALUES (2, 'ghost');")?;
        tx.execute_batch("INSERT INTO nonexistent_table (id) VALUES (99);")?;
        Ok(())
    });
    assert!(res.is_err(), "failing statement must fail the transaction");

    let count = db
        .query_i64("SELECT COUNT(*) FROM items;")
        .expect("count rows after rollback");
    assert_eq!(
        count, 1,
        "row inserted before error inside tx must be rolled back"
    );
}
