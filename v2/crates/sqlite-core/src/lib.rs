//! Sole `rusqlite` wrapper for Zephyr v2 (Law 3).
//!
//! Provides connection opening with Pi-tuned PRAGMAs, WAL mode for file-backed
//! databases, monotonic schema migrations, and atomic transactions.

use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{params, params_from_iter, Connection, OpenFlags, ToSql};
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

const PI_BUSY_TIMEOUT_MS: u32 = 3000;
const PI_CACHE_SIZE_KIB: i32 = -8192;

/// Owned SQL scalar value that avoids leaking `rusqlite` types in public APIs.
#[derive(Debug, Clone, PartialEq)]
pub enum SqlValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

struct SqlParam<'a>(&'a SqlValue);

impl ToSql for SqlParam<'_> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        match self.0 {
            SqlValue::Null => Ok(ToSqlOutput::Owned(rusqlite::types::Value::Null)),
            SqlValue::Integer(v) => Ok(ToSqlOutput::Owned(rusqlite::types::Value::Integer(*v))),
            SqlValue::Real(v) => Ok(ToSqlOutput::Owned(rusqlite::types::Value::Real(*v))),
            SqlValue::Text(s) => Ok(ToSqlOutput::Borrowed(ValueRef::Text(s.as_bytes()))),
            SqlValue::Blob(b) => Ok(ToSqlOutput::Borrowed(ValueRef::Blob(b.as_slice()))),
        }
    }
}

fn sql_value_from_ref(val: ValueRef<'_>) -> SqlValue {
    match val {
        ValueRef::Null => SqlValue::Null,
        ValueRef::Integer(v) => SqlValue::Integer(v),
        ValueRef::Real(v) => SqlValue::Real(v),
        ValueRef::Text(bytes) => SqlValue::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => SqlValue::Blob(bytes.to_vec()),
    }
}

/// Error returned by [`SqliteDb`] operations.
#[derive(Debug)]
pub enum SqliteError {
    /// Underlying SQLite error from `rusqlite`.
    Rusqlite(rusqlite::Error),
    /// Internal connection mutex was poisoned.
    LockPoisoned,
    /// Two migrations in a slice share the same version number.
    DuplicateMigrationVersion { version: u32, name: &'static str },
    /// Migrations in a slice are not ordered strictly monotonically.
    NonMonotonicMigrationOrder {
        previous: u32,
        current: u32,
        name: &'static str,
    },
}

impl fmt::Display for SqliteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rusqlite(err) => write!(f, "sqlite error: {err}"),
            Self::LockPoisoned => write!(f, "sqlite connection mutex poisoned"),
            Self::DuplicateMigrationVersion { version, name } => {
                write!(f, "duplicate migration version {version} ({name})")
            }
            Self::NonMonotonicMigrationOrder {
                previous,
                current,
                name,
            } => write!(
                f,
                "non-monotonic migration order: version {current} ({name}) follows {previous}"
            ),
        }
    }
}

impl Error for SqliteError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Rusqlite(err) => Some(err),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for SqliteError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Rusqlite(err)
    }
}

/// A versioned schema migration applied in strictly increasing version order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Active transaction handle passed to [`SqliteDb::with_transaction`].
pub struct SqliteTx<'a> {
    conn: &'a Connection,
}

impl SqliteTx<'_> {
    /// Execute a batch of SQL statements inside the active transaction.
    pub fn execute_batch(&self, sql: &str) -> Result<(), SqliteError> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }

    /// Execute a parameterized SQL statement inside the active transaction.
    /// Returns the number of modified rows.
    pub fn execute(&self, sql: &str, params: &[SqlValue]) -> Result<usize, SqliteError> {
        let changed = self
            .conn
            .execute(sql, params_from_iter(params.iter().map(SqlParam)))?;
        Ok(changed)
    }
}

/// Thread-safe SQLite database handle enforcing Pi PRAGMAs and Law 3 isolation.
pub struct SqliteDb {
    conn: Mutex<Connection>,
}

