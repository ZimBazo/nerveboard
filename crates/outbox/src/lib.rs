//! Durable outgoing note updates. Run all operations on a background thread.
//! Enqueue before sending, replay pending updates with their original IDs, and
//! acknowledge each change only after the server confirms it.

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use rusqlite::{Connection, OptionalExtension};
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
    directory: PathBuf,
}

pub struct StoredChange {
    pub id: Uuid,
    pub update: Vec<u8>,
    pub rejected: bool,
}

/// Local profile shared by the desktop preferences and pending changes.
pub fn data_dir() -> Result<PathBuf> {
    env::var_os("NERVEBOARD_DATA_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Nervboard")))
        .context("Could not locate the local Nervboard data directory")
}

pub struct ProfileStatus {
    pub pending: i64,
    pub drafts: Vec<(Uuid, PathBuf)>,
}

impl Outbox {
    /// Resolve drafts from the profile index, never by listing shared folders.
    pub fn profile_status(&self, server: &str, user_id: Uuid) -> Result<ProfileStatus> {
        let db = self.connection()?;
        let pending = db.query_row(
            "SELECT COUNT(*) FROM outbox o LEFT JOIN outbox_recovery r USING(seq)
            WHERE o.server=?1 AND o.user_id=?2 AND r.seq IS NULL",
            (server, user_id),
            |row| row.get(0),
        )?;
        let mut stmt=db.prepare("SELECT page_id, draft_id FROM outbox JOIN outbox_recovery USING(seq)
            WHERE server=?1 AND user_id=?2 AND draft_id IS NOT NULL GROUP BY page_id,draft_id ORDER BY MAX(seq) DESC")?;
        let rows = stmt.query_map((server, user_id), |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut drafts = Vec::new();
        for row in rows {
            let (page_id, id) = row?;
            let path = self.draft_path(
                &Scope {
                    server: server.to_owned(),
                    user_id,
                    page_id,
                },
                id,
            );
            if path.is_file() {
                drafts.push((page_id, path));
            }
        }
        Ok(ProfileStatus { pending, drafts })
    }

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
             CREATE INDEX IF NOT EXISTS outbox_pending ON outbox (server, user_id, page_id, seq);
             CREATE TABLE IF NOT EXISTS outbox_recovery (
                 seq INTEGER PRIMARY KEY REFERENCES outbox(seq),
                 draft_id BLOB
             ) STRICT;",
        )?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            directory: path.parent().unwrap_or_else(|| Path::new(".")).to_owned(),
        })
    }

    /// Use `outbox.sqlite3` in `NERVEBOARD_DATA_DIR` or the local Nervboard data directory.
    pub fn at_default_path() -> Result<Self> {
        let dir = data_dir()?;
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
             WHERE server = ?1 AND user_id = ?2 AND page_id = ?3
             AND seq NOT IN (SELECT seq FROM outbox_recovery) ORDER BY seq",
        )?;
        let rows = stmt.query_map((&scope.server, scope.user_id, scope.page_id), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A server rejection must survive a crash before we can fetch a fresh snapshot.
    /// Keep the original bytes in place, but never send this ID again.
    pub fn reject(&self, scope: &Scope, id: Uuid) -> Result<()> {
        self.connection()?.execute(
            "INSERT OR IGNORE INTO outbox_recovery (seq)
             SELECT seq FROM outbox WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND change_id = ?4",
            (&scope.server, scope.user_id, scope.page_id, id),
        )?;
        Ok(())
    }

    /// Replayable changes and rejections still needing a readable local draft.
    pub fn restore(&self, scope: &Scope) -> Result<Vec<StoredChange>> {
        let db = self.connection()?;
        let mut stmt = db.prepare(
            "SELECT change_id, update_data, r.seq IS NOT NULL FROM outbox o
             LEFT JOIN outbox_recovery r ON r.seq = o.seq
             WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND r.draft_id IS NULL
             ORDER BY o.seq",
        )?;
        let rows = stmt.query_map((&scope.server, scope.user_id, scope.page_id), |row| {
            Ok(StoredChange {
                id: row.get(0)?,
                update: row.get(1)?,
                rejected: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn draft_path(&self, scope: &Scope, id: Uuid) -> PathBuf {
        self.directory
            .join("drafts")
            .join(scope.user_id.to_string())
            .join(scope.page_id.to_string())
            .join(format!("{id}.txt"))
    }

    /// Flush a readable copy before retiring the affected updates together. The
    /// original CRDT bytes remain available even if the text could not be decoded.
    pub fn archive(&self, scope: &Scope, ids: &[Uuid], text: &str) -> Result<PathBuf> {
        ensure!(!ids.is_empty(), "No changes to archive");
        let draft = Uuid::now_v7();
        let path = self.draft_path(scope, draft);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut file = fs::File::create_new(&path)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        for id in ids {
            tx.execute(
                "INSERT INTO outbox_recovery (seq, draft_id)
                 SELECT seq, ?5 FROM outbox WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND change_id = ?4
                 ON CONFLICT(seq) DO UPDATE SET draft_id = excluded.draft_id WHERE draft_id IS NULL",
                (&scope.server, scope.user_id, scope.page_id, id, draft),
            )?;
        }
        tx.commit()?;
        Ok(path)
    }

    pub fn latest_draft(&self, scope: &Scope) -> Result<Option<PathBuf>> {
        let id = self
            .connection()?
            .query_row(
                "SELECT draft_id FROM outbox JOIN outbox_recovery USING(seq)
             WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND draft_id IS NOT NULL
             ORDER BY seq DESC LIMIT 1",
                (&scope.server, scope.user_id, scope.page_id),
                |row| row.get(0),
            )
            .optional()?;
        Ok(id
            .map(|id| self.draft_path(scope, id))
            .filter(|path| path.is_file()))
    }

    /// Remove one confirmed update. Repeated acknowledgements are harmless.
    pub fn ack(&self, scope: &Scope, change_id: Uuid) -> Result<()> {
        self.connection()?.execute(
            "DELETE FROM outbox
             WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND change_id = ?4
             AND seq NOT IN (SELECT seq FROM outbox_recovery)",
            (&scope.server, scope.user_id, scope.page_id, change_id),
        )?;
        Ok(())
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>> {
        self.db.lock().map_err(|_| anyhow!("Outbox lock poisoned"))
    }
}
