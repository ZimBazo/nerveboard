use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::get,
};
use chrono::{Datelike, NaiveDate};
use nerveboard_core::{CreateIssue, Issue, IssueStatus, UpdateIssue};
use serde::{Deserialize, de::value::StrDeserializer};
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

use crate::{AppError, AppState, auth::CurrentUser, label, members::Scope};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/spaces/{id}/issues", get(list_issues).post(create_issue))
        .route("/issues/{id}", get(get_issue).patch(update_issue))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

async fn list_issues(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(space_id): Path<Uuid>,
) -> Result<Json<Vec<Issue>>, AppError> {
    let mut tx = state.pool.begin().await?;
    Scope::Space.role(&mut tx, user.id, space_id).await?;
    let issues = sqlx::query("SELECT * FROM issues WHERE space_id = $1 ORDER BY id")
        .bind(space_id)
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
    let mut tx = state.pool.begin().await?;
    let role = Scope::Space.role(&mut tx, user.id, space_id).await?;
    if !role.can_write() {
        return Err(AppError::forbidden());
    }
    let title = label(&input.title, 250)?;
    let (start, due) = validate_dates(input.start_date.as_deref(), input.due_date.as_deref())?;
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
         )
         INSERT INTO issues (id, workspace_id, space_id, key, title, status, start_date, due_date)
         SELECT $3, workspace_id, $4, key, $5, $6, $7, $8 FROM allocated
         RETURNING *",
    )
    .bind(workspace_id)
    .bind(key_prefix(&name))
    .bind(Uuid::now_v7())
    .bind(space_id)
    .bind(title)
    .bind(status_name(input.status))
    .bind(start)
    .bind(due)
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
        "SELECT i.* FROM issues i JOIN space_members m USING (workspace_id, space_id)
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
    // As on GET, an issue outside the actor's spaces is indistinguishable from a missing one.
    let space_id = sqlx::query_scalar(
        "SELECT i.space_id FROM issues i JOIN space_members m USING (workspace_id, space_id)
         WHERE i.id = $1 AND m.user_id = $2",
    )
    .bind(id)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;
    let role = Scope::Space.role(&mut tx, user.id, space_id).await?;
    if !role.can_write() {
        return Err(AppError::forbidden());
    }
    let title = label(&input.title, 250)?;
    let (start, due) = validate_dates(input.start_date.as_deref(), input.due_date.as_deref())?;
    let issue = sqlx::query(
        "UPDATE issues SET title = $4, status = $5, start_date = $6, due_date = $7,
                           version = version + 1
         WHERE id = $1 AND space_id = $2 AND version = $3
         RETURNING *",
    )
    .bind(id)
    .bind(space_id)
    .bind(input.version)
    .bind(title)
    .bind(status_name(input.status))
    .bind(start)
    .bind(due)
    .try_map(read_issue)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::CONFLICT,
            "version_conflict",
            "Issue has changed. Reload it before editing again.",
        )
    })?;
    tx.commit().await?;
    Ok(Json(issue))
}

fn read_issue(row: PgRow) -> Result<Issue, sqlx::Error> {
    let status = IssueStatus::deserialize(StrDeserializer::<serde::de::value::Error>::new(
        row.try_get("status")?,
    ))
    .map_err(|error| sqlx::Error::Decode(error.into()))?;
    let start: Option<NaiveDate> = row.try_get("start_date")?;
    let due: Option<NaiveDate> = row.try_get("due_date")?;
    Ok(Issue {
        id: row.try_get("id")?,
        space_id: row.try_get("space_id")?,
        key: row.try_get("key")?,
        title: row.try_get("title")?,
        status,
        start_date: start.map(|date| date.to_string()),
        due_date: due.map(|date| date.to_string()),
        version: row.try_get("version")?,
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
