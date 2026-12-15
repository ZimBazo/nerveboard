use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{patch, post},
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
        .route("/spaces/{id}/members/{user_id}/transfer", post(transfer))
}

enum Action {
    Change(Role),
    Remove,
    Transfer,
}

async fn authorize(
    conn: &mut PgConnection,
    scope: Scope,
    id: Uuid,
    actor_id: Uuid,
    user_id: Uuid,
    action: Action,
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
    let permitted = match action {
        Action::Change(role) => actor.can_manage_role(role),
        Action::Remove => actor.can_manage(),
        Action::Transfer => matches!(scope, Scope::Space) && actor == Role::Owner,
    };
    if !permitted {
        return Err(AppError::forbidden());
    }
    let (_, role, read_only) = grants
        .iter()
        .find(|row| row.0 == user_id)
        .ok_or(sqlx::Error::RowNotFound)?;
    let current = parse_role(role)?;
    let eligible = match action {
        Action::Change(role) => !*read_only || !role.can_write(),
        Action::Remove => true,
        Action::Transfer => !*read_only && current.can_write(),
    };
    if !actor.can_manage_role(current) || !eligible {
        return Err(AppError::forbidden());
    }

    // Both creation and transfer hold a shared lock on the new owner's
    // workspace grant. The exclusive lock above protects this check until commit.
    let demotion_or_removal = matches!(
        (current, action),
        (_, Action::Remove | Action::Change(Role::Viewer))
            | (Role::Admin, Action::Change(Role::Member))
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
    authorize(&mut tx, scope, id, actor.id, user_id, Action::Change(role)).await?;
    let member = set_role(&mut tx, scope, id, user_id, role).await?;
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
    Ok(Json(member))
}

async fn transfer(
    State(state): State<AppState>,
    CurrentUser(actor): CurrentUser,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Member>, AppError> {
    let mut tx = state.pool.begin().await?;
    authorize(
        &mut tx,
        Scope::Space,
        id,
        actor.id,
        user_id,
        Action::Transfer,
    )
    .await?;

    // The partial unique index space_owner is checked immediately, so release
    // the old owner's slot first. Both changes become visible at the same commit.
    sqlx::query(
        "UPDATE space_members SET role = 'admin'
         WHERE space_id = $1 AND user_id = $2 AND role = 'owner' RETURNING user_id",
    )
    .bind(id)
    .bind(actor.id)
    .fetch_one(&mut *tx)
    .await?;
    let owner = set_role(&mut tx, Scope::Space, id, user_id, Role::Owner).await?;
    tx.commit().await?;
    Ok(Json(owner))
}

async fn set_role(
    conn: &mut PgConnection,
    scope: Scope,
    id: Uuid,
    user_id: Uuid,
    role: Role,
) -> Result<Member, AppError> {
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
        .fetch_one(conn)
        .await?;
    Ok(Member {
        user: User {
            id: user_id,
            email,
            display_name,
        },
        role,
    })
}

async fn remove(
    State(state): State<AppState>,
    CurrentUser(actor): CurrentUser,
    Extension(scope): Extension<Scope>,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, AppError> {
    let mut tx = state.pool.begin().await?;
    authorize(&mut tx, scope, id, actor.id, user_id, Action::Remove).await?;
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
