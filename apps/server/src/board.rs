use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::{delete, get},
};
use nerveboard_whiteboard::{MAX_BOARD_BYTES, MAX_BOARD_SHAPES, MAX_SHAPE_BYTES, Shape, ShapeKind};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use crate::{AppError, AppState, auth::CurrentUser, members::Scope};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/spaces/{id}/board", get(list).post(add))
        .route("/spaces/{id}/board/{shape_id}", delete(erase))
        .layer(DefaultBodyLimit::max(MAX_SHAPE_BYTES))
}

async fn require_write(
    conn: &mut PgConnection,
    user_id: Uuid,
    space_id: Uuid,
) -> Result<(), AppError> {
    let role = Scope::Space.role(conn, user_id, space_id).await?;
    if !role.can_write() {
        return Err(AppError::forbidden());
    }
    Ok(())
}

fn decode(payload: &str) -> Result<Shape, sqlx::Error> {
    serde_json::from_str(payload).map_err(|e| sqlx::Error::Decode(e.into()))
}

async fn list(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(space_id): Path<Uuid>,
) -> Result<Json<Vec<Shape>>, AppError> {
    let mut tx = state.pool.begin().await?;
    Scope::Space.role(&mut tx, user.id, space_id).await?;
    let shapes = sqlx::query(
        "SELECT payload FROM board_shapes
         WHERE space_id = $1 AND payload IS NOT NULL ORDER BY layer",
    )
    .bind(space_id)
    .try_map(|row: PgRow| decode(row.try_get(0)?))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(shapes))
}

async fn add(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(space_id): Path<Uuid>,
    Json(shape): Json<Shape>,
) -> Result<Json<Shape>, AppError> {
    let mut tx = state.pool.begin().await?;
    require_write(&mut tx, user.id, space_id).await?;
    shape
        .validate()
        .map_err(|e| AppError::invalid(&e.to_string()))?;
    let payload = serde_json::to_string(&shape).map_err(|_| AppError::internal())?;

    // Serialize the quota check and layer allocation for just this board. A
    // subsequent statement sees the committed inserts of the previous writer.
    sqlx::query("SELECT id FROM spaces WHERE id = $1 FOR NO KEY UPDATE")
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
    let existing: Option<Option<String>> = sqlx::query_scalar(
        "SELECT payload FROM board_shapes WHERE space_id = $1 AND shape_id = $2",
    )
    .bind(space_id)
    .bind(shape.id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(previous) = existing {
        if let Some(previous) = previous
            && decode(&previous)? == shape
        {
            tx.commit().await?;
            return Ok(Json(shape));
        }
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "shape_conflict",
            "Shape ID has already been used",
        ));
    }

    if let ShapeKind::Issue { issue_id, .. } = &shape.kind {
        let archived: bool = sqlx::query_scalar(
            "SELECT archived FROM issues WHERE id = $1 AND space_id = $2 FOR SHARE",
        )
        .bind(issue_id)
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
        if archived {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "issue_archived",
                "Issue is archived",
            ));
        }
    }

    let (count, bytes): (i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(octet_length(payload)), 0)
         FROM board_shapes WHERE space_id = $1 AND payload IS NOT NULL",
    )
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_BOARD_SHAPES as i64 || bytes + payload.len() as i64 > MAX_BOARD_BYTES as i64 {
        return Err(AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "board_full",
            "Board size limit reached",
        ));
    }

    sqlx::query(
        "INSERT INTO board_shapes (space_id, shape_id, author_id, payload) VALUES ($1, $2, $3, $4)",
    )
    .bind(space_id)
    .bind(shape.id)
    .bind(user.id)
    .bind(payload)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        if error.as_database_error().and_then(|e| e.constraint()) == Some("board_issue_in_space") {
            AppError::new(StatusCode::NOT_FOUND, "not_found", "Issue not found")
        } else {
            AppError::from(error)
        }
    })?;
    tx.commit().await?;
    Ok(Json(shape))
}

async fn erase(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((space_id, shape_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, AppError> {
    let mut tx = state.pool.begin().await?;
    require_write(&mut tx, user.id, space_id).await?;
    sqlx::query(
        "UPDATE board_shapes SET payload = NULL
         WHERE space_id = $1 AND shape_id = $2 AND payload IS NOT NULL",
    )
    .bind(space_id)
    .bind(shape_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
