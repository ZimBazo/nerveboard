use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use nerveboard_core::{CreateNamed, CreatePage, Page, Role, Snapshot, Space, Workspace};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    AppError, AppState,
    auth::CurrentUser,
    label,
    members::{Scope, parse_role},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/workspaces", get(workspaces).post(create_workspace))
        .route("/workspaces/{id}/spaces", get(spaces).post(create_space))
        .route("/spaces/{id}/pages", get(pages).post(create_page))
        .route("/pages/{id}", get(snapshot).patch(rename_page))
        .route("/pages/{id}/archive", post(archive_page))
}

#[derive(Deserialize)]
pub(super) struct ArchiveFilter {
    #[serde(default)]
    pub include_archived: bool,
}

async fn workspaces(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Vec<Workspace>>, AppError> {
    let rows = sqlx::query_as::<_, (Uuid, String, String)>(
        "SELECT w.id, w.name, m.role FROM workspaces w
         JOIN workspace_members m ON m.workspace_id = w.id
         WHERE m.user_id = $1 ORDER BY w.id",
    )
    .bind(user.id)
    .fetch_all(&state.pool)
    .await?;
    rows.into_iter()
        .map(|(id, name, role)| {
            Ok(Workspace {
                id,
                name,
                role: parse_role(&role)?,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Json)
}

async fn create_workspace(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(input): Json<CreateNamed>,
) -> Result<(StatusCode, Json<Workspace>), AppError> {
    let workspace = Workspace {
        id: Uuid::now_v7(),
        name: label(&input.name, 100)?,
        role: Role::Owner,
    };
    sqlx::query(
        "WITH created AS (INSERT INTO workspaces (id, name) VALUES ($1, $2) RETURNING id)
         INSERT INTO workspace_members (workspace_id, user_id, role) SELECT id, $3, 'owner' FROM created",
    )
    .bind(workspace.id)
    .bind(&workspace.name)
    .bind(user.id)
    .execute(&state.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(workspace)))
}

async fn spaces(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(workspace_id): Path<Uuid>,
) -> Result<Json<Vec<Space>>, AppError> {
    let mut tx = state.pool.begin().await?;
    let workspace_role = Scope::Workspace
        .role(&mut tx, user.id, workspace_id)
        .await?;
    let rows = sqlx::query_as::<_, (Uuid, String, String)>(
        "SELECT s.id, s.name, m.role FROM spaces s JOIN space_members m ON m.space_id = s.id
         WHERE m.workspace_id = $1 AND m.user_id = $2 ORDER BY s.id",
    )
    .bind(workspace_id)
    .bind(user.id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    rows.into_iter()
        .map(|(id, name, role)| {
            Ok(Space {
                id,
                workspace_id,
                name,
                role: if workspace_role == Role::Viewer {
                    Role::Viewer
                } else {
                    parse_role(&role)?
                },
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Json)
}

async fn create_space(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(workspace_id): Path<Uuid>,
    Json(input): Json<CreateNamed>,
) -> Result<(StatusCode, Json<Space>), AppError> {
    let mut tx = state.pool.begin().await?;
    if !Scope::Workspace
        .role(&mut tx, user.id, workspace_id)
        .await?
        .can_manage()
    {
        return Err(AppError::forbidden());
    }
    let space = Space {
        id: Uuid::now_v7(),
        workspace_id,
        name: label(&input.name, 100)?,
        role: Role::Owner,
    };
    sqlx::query(
        "WITH created AS (
             INSERT INTO spaces (id, workspace_id, name) VALUES ($1, $2, $3) RETURNING workspace_id, id
         )
         INSERT INTO space_members (workspace_id, space_id, user_id, role)
         SELECT workspace_id, id, $4, 'owner' FROM created",
    )
    .bind(space.id)
    .bind(workspace_id)
    .bind(&space.name)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(space)))
}

async fn pages(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(space_id): Path<Uuid>,
    Query(filter): Query<ArchiveFilter>,
) -> Result<Json<Vec<Page>>, AppError> {
    let mut tx = state.pool.begin().await?;
    Scope::Space.role(&mut tx, user.id, space_id).await?;
    let rows = sqlx::query_as(
        "SELECT id, title, revision, archived FROM pages
                        WHERE space_id = $1 AND ($2 OR NOT archived) ORDER BY id",
    )
    .bind(space_id)
    .bind(filter.include_archived)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, title, revision, archived)| Page {
                id,
                space_id,
                title,
                revision,
                archived,
            })
            .collect(),
    ))
}

