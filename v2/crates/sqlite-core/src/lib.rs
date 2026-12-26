//! Sole `rusqlite` wrapper for Zephyr v2 (Law 3).
//!
//! Provides connection opening with Pi-tuned PRAGMAs, WAL mode for file-backed
//! databases, monotonic schema migrations, and atomic transactions.

use rusqlite::{params, Connection};
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

const PI_BUSY_TIMEOUT_MS: u32 = 3000;
const PI_CACHE_SIZE_KIB: i32 = -8192;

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
