use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::{get, post, put},
};
use chrono::{Datelike, NaiveDate};
use nerveboard_core::{
    ArchiveIssue, CreateIssue, Issue, IssueAssignee, IssueAssignment, IssueStatus,
    MAX_ISSUE_TITLE_CHARS, UpdateIssue,
};
use serde::{Deserialize, de::value::StrDeserializer};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use crate::{
    AppError, AppState, auth::CurrentUser, label, members::Scope, resources::ArchiveFilter,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/spaces/{id}/issues", get(list_issues).post(create_issue))
        .route(
            "/spaces/{id}/issue-requests/{request}",
            put(retryable_create),
        )
        .route("/issues/{id}", get(get_issue).patch(update_issue))
        .route("/issues/{id}/archive", post(archive_issue))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

async fn list_issues(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(space_id): Path<Uuid>,
    Query(filter): Query<ArchiveFilter>,
) -> Result<Json<Vec<Issue>>, AppError> {
    let mut tx = state.pool.begin().await?;
    Scope::Space.role(&mut tx, user.id, space_id).await?;
    let issues = sqlx::query(
        "SELECT i.*, u.display_name AS assignee_name FROM issues i
         LEFT JOIN users u ON u.id = i.assignee_id
         WHERE i.space_id = $1 AND ($2 OR NOT i.archived) ORDER BY i.id",
    )
    .bind(space_id)
    .bind(filter.include_archived)
    .try_map(read_issue)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(issues))
}

async fn create_issue(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(space_id): Path<Uuid>,
    Json(input): Json<CreateIssue>,
) -> Result<(StatusCode, Json<Issue>), AppError> {
    create(&state, user.id, space_id, None, input).await
}

async fn retryable_create(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((space_id, request_id)): Path<(Uuid, Uuid)>,
    Json(input): Json<CreateIssue>,
) -> Result<(StatusCode, Json<Issue>), AppError> {
    create(&state, user.id, space_id, Some(request_id), input).await
}

async fn create(
    state: &AppState,
    actor: Uuid,
    space_id: Uuid,
    request_id: Option<Uuid>,
    input: CreateIssue,
) -> Result<(StatusCode, Json<Issue>), AppError> {
    let mut tx = state.pool.begin().await?;
    let role = Scope::Space.role(&mut tx, actor, space_id).await?;
    if !role.can_write() {
        return Err(AppError::forbidden());
    }
    if let Some(request_id) = request_id {
        // Serialize retries before looking up the request or allocating a task key.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("issue-create:{space_id}:{actor}:{request_id}"))
            .execute(&mut *tx)
            .await?;
        if let Some(issue) = sqlx::query(
            "SELECT i.*, u.display_name AS assignee_name FROM issues i
             LEFT JOIN users u ON u.id = i.assignee_id
             WHERE i.space_id = $1 AND i.creation_actor = $2 AND i.creation_request = $3",
        )
        .bind(space_id)
        .bind(actor)
        .bind(request_id)
        .try_map(read_issue)
        .fetch_optional(&mut *tx)
        .await?
        {
            tx.commit().await?;
            return Ok((StatusCode::OK, Json(issue)));
        }
    }
    let title = label(&input.title, MAX_ISSUE_TITLE_CHARS)?;
    let (start, due) = validate_dates(input.start_date.as_deref(), input.due_date.as_deref())?;
    validate_assignee(&mut tx, space_id, input.assignee_id).await?;
    let (workspace_id, name): (Uuid, String) =
        sqlx::query_as("SELECT workspace_id, name FROM spaces WHERE id = $1")
            .bind(space_id)
            .fetch_one(&mut *tx)
            .await?;

    // Allocate and persist the key in one statement, including on concurrent creates.
    let issue = sqlx::query(
        "WITH allocated AS (
             INSERT INTO issue_counters (workspace_id, prefix, last_number)
             VALUES ($1, $2, 1)
             ON CONFLICT (workspace_id, prefix) DO UPDATE
             SET last_number = issue_counters.last_number + 1
             RETURNING workspace_id, prefix || '-' || last_number AS key
         ), created AS (
             INSERT INTO issues (id, workspace_id, space_id, key, title, status, start_date, due_date,
                                 creation_actor, creation_request, assignee_id)
             SELECT $3, workspace_id, $4, key, $5, $6, $7, $8, $9, $10, $11 FROM allocated
             RETURNING *
         )
         SELECT i.*, u.display_name AS assignee_name FROM created i
         LEFT JOIN users u ON u.id = i.assignee_id",
    )
    .bind(workspace_id)
    .bind(key_prefix(&name))
    .bind(Uuid::now_v7())
    .bind(space_id)
    .bind(title)
    .bind(status_name(input.status))
    .bind(start)
    .bind(due)
    .bind(request_id.map(|_| actor))
    .bind(request_id)
    .bind(input.assignee_id)
    .try_map(read_issue)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(issue)))
}

