use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION, request::Parts},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use email_address::{EmailAddress, Options};
use nerveboard_core::{LoginRequest, RegisterRequest, Session, User};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{AppError, AppState, label};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/me", get(me))
}

pub(super) fn normalize_email(email: &str) -> Result<String, AppError> {
    let email = email.trim().to_lowercase();
    let options = Options::default().without_display_text();
    if email.len() > 254
        || email.contains(char::is_whitespace)
        || email.contains(char::is_control)
        || EmailAddress::parse_with_options(&email, options).is_err()
    {
        return Err(AppError::invalid("Invalid email address"));
    }
    Ok(email)
}

// Hold the permit on the blocking thread even if the HTTP request is cancelled.
async fn password_job<T: Send + 'static>(
    state: &AppState,
    job: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    let permit = state
        .password_jobs
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            AppError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "busy",
                "Please retry shortly",
            )
        })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    })
    .await
    .map_err(|_| AppError::internal())?
}

fn hash_password(password: &str) -> Result<String, AppError> {
    // Argon2id v19 with a fresh OS-generated salt, encoded in the PHC string.
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| AppError::internal())
}

async fn register(
    State(state): State<AppState>,
    Json(request): Json<RegisterRequest>,
) -> Result<Json<Session>, AppError> {
    if !state.allow_registration {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "registration_disabled",
            "Registration is disabled",
        ));
    }
    let user = User {
        id: Uuid::now_v7(),
        email: normalize_email(&request.email)?,
        display_name: label(&request.display_name, 100)?,
    };
    let password = request.password;
    if password.len() > 1024 || password.chars().count() < 8 || password.trim().is_empty() {
        return Err(AppError::invalid(
            "Password requires at least 8 characters and at most 1024 bytes",
        ));
    }
    let hash = password_job(&state, move || hash_password(&password)).await?;

    let mut tx = state.pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO users (id, email, display_name, password_hash) VALUES ($1, $2, $3, $4)
         ON CONFLICT (email) DO NOTHING",
    )
    .bind(user.id)
    .bind(&user.email)
    .bind(&user.display_name)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "email_taken",
            "Email already registered",
        ));
    }
    let session = new_session(&mut tx, user).await?;
    tx.commit().await?;
    Ok(Json(session))
}

fn invalid_credentials() -> AppError {
    AppError::new(
        StatusCode::UNAUTHORIZED,
        "invalid_credentials",
        "Incorrect email or password",
    )
}

async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<Json<Session>, AppError> {
    let email = normalize_email(&request.email)?;
    if request.password.len() > 1024 {
        return Err(invalid_credentials());
    }
    let account = sqlx::query_as::<_, (Uuid, String, String)>(
        "SELECT id, display_name, password_hash FROM users WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await?;

    let user = password_job(&state, move || {
        let Some((id, display_name, hash)) = account else {
            // Unknown emails incur the same password hashing cost as failed logins.
            hash_password(&request.password)?;
            return Err(invalid_credentials());
        };
        let hash = PasswordHash::new(&hash).map_err(|_| AppError::internal())?;
        Argon2::default()
            .verify_password(request.password.as_bytes(), &hash)
            .map_err(|_| invalid_credentials())?;
        Ok(User {
            id,
            email,
            display_name,
        })
    })
    .await?;
    let mut conn = state.pool.acquire().await?;
    Ok(Json(new_session(&mut conn, user).await?))
}

async fn new_session(conn: &mut PgConnection, user: User) -> Result<Session, AppError> {
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|_| AppError::internal())?;
    let token = URL_SAFE_NO_PAD.encode(random);
    sqlx::query(
        "WITH expired AS (DELETE FROM sessions WHERE user_id = $1 AND expires_at <= now())
         INSERT INTO sessions (user_id, token_hash) VALUES ($1, $2)",
    )
    .bind(user.id)
    .bind(Sha256::digest(token.as_bytes()).as_slice())
    .execute(conn)
    .await?;
    Ok(Session { user, token })
}

fn unauthorized() -> AppError {
    AppError::new(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "A valid session is required",
    )
}

fn session_hash(headers: &HeaderMap) -> Result<[u8; 32], AppError> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let (scheme, token) = values
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .ok_or_else(unauthorized)?;
    if values.next().is_some() || !scheme.eq_ignore_ascii_case("bearer") || token.len() != 43 {
        return Err(unauthorized());
    }
    Ok(Sha256::digest(token.as_bytes()).into())
}

pub async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<User, AppError> {
    let (id, email, display_name) = sqlx::query_as(
        "SELECT u.id, u.email, u.display_name FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.expires_at > now()",
    )
    .bind(session_hash(headers)?.as_slice())
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(unauthorized)?;
    Ok(User {
        id,
        email,
        display_name,
    })
}

pub(super) struct CurrentUser(pub User);

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        authenticate(state, &parts.headers).await.map(Self)
    }
}

async fn me(CurrentUser(user): CurrentUser) -> Json<User> {
    Json(user)
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let deleted = sqlx::query("DELETE FROM sessions WHERE token_hash = $1 AND expires_at > now()")
        .bind(session_hash(&headers)?.as_slice())
        .execute(&state.pool)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(unauthorized());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_is_canonical_across_registration_login_and_invites() {
        assert_eq!(
            normalize_email(" Alice+work@Example.org ").unwrap(),
            "alice+work@example.org"
        );
        for address in [
            "a@@b",
            "a@",
            "a b@example.org",
            "Bob <bob@example.org>",
            "a\0b@example.org",
        ] {
            assert!(normalize_email(address).is_err());
        }
    }

    #[test]
    fn same_password_gets_distinct_argon2id_salts() {
        let first = hash_password("a local passphrase").unwrap();
        let second = hash_password("a local passphrase").unwrap();
        assert!(first.starts_with("$argon2id$v=19$"));
        assert_ne!(first, second);
    }
}
