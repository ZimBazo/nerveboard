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
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    /// Stable server base URL without credentials or tokens. Matched verbatim.
    pub server: String,
    /// The authenticated user's ID on this server.
    pub user_id: Uuid,
    pub page_id: Uuid,
}

/// One pending task request per scoped note and team. The creator owns the
/// payload format. Neither credentials nor a server response belong here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueCreation {
    pub space_id: Uuid,
    pub request_id: Uuid,
    pub payload: String,
}

/// Clones share one SQLite connection. Other processes may open the same file.
#[derive(Clone)]
pub struct Outbox {
    db: Arc<Mutex<Connection>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StoredChange {
    pub id: Uuid,
    pub update: Vec<u8>,
    pub rejected: bool,
}

/// One consistent disk read. A new snapshot or an explicit rejection decision
/// changes the scoped version. ACK, reject and draft writes do not.
#[derive(Debug, PartialEq, Eq)]
pub struct LocalState {
    scope: Scope,
    pub changes: Vec<StoredChange>,
    pub snapshot: Option<LocalSnapshot>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LocalSnapshot {
    pub version: Uuid,
    pub bytes: Vec<u8>,
    pub draft: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub enum RejectionDecision {
    /// Clear only the first packet's refusal. Normal recovery still gates replay.
    RetryHead,
    /// Remove the entire reviewed FIFO, keeping its snapshot and saved draft.
    DiscardQueue,
}

/// Local profile shared by the desktop preferences and pending changes.
pub fn data_dir() -> Result<PathBuf> {
    env::var_os("NERVEBOARD_DATA_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Nervboard")))
        .context("Could not locate the local Nervboard data directory")
}

/// V1 profile overview. Readable drafts live in SQLite, not legacy text files.
pub struct BlockProfileStatus {
    pub pending: i64,
    pub drafts: Vec<(Uuid, String)>,
}

impl Outbox {
    pub fn block_profile_status(&self, server: &str, user_id: Uuid) -> Result<BlockProfileStatus> {
        let db = self.connection()?;
        let transaction = db.unchecked_transaction()?;
        let pending = transaction.query_row(
            "SELECT COUNT(*) FROM outbox WHERE server=?1 AND user_id=?2",
            (server, user_id),
            |row| row.get(0),
        )?;
        let drafts = {
            let mut stmt = transaction.prepare(
                "SELECT page_id, draft FROM outbox_local WHERE server=?1 AND user_id=?2 AND draft IS NOT NULL ORDER BY page_id",
            )?;
            stmt.query_map((server, user_id), |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        transaction.commit()?;
        Ok(BlockProfileStatus { pending, drafts })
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
                  seq INTEGER PRIMARY KEY REFERENCES outbox(seq)
             ) STRICT;
             CREATE TABLE IF NOT EXISTS outbox_local (
                 server TEXT NOT NULL,
                 user_id BLOB NOT NULL,
                 page_id BLOB NOT NULL,
                 version BLOB NOT NULL,
                 snapshot BLOB NOT NULL,
                 draft TEXT,
                 PRIMARY KEY (server, user_id, page_id)
             ) STRICT;
             CREATE TABLE IF NOT EXISTS outbox_issue_creation (
                 server TEXT NOT NULL,
                 user_id BLOB NOT NULL,
                 page_id BLOB NOT NULL,
                 space_id BLOB NOT NULL,
                 request_id BLOB NOT NULL,
                 payload TEXT NOT NULL,
                 PRIMARY KEY (server, user_id, page_id, space_id)
             ) STRICT;",
        )?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
        })
    }

    pub fn issue_creation(&self, scope: &Scope, space_id: Uuid) -> Result<Option<IssueCreation>> {
        Ok(self
            .connection()?
            .query_row(
                "SELECT request_id,payload FROM outbox_issue_creation
             WHERE server=?1 AND user_id=?2 AND page_id=?3 AND space_id=?4",
                (&scope.server, scope.user_id, scope.page_id, space_id),
                |row| {
                    Ok(IssueCreation {
                        space_id,
                        request_id: row.get(0)?,
                        payload: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Never overwrite another editor's intent. A retry checks the original row
    /// without recreating one already consumed by a concurrent insertion.
    pub fn prepare_issue_creation(
        &self,
        scope: &Scope,
        request: &IssueCreation,
        retry: bool,
    ) -> Result<()> {
        if retry {
            ensure!(
                self.issue_creation(scope, request.space_id)?.as_ref() == Some(request),
                "Task request changed; reopen the note"
            );
        } else {
            self.connection()?.execute(
                "INSERT INTO outbox_issue_creation (server,user_id,page_id,space_id,request_id,payload)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                (&scope.server, scope.user_id, scope.page_id, request.space_id, request.request_id, &request.payload),
            )?;
        }
        Ok(())
    }

    pub fn finish_issue_creation(&self, scope: &Scope, request: &IssueCreation) -> Result<()> {
        Self::remove_issue_creation(&*self.connection()?, scope, request)
    }

    fn remove_issue_creation(
        db: &Connection,
        scope: &Scope,
        request: &IssueCreation,
    ) -> Result<()> {
        let removed = db.execute(
            "DELETE FROM outbox_issue_creation
             WHERE server=?1 AND user_id=?2 AND page_id=?3 AND space_id=?4 AND request_id=?5 AND payload=?6",
            (&scope.server, scope.user_id, scope.page_id, request.space_id, request.request_id, &request.payload),
        )?;
        ensure!(removed == 1, "Task request changed; reopen the note");
        Ok(())
    }

    fn insert_change(
        tx: &Transaction<'_>,
        scope: &Scope,
        change_id: Uuid,
        update: &[u8],
    ) -> Result<bool> {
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
        Ok(inserted != 0)
    }

    /// Commit the original packet AND the complete local state after that
    /// command in one FULL-synchronous SQLite transaction. No sidecar file.
    /// The caller owns schema validation and must include every accepted command
    /// through this packet, including commands queued before an editor pause.
    ///
    /// `expected` comes from restore_local/the previous successful enqueue.
    /// A stale writer cannot replace a newer snapshot. An existing queue without
    /// a local snapshot cannot be adopted; it belongs to the old disk contract.
    pub fn enqueue_with_snapshot(
        &self,
        scope: &Scope,
        change_id: Uuid,
        update: &[u8],
        snapshot: &[u8],
        expected: Option<Uuid>,
    ) -> Result<Uuid> {
        self.enqueue_change(scope, change_id, update, snapshot, expected, None)
    }

    /// Transfer ownership to the exact link packet atomically. After a crash
    /// either the request can be retried or the FIFO owns delivery, never both.
    pub fn enqueue_change(
        &self,
        scope: &Scope,
        change_id: Uuid,
        update: &[u8],
        snapshot: &[u8],
        expected: Option<Uuid>,
        creation: Option<&IssueCreation>,
    ) -> Result<Uuid> {
        let mut db = self.connection()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = Self::local_version(&tx, scope)?;
        ensure!(
            current == expected,
            "Stale local snapshot version; restore this scope before writing"
        );
        if current.is_none() {
            let count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM outbox WHERE server=?1 AND user_id=?2 AND page_id=?3",
                (&scope.server, scope.user_id, scope.page_id),
                |row| row.get(0),
            )?;
            ensure!(count == 0, "Existing queue has no matching local snapshot");
        }
        if !Self::insert_change(&tx, scope, change_id, update)? {
            let current =
                Self::local_snapshot(&tx, scope)?.context("Queued packet has no local snapshot")?;
            ensure!(
                current.bytes == snapshot,
                "Retry would replace the local snapshot"
            );
            return Ok(current.version);
        }
        if let Some(request) = creation {
            Self::remove_issue_creation(&tx, scope, request)?;
        }
        let version = Uuid::now_v7();
        tx.execute(
            "INSERT INTO outbox_local (server,user_id,page_id,version,snapshot) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(server,user_id,page_id) DO UPDATE SET version=excluded.version, snapshot=excluded.snapshot, draft=NULL",
            (&scope.server, scope.user_id, scope.page_id, version, snapshot),
        )?;
        tx.commit()?;
        Ok(version)
    }

    fn local_snapshot(db: &Connection, scope: &Scope) -> Result<Option<LocalSnapshot>> {
        Ok(db.query_row(
            "SELECT version,snapshot,draft FROM outbox_local WHERE server=?1 AND user_id=?2 AND page_id=?3",
            (&scope.server, scope.user_id, scope.page_id),
            |row| Ok(LocalSnapshot { version: row.get(0)?, bytes: row.get(1)?, draft: row.get(2)? }),
        ).optional()?)
    }

    fn local_version(db: &Connection, scope: &Scope) -> Result<Option<Uuid>> {
        Ok(db
            .query_row(
                "SELECT version FROM outbox_local WHERE server=?1 AND user_id=?2 AND page_id=?3",
                (&scope.server, scope.user_id, scope.page_id),
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Read FIFO and its local snapshot from the same SQLite read transaction.
    pub fn restore_local(&self, scope: &Scope) -> Result<LocalState> {
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        let state = Self::read_local(&tx, scope)?;
        tx.commit()?;
        Ok(state)
    }

    fn read_local(tx: &Transaction<'_>, scope: &Scope) -> Result<LocalState> {
        Ok(LocalState {
            scope: scope.clone(),
            changes: Self::restore_changes(tx, scope)?,
            snapshot: Self::local_snapshot(tx, scope)?,
        })
    }

    /// Apply an explicit user decision to the exact restore_local result reviewed
    /// after the writer paused. Never refresh a stale decision automatically.
    /// Both choices invalidate old writers; reopen from a fresh server snapshot
    /// and restore_local before editing or sending anything.
    pub fn resolve_rejection(
        &self,
        scope: &Scope,
        expected: &LocalState,
        decision: RejectionDecision,
    ) -> Result<()> {
        let mut db = self.connection()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            Self::read_local(&tx, scope)? == *expected,
            "Stale rejection decision; review the local queue again"
        );
        let head = expected
            .changes
            .first()
            .filter(|change| change.rejected)
            .context("Expected a rejected queue head")?;
        let snapshot = expected
            .snapshot
            .as_ref()
            .context("Missing local snapshot")?;
        match decision {
            RejectionDecision::RetryHead => {
                let cleared = tx.execute(
                    "DELETE FROM outbox_recovery WHERE seq = (SELECT seq FROM outbox
                     WHERE server=?1 AND user_id=?2 AND page_id=?3 AND change_id=?4)",
                    (&scope.server, scope.user_id, scope.page_id, head.id),
                )?;
                ensure!(cleared == 1, "Could not clear the head refusal");
            }
            RejectionDecision::DiscardQueue => {
                ensure!(snapshot.draft.is_some(), "Discard requires a saved draft");
                let key = (&scope.server, scope.user_id, scope.page_id);
                tx.execute(
                    "DELETE FROM outbox_recovery WHERE seq IN (SELECT seq FROM outbox
                     WHERE server=?1 AND user_id=?2 AND page_id=?3)",
                    key,
                )?;
                let removed = tx.execute(
                    "DELETE FROM outbox WHERE server=?1 AND user_id=?2 AND page_id=?3",
                    key,
                )?;
                ensure!(
                    removed == expected.changes.len(),
                    "Incomplete queue discard"
                );
            }
        }
        // A second refusal can recreate the exact FIFO the user reviewed.
        let changed = tx.execute(
            "UPDATE outbox_local SET version=?4 WHERE server=?1 AND user_id=?2 AND page_id=?3",
            (&scope.server, scope.user_id, scope.page_id, Uuid::now_v7()),
        )?;
        ensure!(changed == 1, "Could not advance the local snapshot version");
        tx.commit()?;
        Ok(())
    }

    /// Save a readable export without retiring, rejecting or removing ANY
    /// packet. A newer snapshot invalidates the export; a stale export fails.
    pub fn save_draft(&self, scope: &Scope, version: Uuid, text: &str) -> Result<()> {
        let mut db = self.connection()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE outbox_local SET draft=?5 WHERE server=?1 AND user_id=?2 AND page_id=?3 AND version=?4",
            (&scope.server, scope.user_id, scope.page_id, version, text),
        )?;
        ensure!(changed == 1, "Stale or missing local snapshot for draft");
        tx.commit()?;
        Ok(())
    }

    /// A server rejection must survive a crash before we can fetch a fresh snapshot.
    /// Keep the original bytes in place. Only explicit retry can lift the barrier.
    pub fn reject(&self, scope: &Scope, id: Uuid) -> Result<()> {
        self.connection()?.execute(
            "INSERT OR IGNORE INTO outbox_recovery (seq)
             SELECT seq FROM outbox WHERE server = ?1 AND user_id = ?2 AND page_id = ?3 AND change_id = ?4",
            (&scope.server, scope.user_id, scope.page_id, id),
        )?;
        Ok(())
    }

    fn restore_changes(db: &Connection, scope: &Scope) -> Result<Vec<StoredChange>> {
        let mut stmt = db.prepare(
            "SELECT change_id, update_data, r.seq IS NOT NULL FROM outbox o
             LEFT JOIN outbox_recovery r ON r.seq = o.seq
              WHERE server = ?1 AND user_id = ?2 AND page_id = ?3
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_full_rolls_back_packet_and_snapshot() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("outbox.db");
        let queue = Outbox::open(&path)?;
        let scope = Scope {
            server: "https://synthetic.example".into(),
            user_id: Uuid::from_u128(1),
            page_id: Uuid::from_u128(2),
        };
        let version = queue.enqueue_with_snapshot(&scope, Uuid::now_v7(), &[1], &[11], None)?;
        queue.save_draft(&scope, version, "keep")?;
        let before = queue.restore_local(&scope)?;
        {
            let db = queue.connection()?;
            let pages: u32 = db.query_row("PRAGMA page_count", [], |row| row.get(0))?;
            // Real SQLITE_FULL, without filling the host disk or using chmod.
            db.pragma_update(None, "max_page_count", pages)?;
        }
        let error = queue
            .enqueue_with_snapshot(
                &scope,
                Uuid::now_v7(),
                &[2],
                &vec![42; 1024 * 1024],
                Some(version),
            )
            .unwrap_err();
        assert!(
            matches!(error.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::DiskFull)
        );
        assert_eq!(queue.restore_local(&scope)?, before);
        drop(queue);
        assert_eq!(Outbox::open(&path)?.restore_local(&scope)?, before);
        Ok(())
    }
}
