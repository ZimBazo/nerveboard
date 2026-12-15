//! Durable outgoing note updates. Run all operations on a background thread.
//! Enqueue before sending, replay pending updates with their original IDs, and
//! acknowledge each change only after the server confirms it.

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use rusqlite::Connection;
use uuid::Uuid;

#[derive(Clone)]
pub struct Scope {
    /// Stable server base URL without credentials or tokens. Matched verbatim.
    pub server: String,
    /// The authenticated user's ID on this server.
    pub user_id: Uuid,
    pub page_id: Uuid,
}

/// Clones share one SQLite connection. Other processes may open the same file.
#[derive(Clone)]
pub struct Outbox {
    db: Arc<Mutex<Connection>>,
}

impl Outbox {
    /// Open or create a local database file and its parent directory.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).context("Creating the outbox directory")?;
        }
        let db = Connection::open(path).context("Opening the outbox database")?;
        db.busy_timeout(Duration::from_secs(5))?;
        let mode: String = db.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        ensure!(mode == "wal", "SQLite WAL mode is unavailable");
        db.execute_batch(
            "PRAGMA synchronous = FULL;
             CREATE TABLE IF NOT EXISTS outbox (
                 seq INTEGER PRIMARY KEY,
                 server TEXT NOT NULL,
                 user_id BLOB NOT NULL,
                 page_id BLOB NOT NULL,
                 change_id BLOB NOT NULL,
                 update_data BLOB NOT NULL,
                 UNIQUE (server, user_id, page_id, change_id)
             ) STRICT;
             CREATE INDEX IF NOT EXISTS outbox_pending ON outbox (server, user_id, page_id, seq);",
        )?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
        })
    }

    /// Use `outbox.sqlite3` in `NERVEBOARD_DATA_DIR` or the local Nervboard data directory.
    pub fn at_default_path() -> Result<Self> {
        let dir = env::var_os("NERVEBOARD_DATA_DIR")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Nervboard")))
            .context("Could not locate the local Nervboard data directory")?;
        Self::open(&dir.join("outbox.sqlite3"))
    }

    /// Commit a change before returning. An identical retry keeps its place in the queue.
    pub fn enqueue(&self, scope: &Scope, change_id: Uuid, update: &[u8]) -> Result<()> {
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        let values = (
            &scope.server,
            scope.user_id,
            scope.page_id,
            change_id,
            update,
        );
        let inserted = tx.execute(
            "INSERT INTO outbox (server, user_id, page_id, change_id, update_data)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (server, user_id, page_id, change_id) DO NOTHING",
            values,
        )?;
        if inserted == 0 {
            let same: bool = tx.query_row(
                "SELECT update_data = ?5 FROM outbox
                 WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND change_id = ?4",
                values,
                |row| row.get(0),
            )?;
            ensure!(same, "Change ID already queued with different bytes");
        }
        tx.commit()?;
        Ok(())
    }

    /// Read in insertion order. Updates stay visible to every reader until acknowledged.
    pub fn pending(&self, scope: &Scope) -> Result<Vec<(Uuid, Vec<u8>)>> {
        let db = self.connection()?;
        let mut stmt = db.prepare(
            "SELECT change_id, update_data FROM outbox
             WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 ORDER BY seq",
        )?;
        let rows = stmt.query_map((&scope.server, scope.user_id, scope.page_id), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Remove one confirmed update. Repeated acknowledgements are harmless.
    pub fn ack(&self, scope: &Scope, change_id: Uuid) -> Result<()> {
        self.connection()?.execute(
            "DELETE FROM outbox
             WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND change_id = ?4",
            (&scope.server, scope.user_id, scope.page_id, change_id),
        )?;
        Ok(())
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>> {
        self.db.lock().map_err(|_| anyhow!("Outbox lock poisoned"))
    }
}
