use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use nerveboard_core::ApiError;
use nerveboard_server::{AppState, router};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

async fn reject(request: Request<Body>, registration: bool, status: StatusCode) -> ApiError {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres:///test")
        .unwrap();
    pool.close().await;
    let response = router(AppState::new(pool, registration))
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), status);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn registration_policy_and_malformed_json_are_enforced_before_storage() {
    let register =
        || Request::post("/api/v1/auth/register").header(header::CONTENT_TYPE, "application/json");
    let request = register()
        .body(Body::from(
            r#"{"email":"alice@example.org","display_name":"Alice","password":"server-test"}"#,
        ))
        .unwrap();
    let error = reject(request, false, StatusCode::FORBIDDEN).await;
    assert_eq!(error.code, "registration_disabled");

    let request = register()
        .body(Body::from(r#"{"password":"server-test""#))
        .unwrap();
    let error = reject(request, true, StatusCode::BAD_REQUEST).await;
    assert_eq!(error.code, "invalid_request");
    assert!(!error.message.contains("server-test"));
}

#[tokio::test]
async fn protected_requests_reject_missing_or_ambiguous_credentials() {
    let request = Request::get("/api/v1/workspaces")
        .body(Body::empty())
        .unwrap();
    let error = reject(request, true, StatusCode::UNAUTHORIZED).await;
    assert_eq!(error.code, "unauthorized");

    let request = Request::get("/api/v1/me")
        .header(header::AUTHORIZATION, format!("Bearer {}", "a".repeat(43)))
        .header(header::AUTHORIZATION, format!("Bearer {}", "b".repeat(43)))
        .body(Body::empty())
        .unwrap();
    let error = reject(request, true, StatusCode::UNAUTHORIZED).await;
    assert_eq!(error.code, "unauthorized");
}
