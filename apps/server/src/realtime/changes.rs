use nerveboard_core::{MAX_UPDATE_BYTES, ServerMessage};
use nerveboard_sync::{Error, blocks::merge_snapshot};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{Subscription, error, unauthorized};
use crate::{AppError, members::Scope, space_role};

impl Subscription {
    pub(super) async fn push(
        &self,
        change_id: Uuid,
        update: Vec<u8>,
    ) -> Result<ServerMessage, AppError> {
        self.authorized_page().await?;
        let user_id = self.user_id;
        let role = space_role(&self.state, user_id, self.space_id).await?;
        if !role.can_write() {
            return Ok(error("forbidden", "This page is read-only"));
        }
        if update.is_empty() || update.len() > MAX_UPDATE_BYTES {
            return Ok(error("invalid_update", "Invalid update size"));
        }

        let mut tx = self.state.pool.begin().await?;
        // Serialize writers per page. The subsequent deduplication query then
        // sees even a competing insert committed while we waited for the lock.
        let (current, archived): (Vec<u8>, bool) = sqlx::query_as(
            "SELECT snapshot, archived FROM pages WHERE id = $1 AND space_id = $2 FOR NO KEY UPDATE",
        )
        .bind(self.page_id)
        .bind(self.space_id)
        .fetch_one(&mut *tx)
        .await?;
        let existing: Option<(i64, Vec<u8>)> = sqlx::query_as(
            "SELECT revision, update_data FROM page_changes WHERE page_id = $1 AND change_id = $2",
        )
        .bind(self.page_id)
        .bind(change_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((revision, previous)) = existing {
            // Waiting for the page lock can outlive a session or write grant.
            // A duplicate ACK is still a push, not an authorization bypass.
            if !self.can_write(&mut tx).await? {
                return Ok(error("forbidden", "This page is read-only"));
            }
            if update != previous {
                return Ok(error("change_conflict", "Change ID has already been used"));
            }
            tx.commit().await?;
            // A reconnect may have missed the ACK, even if the new snapshot
            // includes this change. Only the requester needs another ACK.
            return Ok(ServerMessage::Applied {
                change_id,
                revision,
                update,
            });
        }
        if archived {
            return Ok(error("page_archived", "Page is archived"));
        }

        let (merged, update) =
            tokio::task::spawn_blocking(move || (merge_update(&current, &update), update))
                .await
                .map_err(|_| AppError::internal())?;
        let snapshot = match merged {
            Ok(snapshot) => snapshot,
            Err(refusal) => return Ok(refusal),
        };

        // Logout or a role change may have raced the lock wait or merge.
        // Lock both grants until commit without borrowing a second connection.
        if !self.can_write(&mut tx).await? {
            return Ok(error("forbidden", "This page is read-only"));
        }

        let revision = sqlx::query_scalar(
            "WITH saved AS (
                UPDATE pages SET snapshot = $2, revision = revision + 1 WHERE id = $1
                RETURNING revision
             )
             INSERT INTO page_changes (page_id, revision, change_id, author_id, update_data)
             SELECT $1, revision, $3, $4, $5 FROM saved RETURNING revision",
        )
        .bind(self.page_id)
        .bind(snapshot)
        .bind(change_id)
        .bind(user_id)
        .bind(&update)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;

        let applied = ServerMessage::Applied {
            change_id,
            revision,
            update,
        };
        let _ = self.state.events.send((self.page_id, applied.clone()));
        Ok(applied)
    }

    async fn can_write(&self, conn: &mut PgConnection) -> Result<bool, AppError> {
        if !Scope::Space
            .role(conn, self.user_id, self.space_id)
            .await?
            .can_write()
        {
            return Ok(false);
        }
        sqlx::query(
            "SELECT 1 FROM sessions WHERE token_hash = $1 AND user_id = $2
               AND expires_at > statement_timestamp() FOR SHARE",
        )
        .bind(self.session_hash.as_slice())
        .bind(self.user_id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(unauthorized)?;
        Ok(true)
    }
}

// The common merge checks both limits before returning a publishable snapshot.
// Checking its length afterwards would misclassify SnapshotTooLarge as invalid.
fn merge_update(current: &[u8], update: &[u8]) -> Result<Vec<u8>, ServerMessage> {
    merge_snapshot(current, update).map_err(|reason| match reason {
        Error::SnapshotTooLarge { .. } => error("page_full", "Page size limit reached"),
        _ => error("invalid_update", "Could not apply this update to the page"),
    })
}

#[cfg(test)]
mod tests;