async fn get_issue(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Issue>, AppError> {
    let issue = sqlx::query(
        "SELECT i.*, u.display_name AS assignee_name FROM issues i
         JOIN space_members m USING (workspace_id, space_id)
         LEFT JOIN users u ON u.id = i.assignee_id
         WHERE i.id = $1 AND m.user_id = $2",
    )
    .bind(id)
    .bind(user.id)
    .try_map(read_issue)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(issue))
}

async fn update_issue(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateIssue>,
) -> Result<Json<Issue>, AppError> {
    let mut tx = state.pool.begin().await?;
    let space_id = issue_write_space(&mut tx, id, user.id).await?;
    let title = label(&input.title, MAX_ISSUE_TITLE_CHARS)?;
    let (start, due) = validate_dates(input.start_date.as_deref(), input.due_date.as_deref())?;
    let assignee_id = match input.assignee_id {
        IssueAssignment::Keep => None,
        IssueAssignment::Set(id) => id,
    };
    validate_assignee(&mut tx, space_id, assignee_id).await?;
    let issue = sqlx::query(
        "WITH updated AS (
             UPDATE issues SET title = $4, status = $5, start_date = $6, due_date = $7,
                               assignee_id = CASE WHEN $8 THEN assignee_id ELSE $9 END,
                               version = version + 1
             WHERE id = $1 AND space_id = $2 AND version = $3 AND NOT archived
             RETURNING *
         )
         SELECT i.*, u.display_name AS assignee_name FROM updated i
         LEFT JOIN users u ON u.id = i.assignee_id",
    )
    .bind(id)
    .bind(space_id)
    .bind(input.version)
    .bind(title)
    .bind(status_name(input.status))
    .bind(start)
    .bind(due)
    .bind(input.assignee_id.is_keep())
    .bind(assignee_id)
    .try_map(read_issue)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(version_conflict)?;
    tx.commit().await?;
    Ok(Json(issue))
}

async fn issue_write_space(
    conn: &mut PgConnection,
    id: Uuid,
    actor: Uuid,
) -> Result<Uuid, AppError> {
    // As on GET, an issue outside the actor's spaces is indistinguishable from a missing one.
    let space_id = sqlx::query_scalar(
        "SELECT i.space_id FROM issues i JOIN space_members m USING (workspace_id, space_id)
         WHERE i.id = $1 AND m.user_id = $2",
    )
    .bind(id)
    .bind(actor)
    .fetch_one(&mut *conn)
    .await?;
    if !Scope::Space.role(conn, actor, space_id).await?.can_write() {
        return Err(AppError::forbidden());
    }
    Ok(space_id)
}

fn version_conflict() -> AppError {
    AppError::new(
        StatusCode::CONFLICT,
        "version_conflict",
        "Issue has changed. Reload it before editing again.",
    )
}

async fn archive_issue(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<ArchiveIssue>,
) -> Result<Json<Issue>, AppError> {
    let mut tx = state.pool.begin().await?;
    let space_id = issue_write_space(&mut tx, id, user.id).await?;
    let issue = sqlx::query(
        "WITH updated AS (
             UPDATE issues SET archived = true, version = version + CASE WHEN archived THEN 0 ELSE 1 END
             WHERE id = $1 AND space_id = $2 AND (archived OR version = $3)
             RETURNING *
         )
         SELECT i.*, u.display_name AS assignee_name FROM updated i
         LEFT JOIN users u ON u.id = i.assignee_id",
    )
    .bind(id)
    .bind(space_id)
    .bind(input.version)
    .try_map(read_issue)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(version_conflict)?;
    tx.commit().await?;
    Ok(Json(issue))
}