impl SqliteDb {
    /// Open an in-memory SQLite database configured with Pi PRAGMAs.
    pub fn open_in_memory() -> Result<Self, SqliteError> {
        let conn = Connection::open_in_memory()?;
        apply_pi_pragmas(&conn, false)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Open (or create) a file-backed SQLite database with WAL mode and Pi PRAGMAs.
    pub fn open(path: &Path) -> Result<Self, SqliteError> {
        let conn = Connection::open(path)?;
        apply_pi_pragmas(&conn, true)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Open an existing SQLite database in read-only mode with Pi PRAGMAs.
    ///
    /// When no `-wal` sidecar exists, opens with `mode=ro&immutable=1` so SQLite
    /// never creates `-wal`/`-shm` sidecars on a WAL-flagged database file.
    pub fn open_read_only(path: &Path) -> Result<Self, SqliteError> {
        let wal_exists = path
            .file_name()
            .map(|n| path.with_file_name(format!("{}-wal", n.to_string_lossy())).exists())
            .unwrap_or(false);
        let conn = if wal_exists {
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            Connection::open_with_flags(path, flags)?
        } else {
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let uri = format!("file:{}?mode=ro&immutable=1", uri_encode_path(path));
            Connection::open_with_flags(&uri, flags)?
        };
        conn.execute_batch(&format!(
            "PRAGMA query_only = ON;
             PRAGMA busy_timeout = {PI_BUSY_TIMEOUT_MS};
             PRAGMA mmap_size = 0;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = {PI_CACHE_SIZE_KIB};"
        ))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Validate and apply pending migrations in order. Returns the number applied.
    pub fn run_migrations(&self, migrations: &[Migration]) -> Result<usize, SqliteError> {
        validate_migrations(migrations)?;

        let mut conn = self.lock()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS _schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL
            );",
        )?;

        let mut max_applied: Option<u32> = conn.query_row(
            "SELECT MAX(version) FROM _schema_migrations;",
            [],
            |row| row.get(0),
        )?;

        let mut applied = 0usize;
        for migration in migrations {
            let already_applied: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM _schema_migrations WHERE version = ?1);",
                params![migration.version],
                |row| row.get(0),
            )?;
            if already_applied {
                continue;
            }

            if let Some(prev) = max_applied {
                if migration.version <= prev {
                    return Err(SqliteError::NonMonotonicMigrationOrder {
                        previous: prev,
                        current: migration.version,
                        name: migration.name,
                    });
                }
            }

            let tx = conn.transaction()?;
            tx.execute_batch(migration.sql)?;
            tx.execute(
                "INSERT INTO _schema_migrations (version, name) VALUES (?1, ?2);",
                params![migration.version, migration.name],
            )?;
            tx.commit()?;
            max_applied = Some(migration.version);
            applied += 1;
        }

        Ok(applied)
    }

    /// Run a closure inside an atomic transaction. Commits on `Ok`, rolls back on `Err`.
    pub fn with_transaction<T, F>(&self, f: F) -> Result<T, SqliteError>
    where
        F: FnOnce(&SqliteTx<'_>) -> Result<T, SqliteError>,
    {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let result = {
            let wrapper = SqliteTx { conn: &tx };
            f(&wrapper)
        };

        match result {
            Ok(value) => {
                tx.commit()?;
                Ok(value)
            }
            Err(err) => {
                let _ = tx.rollback();
                Err(err)
            }
        }
    }

    /// Execute a parameterized query and collect all rows as owned [`SqlValue`] vectors.
    pub fn query_rows(
        &self,
        sql: &str,
        params: &[SqlValue],
    ) -> Result<Vec<Vec<SqlValue>>, SqliteError> {
        let mut out = Vec::new();
        self.query_each(sql, params, |row| {
            out.push(row.to_vec());
            Ok(())
        })?;
        Ok(out)
    }

    /// Stream rows from a parameterized query without buffering the full result set.
    pub fn query_each<F>(&self, sql: &str, params: &[SqlValue], mut f: F) -> Result<(), SqliteError>
    where
        F: FnMut(&[SqlValue]) -> Result<(), SqliteError>,
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(sql)?;
        let col_count = stmt.column_count();
        let mut rows = stmt.query(params_from_iter(params.iter().map(SqlParam)))?;
        let mut row_buf = Vec::with_capacity(col_count);
        while let Some(row) = rows.next()? {
            row_buf.clear();
            for idx in 0..col_count {
                row_buf.push(sql_value_from_ref(row.get_ref(idx)?));
            }
            f(&row_buf)?;
        }
        Ok(())
    }

    /// Return `true` when the bundled SQLite build includes FTS5 support.
    pub fn has_fts5(&self) -> Result<bool, SqliteError> {
        let count = self.query_i64(
            "SELECT COUNT(*) FROM pragma_compile_options WHERE compile_options = 'ENABLE_FTS5';",
        )?;
        Ok(count > 0)
    }

    /// Execute a query returning a single `i64` column value from the first row.
    pub fn query_i64(&self, sql: &str) -> Result<i64, SqliteError> {
        let conn = self.lock()?;
        let value = conn.query_row(sql, [], |row| row.get(0))?;
        Ok(value)
    }

    /// Execute a query returning a single `String` column value from the first row.
    pub fn query_string(&self, sql: &str) -> Result<String, SqliteError> {
        let conn = self.lock()?;
        let value = conn.query_row(sql, [], |row| row.get(0))?;
        Ok(value)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, SqliteError> {
        self.conn.lock().map_err(|_| SqliteError::LockPoisoned)
    }
}

