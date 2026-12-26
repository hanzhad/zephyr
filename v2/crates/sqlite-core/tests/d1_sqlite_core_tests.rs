//! Acceptance tests for Wave 1 slice D1 (`sqlite-core`).

use sqlite_core::{SqlValue, SqliteDb};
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
        let path = std::env::temp_dir().join(format!("sqlite_core_d1_{label}_{pid}_{nanos}.db"));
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

#[test]
fn sql_value_round_trips_all_five_variants_via_tx_execute_and_query_rows() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    db.with_transaction(|tx| {
        tx.execute_batch(
            "CREATE TABLE items (
                id INTEGER PRIMARY KEY,
                nullable_col TEXT,
                int_col INTEGER,
                real_col REAL,
                text_col TEXT,
                blob_col BLOB
            );",
        )?;
        let changed = tx.execute(
            "INSERT INTO items (id, nullable_col, int_col, real_col, text_col, blob_col)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6);",
            &[
                SqlValue::Integer(1),
                SqlValue::Null,
                SqlValue::Integer(-42),
                SqlValue::Real(3.5),
                SqlValue::Text("hello".to_owned()),
                SqlValue::Blob(vec![0xDE, 0xAD, 0xBE, 0xEF]),
            ],
        )?;
        assert_eq!(changed, 1);
        Ok(())
    })
    .expect("tx insert should succeed");

    let rows = db
        .query_rows(
            "SELECT nullable_col, int_col, real_col, text_col, blob_col FROM items WHERE id = ?1;",
            &[SqlValue::Integer(1)],
        )
        .expect("query_rows should succeed");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0],
        vec![
            SqlValue::Null,
            SqlValue::Integer(-42),
            SqlValue::Real(3.5),
            SqlValue::Text("hello".to_owned()),
            SqlValue::Blob(vec![0xDE, 0xAD, 0xBE, 0xEF]),
        ]
    );
}

#[test]
fn query_each_streams_parameterized_rows_in_order() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    db.with_transaction(|tx| {
        tx.execute_batch("CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT NOT NULL);")?;
        for (id, title) in [(1_i64, "alpha"), (2, "beta"), (3, "gamma")] {
            tx.execute(
                "INSERT INTO tracks (id, title) VALUES (?1, ?2);",
                &[SqlValue::Integer(id), SqlValue::Text(title.to_owned())],
            )?;
        }
        Ok(())
    })
    .expect("seed tracks");

    let mut seen = Vec::new();
    db.query_each(
        "SELECT id, title FROM tracks WHERE id >= ?1 ORDER BY id ASC;",
        &[SqlValue::Integer(2)],
        |row| {
            seen.push(row.to_vec());
            Ok(())
        },
    )
    .expect("query_each should succeed");

    assert_eq!(
        seen,
        vec![
            vec![SqlValue::Integer(2), SqlValue::Text("beta".to_owned())],
            vec![SqlValue::Integer(3), SqlValue::Text("gamma".to_owned())],
        ]
    );
}

#[test]
fn open_read_only_sets_pragmas_and_rejects_writes() {
    let temp = TempDbPath::new("ro");
    {
        let rw = SqliteDb::open(&temp.path).expect("open rw db");
        rw.with_transaction(|tx| {
            tx.execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);")?;
            tx.execute(
                "INSERT INTO notes (id, body) VALUES (?1, ?2);",
                &[SqlValue::Integer(1), SqlValue::Text("immutable".to_owned())],
            )?;
            Ok(())
        })
        .expect("seed rw db");
    }

    let ro = SqliteDb::open_read_only(&temp.path).expect("open_read_only should succeed");

    let query_only = ro
        .query_i64("PRAGMA query_only;")
        .expect("query query_only pragma");
    assert_eq!(query_only, 1, "PRAGMA query_only must be ON");

    let busy_timeout = ro
        .query_i64("PRAGMA busy_timeout;")
        .expect("query busy_timeout pragma");
    assert_eq!(busy_timeout, 3000, "PRAGMA busy_timeout must be 3000ms");

    let rows = ro
        .query_rows(
            "SELECT body FROM notes WHERE id = ?1;",
            &[SqlValue::Integer(1)],
        )
        .expect("read query on read-only db should succeed");
    assert_eq!(rows, vec![vec![SqlValue::Text("immutable".to_owned())]]);

    let write_res = ro.with_transaction(|tx| {
        tx.execute(
            "INSERT INTO notes (id, body) VALUES (?1, ?2);",
            &[SqlValue::Integer(2), SqlValue::Text("forbidden".to_owned())],
        )?;
        Ok(())
    });
    assert!(write_res.is_err(), "read-only db must reject write statements");
}

#[test]
fn bundled_sqlite_supports_fts5() {
    let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
    assert!(
        db.has_fts5().expect("has_fts5 check should succeed"),
        "bundled sqlite must enable FTS5"
    );

    db.with_transaction(|tx| {
        tx.execute_batch("CREATE VIRTUAL TABLE docs_fts USING fts5(title, body);")?;
        tx.execute(
            "INSERT INTO docs_fts (title, body) VALUES (?1, ?2);",
            &[
                SqlValue::Text("rust".to_owned()),
                SqlValue::Text("fast reliable media catalog".to_owned()),
            ],
        )?;
        Ok(())
    })
    .expect("create and populate FTS5 virtual table");

    let hits = db
        .query_rows(
            "SELECT title FROM docs_fts WHERE docs_fts MATCH ?1;",
            &[SqlValue::Text("catalog".to_owned())],
        )
        .expect("FTS5 MATCH query should succeed");
    assert_eq!(hits, vec![vec![SqlValue::Text("rust".to_owned())]]);
}