async fn validate_assignee(
    conn: &mut PgConnection,
    space_id: Uuid,
    assignee_id: Option<Uuid>,
) -> Result<(), AppError> {
    if let Some(id) = assignee_id {
        let member = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM space_members WHERE space_id = $1 AND user_id = $2 FOR KEY SHARE",
        )
        .bind(space_id)
        .bind(id)
        .fetch_optional(conn)
        .await?;
        if member.is_none() {
            return Err(AppError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_assignee",
                "The assignee must be a member of this space",
            ));
        }
    }
    Ok(())
}

fn read_issue(row: PgRow) -> Result<Issue, sqlx::Error> {
    let status = IssueStatus::deserialize(StrDeserializer::<serde::de::value::Error>::new(
        row.try_get("status")?,
    ))
    .map_err(|error| sqlx::Error::Decode(error.into()))?;
    let start: Option<NaiveDate> = row.try_get("start_date")?;
    let due: Option<NaiveDate> = row.try_get("due_date")?;
    let assignee = row
        .try_get::<Option<Uuid>, _>("assignee_id")?
        .zip(row.try_get::<Option<String>, _>("assignee_name")?)
        .map(|(id, display_name)| IssueAssignee { id, display_name });
    Ok(Issue {
        id: row.try_get("id")?,
        space_id: row.try_get("space_id")?,
        key: row.try_get("key")?,
        title: row.try_get("title")?,
        status,
        start_date: start.map(|date| date.to_string()),
        due_date: due.map(|date| date.to_string()),
        assignee,
        version: row.try_get("version")?,
        archived: row.try_get("archived")?,
    })
}

fn status_name(status: IssueStatus) -> &'static str {
    match status {
        IssueStatus::Backlog => "backlog",
        IssueStatus::Todo => "todo",
        IssueStatus::InProgress => "in_progress",
        IssueStatus::Done => "done",
    }
}

fn key_prefix(name: &str) -> String {
    let prefix: String = name
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_uppercase)
        .take(3)
        .collect();
    if prefix.is_empty() {
        "ISS".into()
    } else {
        prefix
    }
}

fn validate_dates(
    start: Option<&str>,
    due: Option<&str>,
) -> Result<(Option<NaiveDate>, Option<NaiveDate>), AppError> {
    let parse = |text: &str| {
        NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .ok()
            .filter(|date| (1..=9999).contains(&date.year()) && date.to_string() == text)
            .ok_or_else(|| AppError::invalid("Use a valid calendar date in YYYY-MM-DD format"))
    };
    let start = start.map(parse).transpose()?;
    let due = due.map(parse).transpose()?;
    if start.zip(due).is_some_and(|(start, due)| start > due) {
        return Err(AppError::invalid("due_date cannot precede start_date"));
    }
    Ok((start, due))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_open_ranges_and_single_day_issues() {
        let leap_day = Some("2024-02-29");
        assert!(validate_dates(None, None).is_ok());
        assert!(validate_dates(leap_day, None).is_ok());
        assert!(validate_dates(None, leap_day).is_ok());
        assert!(validate_dates(leap_day, leap_day).is_ok());
        assert!(validate_dates(leap_day, Some("2024-03-01")).is_ok());
    }

    #[test]
    fn rejects_reversed_ranges_and_noncanonical_dates() {
        assert!(validate_dates(Some("2025-01-01"), Some("2024-12-31")).is_err());
        for date in ["2023-02-29", "2024-2-01", "0000-01-01", "+10000-01-01", ""] {
            assert!(validate_dates(Some(date), None).is_err(), "{date}");
            assert!(validate_dates(None, Some(date)).is_err(), "{date}");
        }
    }

    #[test]
    fn prefixes_support_non_latin_names_and_names_without_letters() {
        assert_eq!(key_prefix("Доставка"), "ДОС");
        assert_eq!(key_prefix("01 Delivery"), "DEL");
        assert_eq!(key_prefix("123"), "ISS");
    }
}