fn validate_migrations(migrations: &[Migration]) -> Result<(), SqliteError> {
    let mut previous: Option<u32> = None;
    for migration in migrations {
        if let Some(prev) = previous {
            if migration.version == prev {
                return Err(SqliteError::DuplicateMigrationVersion {
                    version: migration.version,
                    name: migration.name,
                });
            }
            if migration.version < prev {
                return Err(SqliteError::NonMonotonicMigrationOrder {
                    previous: prev,
                    current: migration.version,
                    name: migration.name,
                });
            }
        }
        previous = Some(migration.version);
    }
    Ok(())
}

fn apply_pi_pragmas(conn: &Connection, enable_wal: bool) -> Result<(), SqliteError> {
    let pragmas = if enable_wal {
        format!(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = {PI_BUSY_TIMEOUT_MS};
             PRAGMA mmap_size = 0;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = {PI_CACHE_SIZE_KIB};"
        )
    } else {
        format!(
            "PRAGMA busy_timeout = {PI_BUSY_TIMEOUT_MS};
             PRAGMA mmap_size = 0;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = {PI_CACHE_SIZE_KIB};"
        )
    };
    conn.execute_batch(&pragmas)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_migrations_rejects_unapplied_version_below_max_applied() {
        let db = SqliteDb::open_in_memory().expect("open_in_memory should succeed");
        let v1 = Migration {
            version: 1,
            name: "v1_out_of_order",
            sql: "CREATE TABLE v1_should_not_exist (id INTEGER PRIMARY KEY);",
        };
        let v2 = Migration {
            version: 2,
            name: "v2_initial",
            sql: "CREATE TABLE v2_marker (id INTEGER PRIMARY KEY);",
        };

        assert_eq!(db.run_migrations(&[v2]).expect("apply v2"), 1);

        let err_slice = db
            .run_migrations(&[v1, v2])
            .expect_err("passing [v1, v2] after v2 must fail");
        assert!(matches!(
            err_slice,
            SqliteError::NonMonotonicMigrationOrder {
                previous: 2,
                current: 1,
                name: "v1_out_of_order",
            }
        ));

        let err_single = db
            .run_migrations(&[v1])
            .expect_err("passing [v1] after v2 must fail");
        assert!(matches!(
            err_single,
            SqliteError::NonMonotonicMigrationOrder {
                previous: 2,
                current: 1,
                name: "v1_out_of_order",
            }
        ));

        let v1_table_count = db
            .query_i64(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'v1_should_not_exist';",
            )
            .expect("query sqlite_master");
        assert_eq!(v1_table_count, 0, "v1 SQL must not have been executed");

        let v1_recorded = db
            .query_i64("SELECT COUNT(*) FROM _schema_migrations WHERE version = 1;")
            .expect("query _schema_migrations");
        assert_eq!(v1_recorded, 0, "v1 must not be recorded in _schema_migrations");
    }
}
fn uri_encode_path(path: &Path) -> String {
    let mut out = String::new();
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