async fn create_page(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(space_id): Path<Uuid>,
    Json(input): Json<CreatePage>,
) -> Result<(StatusCode, Json<Page>), AppError> {
    let mut tx = state.pool.begin().await?;
    if !Scope::Space
        .role(&mut tx, user.id, space_id)
        .await?
        .can_write()
    {
        return Err(AppError::forbidden());
    }
    let id = Uuid::now_v7();
    let title = label(&input.title, 250)?;
    let revision = sqlx::query_scalar(
        "INSERT INTO pages (id, space_id, title) VALUES ($1, $2, $3) RETURNING revision",
    )
    .bind(id)
    .bind(space_id)
    .bind(&title)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(Page {
            id,
            space_id,
            title,
            revision,
            archived: false,
        }),
    ))
}

async fn snapshot(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Snapshot>, AppError> {
    let (space_id, title, revision, archived, update) = sqlx::query_as(
        "SELECT p.space_id, p.title, p.revision, p.archived, p.snapshot FROM pages p
         JOIN space_members m ON m.space_id = p.space_id
         WHERE p.id = $1 AND m.user_id = $2",
    )
    .bind(id)
    .bind(user.id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(Snapshot {
        page: Page {
            id,
            space_id,
            title,
            revision,
            archived,
        },
        update: snapshot_update(update)?,
    }))
}

// Empty storage is a new v1 note, not an empty update packet. Share this
// boundary with WebSocket open without changing the stored revision or schema.
pub(super) fn snapshot_update(update: Vec<u8>) -> Result<Vec<u8>, AppError> {
    if update.is_empty() {
        nerveboard_sync::blocks::Note::new()
            .and_then(|note| note.snapshot())
            .map_err(|_| AppError::internal())
    } else {
        Ok(update)
    }
}

async fn rename_page(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<CreatePage>,
) -> Result<Json<Page>, AppError> {
    change_page(&state, user.id, id, Some(label(&input.title, 250)?)).await
}

async fn archive_page(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Page>, AppError> {
    change_page(&state, user.id, id, None).await
}

async fn change_page(
    state: &AppState,
    actor: Uuid,
    id: Uuid,
    title: Option<String>,
) -> Result<Json<Page>, AppError> {
    let mut tx = state.pool.begin().await?;
    let (space_id, archived): (Uuid, bool) = sqlx::query_as(
        "SELECT p.space_id, p.archived FROM pages p
         JOIN space_members m ON m.space_id = p.space_id
         WHERE p.id = $1 AND m.user_id = $2 FOR NO KEY UPDATE OF p",
    )
    .bind(id)
    .bind(actor)
    .fetch_one(&mut *tx)
    .await?;
    if !Scope::Space
        .role(&mut tx, actor, space_id)
        .await?
        .can_write()
    {
        return Err(AppError::forbidden());
    }
    if archived && title.is_some() {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "page_archived",
            "Page is archived",
        ));
    }
    let (title, revision, archived) = sqlx::query_as(
        "UPDATE pages SET title = coalesce($2, title), archived = $2 IS NULL
         WHERE id = $1 RETURNING title, revision, archived",
    )
    .bind(id)
    .bind(title)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Page {
        id,
        space_id,
        title,
        revision,
        archived,
    }))
}
