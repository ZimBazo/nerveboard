mod auth;
mod board;
mod issues;
mod members;
mod membership;
mod realtime;
mod resources;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use nerveboard_core::{ApiError, ServerMessage};
use sqlx::PgPool;
use tokio::sync::{Semaphore, broadcast};
use uuid::Uuid;

pub use auth::authenticate;
pub use members::space_role;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub events: broadcast::Sender<(Uuid, ServerMessage)>,
    allow_registration: bool,
    password_jobs: Arc<Semaphore>,
}

impl AppState {
    pub fn new(pool: PgPool, allow_registration: bool) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            pool,
            events,
            allow_registration,
            password_jobs: Arc::new(Semaphore::new(4)),
        }
    }
}

pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!().run(pool).await
}

/// Local development and tests. Call `migrate(&pool).await` first.
/// Registration is open. Use `router` with an explicit policy for deployment.
pub fn app(pool: PgPool) -> Router {
    router(AppState::new(pool, true))
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .merge(auth::routes())
        .merge(members::routes())
        .merge(membership::routes())
        .merge(resources::routes())
        .layer(DefaultBodyLimit::max(16 * 1024))
        .merge(realtime::routes())
        .merge(issues::routes())
        .merge(board::routes());

    Router::new()
        .route("/health", get(health))
        .nest("/api/v1", api)
        .layer(middleware::map_response(api_response))
        .with_state(state)
}

async fn api_response(mut response: Response) -> Response {
    let status = response.status();
    // Turn non-JSON Axum rejections (malformed JSON, paths, verbs) into ApiError
    // without including untrusted input from the request in the error message.
    if status.is_client_error()
        && !response
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|v| v == "application/json")
    {
        let message = status.canonical_reason().unwrap_or("Invalid request");
        let mut error = AppError::new(status, "invalid_request", message).into_response();
        if let Some(allow) = response.headers_mut().remove(header::ALLOW) {
            error.headers_mut().insert(header::ALLOW, allow);
        }
        response = error;
    }
    if status == StatusCode::UNAUTHORIZED {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn label(input: &str, max_chars: usize) -> Result<String, AppError> {
    let value = input.trim();
    if value.is_empty() || value.contains(char::is_control) || value.chars().count() > max_chars {
        return Err(AppError::invalid(&format!(
            "Expected a single line with 1 to {max_chars} characters"
        )));
    }
    Ok(value.to_owned())
}

async fn health(State(state): State<AppState>) -> Result<Json<serde_json::Value>, AppError> {
    sqlx::query("SELECT 1")
        .execute(&state.pool)
        .await
        .map_err(|_| {
            AppError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "Database unavailable",
            )
        })?;
    Ok(Json(serde_json::json!({ "status": "ok" })))
}

#[derive(Debug)]
pub struct AppError {
    status: StatusCode,
    error: ApiError,
}

impl AppError {
    pub fn new(status: StatusCode, code: &str, message: &str) -> Self {
        Self {
            status,
            error: ApiError {
                code: code.into(),
                message: message.into(),
            },
        }
    }

    fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "Internal server error",
        )
    }

    fn invalid(message: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_input", message)
    }

    fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "Access denied")
    }
}

impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        if matches!(error, sqlx::Error::RowNotFound) {
            return Self::new(StatusCode::NOT_FOUND, "not_found", "Resource not found");
        }
        tracing::error!(%error, "database operation failed");
        Self::internal()
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.status, Json(self.error)).into_response()
    }
}
