use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use nerveboard_core::{AddMember, Member, Role, User};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppError, AppState,
    auth::{CurrentUser, normalize_email},
};

#[derive(Clone, Copy)]
pub(super) enum Scope {
    Workspace,
    Space,
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/workspaces/{id}/members",
            get(list).post(add).layer(Extension(Scope::Workspace)),
        )
        .route(
            "/spaces/{id}/members",
            get(list).post(add).layer(Extension(Scope::Space)),
        )
}

pub(super) fn parse_role(value: &str) -> Result<Role, AppError> {
    value.parse().map_err(|_| AppError::internal())
}

impl Scope {
    // Hold the actor's grant until the operation commits. A workspace grant
    // never substitutes for an explicit space grant, even for the owner.
    pub(super) async fn role(
        self,
        conn: &mut PgConnection,
        user_id: Uuid,
        id: Uuid,
    ) -> Result<Role, AppError> {
        let sql = match self {
            Self::Workspace => {
                "SELECT role FROM workspace_members WHERE workspace_id = $1 AND user_id = $2 FOR SHARE"
            }
            Self::Space => {
                "SELECT CASE WHEN w.role = 'viewer' THEN w.role ELSE s.role END
                 FROM space_members s JOIN workspace_members w USING (workspace_id, user_id)
                 WHERE s.space_id = $1 AND s.user_id = $2 FOR SHARE"
            }
        };
        let role: String = sqlx::query_scalar(sql)
            .bind(id)
            .bind(user_id)
            .fetch_optional(conn)
            .await?
            .ok_or_else(AppError::forbidden)?;
        parse_role(&role)
    }
}

pub async fn space_role(state: &AppState, user_id: Uuid, space_id: Uuid) -> Result<Role, AppError> {
    let mut conn = state.pool.acquire().await?;
    Scope::Space.role(&mut conn, user_id, space_id).await
}

async fn list(
    State(state): State<AppState>,
    CurrentUser(actor): CurrentUser,
    Extension(scope): Extension<Scope>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Member>>, AppError> {
    let sql = match scope {
        Scope::Workspace => {
            "SELECT u.id, u.email, u.display_name, m.role
             FROM workspace_members m JOIN users u ON u.id = m.user_id
             WHERE m.workspace_id = $1 ORDER BY u.id"
        }
        Scope::Space => {
            "SELECT u.id, u.email, u.display_name, m.role
             FROM space_members m JOIN users u ON u.id = m.user_id
             WHERE m.space_id = $1 ORDER BY u.id"
        }
    };
    let mut tx = state.pool.begin().await?;
    scope.role(&mut tx, actor.id, id).await?;
    let rows = sqlx::query_as::<_, (Uuid, String, String, String)>(sql)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    rows.into_iter()
        .map(|(id, email, display_name, role)| {
            Ok(Member {
                user: User {
                    id,
                    email,
                    display_name,
                },
                role: parse_role(&role)?,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Json)
}

fn may_grant(actor: Role, grant: Role) -> bool {
    match grant {
        Role::Owner => false,
        Role::Admin => actor == Role::Owner,
        Role::Member | Role::Viewer => actor.can_manage(),
    }
}

async fn add(
    State(state): State<AppState>,
    CurrentUser(actor): CurrentUser,
    Extension(scope): Extension<Scope>,
    Path(id): Path<Uuid>,
    Json(input): Json<AddMember>,
) -> Result<(StatusCode, Json<Member>), AppError> {
    let mut tx = state.pool.begin().await?;
    let role = scope.role(&mut tx, actor.id, id).await?;
    if !may_grant(role, input.role) {
        return Err(AppError::forbidden());
    }
    let email = normalize_email(&input.email)?;
    // A space manager can only look up people in the parent workspace.
    let (user_id, display_name, workspace_role): (Uuid, String, Option<String>) = match scope {
        Scope::Workspace => sqlx::query_as(
            "SELECT id, display_name, NULL::text FROM users WHERE email = $1 FOR KEY SHARE",
        )
        .bind(&email),
        Scope::Space => sqlx::query_as(
            "SELECT u.id, u.display_name, m.role FROM users u
             JOIN workspace_members m ON m.user_id = u.id
             JOIN spaces s ON s.workspace_id = m.workspace_id
             WHERE u.email = $1 AND s.id = $2 FOR SHARE OF m",
        )
        .bind(&email)
        .bind(id),
    }
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "No eligible user with this email",
        )
    })?;
    if input.role.can_write() && workspace_role.as_deref() == Some(Role::Viewer.as_str()) {
        return Err(AppError::forbidden());
    }
    let insert = match scope {
        Scope::Workspace => {
            "INSERT INTO workspace_members (workspace_id, user_id, role) VALUES ($1, $2, $3)
             ON CONFLICT (workspace_id, user_id) DO NOTHING"
        }
        Scope::Space => {
            "INSERT INTO space_members (workspace_id, space_id, user_id, role)
             SELECT workspace_id, id, $2, $3 FROM spaces WHERE id = $1
             ON CONFLICT (space_id, user_id) DO NOTHING"
        }
    };
    let inserted = sqlx::query(insert)
        .bind(id)
        .bind(user_id)
        .bind(input.role.as_str())
        .execute(&mut *tx)
        .await?;
    if inserted.rows_affected() == 0 {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "already_member",
            "User is already a member",
        ));
    }
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(Member {
            user: User {
                id: user_id,
                email,
                display_name,
            },
            role: input.role,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_managers_can_add_lower_roles() {
        for target in [Role::Owner, Role::Admin, Role::Member, Role::Viewer] {
            assert!(!may_grant(Role::Viewer, target));
            assert!(!may_grant(Role::Member, target));
            assert_eq!(
                may_grant(Role::Admin, target),
                matches!(target, Role::Member | Role::Viewer)
            );
            assert_eq!(may_grant(Role::Owner, target), target != Role::Owner);
        }
    }
}
