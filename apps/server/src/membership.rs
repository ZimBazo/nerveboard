use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::patch,
};
use nerveboard_core::{ChangeRole, Member, Role, User};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppError, AppState,
    auth::CurrentUser,
    members::{Scope, parse_role},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/workspaces/{id}/members/{user_id}",
            patch(change)
                .delete(remove)
                .layer(Extension(Scope::Workspace)),
        )
        .route(
            "/spaces/{id}/members/{user_id}",
            patch(change).delete(remove).layer(Extension(Scope::Space)),
        )
}

async fn authorize(
    conn: &mut PgConnection,
    scope: Scope,
    id: Uuid,
    actor_id: Uuid,
    user_id: Uuid,
    requested: Option<Role>,
) -> Result<(), AppError> {
    if actor_id == user_id {
        return Err(AppError::forbidden());
    }

    // Lock both grants in a stable order, including for reciprocal edits.
    // A space edit also holds both parent grants against demotion or removal.
    let sql = match scope {
        Scope::Workspace => {
            "SELECT user_id, role, false FROM workspace_members
             WHERE workspace_id = $1 AND user_id IN ($2, $3)
             ORDER BY user_id FOR UPDATE"
        }
        Scope::Space => {
            "SELECT s.user_id, s.role, w.role = 'viewer'
             FROM workspace_members w JOIN space_members s USING (workspace_id, user_id)
             WHERE s.space_id = $1 AND s.user_id IN ($2, $3)
             ORDER BY s.user_id FOR SHARE OF w FOR UPDATE OF s"
        }
    };
    let grants = sqlx::query_as::<_, (Uuid, String, bool)>(sql)
        .bind(id)
        .bind(actor_id)
        .bind(user_id)
        .fetch_all(&mut *conn)
        .await?;
    let Some((_, role, false)) = grants.iter().find(|row| row.0 == actor_id) else {
        return Err(AppError::forbidden());
    };
    let actor = parse_role(role)?;
    if !actor.can_manage() || requested.is_some_and(|role| !actor.can_manage_role(role)) {
        return Err(AppError::forbidden());
    }
    let (_, role, read_only) = grants
        .iter()
        .find(|row| row.0 == user_id)
        .ok_or(sqlx::Error::RowNotFound)?;
    let current = parse_role(role)?;
    if !actor.can_manage_role(current) || (*read_only && requested.is_some_and(Role::can_write)) {
        return Err(AppError::forbidden());
    }

    // Creating a space takes a shared lock on the creator's workspace grant.
    // The exclusive lock above keeps the ownership check valid until commit.
    let demotion_or_removal = matches!(
        (current, requested),
        (_, None | Some(Role::Viewer)) | (Role::Admin, Some(Role::Member))
    );
    if matches!(scope, Scope::Workspace) && demotion_or_removal {
        let owns_space: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM space_members
             WHERE workspace_id = $1 AND user_id = $2 AND role = 'owner')",
        )
        .bind(id)
        .bind(user_id)
        .fetch_one(conn)
        .await?;
        if owns_space {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "space_owner",
                "Transfer space ownership before demoting or removing this member",
            ));
        }
    }
    Ok(())
}

async fn change(
    State(state): State<AppState>,
    CurrentUser(actor): CurrentUser,
    Extension(scope): Extension<Scope>,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
    Json(ChangeRole { role }): Json<ChangeRole>,
) -> Result<Json<Member>, AppError> {
    let mut tx = state.pool.begin().await?;
    authorize(&mut tx, scope, id, actor.id, user_id, Some(role)).await?;
    let sql = match scope {
        Scope::Workspace => {
            "UPDATE workspace_members m SET role = $3 FROM users u
             WHERE m.workspace_id = $1 AND m.user_id = $2 AND u.id = m.user_id
             RETURNING u.email, u.display_name"
        }
        Scope::Space => {
            "UPDATE space_members m SET role = $3 FROM users u
             WHERE m.space_id = $1 AND m.user_id = $2 AND u.id = m.user_id
             RETURNING u.email, u.display_name"
        }
    };
    let (email, display_name) = sqlx::query_as(sql)
        .bind(id)
        .bind(user_id)
        .bind(role.as_str())
        .fetch_one(&mut *tx)
        .await?;
    if matches!(scope, Scope::Workspace) && role == Role::Viewer {
        // Persist the cap so a later promotion cannot restore old grants.
        sqlx::query(
            "UPDATE space_members SET role = 'viewer'
             WHERE workspace_id = $1 AND user_id = $2 AND role IN ('admin', 'member')",
        )
        .bind(id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(Member {
        user: User {
            id: user_id,
            email,
            display_name,
        },
        role,
    }))
}

async fn remove(
    State(state): State<AppState>,
    CurrentUser(actor): CurrentUser,
    Extension(scope): Extension<Scope>,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, AppError> {
    let mut tx = state.pool.begin().await?;
    authorize(&mut tx, scope, id, actor.id, user_id, None).await?;
    // The composite foreign key cascades only within this workspace.
    let sql = match scope {
        Scope::Workspace => {
            "DELETE FROM workspace_members WHERE workspace_id = $1 AND user_id = $2 RETURNING user_id"
        }
        Scope::Space => {
            "DELETE FROM space_members WHERE space_id = $1 AND user_id = $2 RETURNING user_id"
        }
    };
    sqlx::query(sql)
        .bind(id)
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
