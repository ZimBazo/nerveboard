use std::time::Duration;

use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, Request, WebSocketUpgrade, ws::Message},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post},
};
use nerveboard_client::Client;
use nerveboard_core::{
    ApiError, ClientMessage, IssueStatus, LoginRequest, Role, ServerMessage, UpdateIssue,
};
use nerveboard_whiteboard::{Point, Shape, ShapeKind};
use serde_json::json;
use tokio::{net::TcpListener, time::timeout};
use uuid::Uuid;

const TOKEN: &str = "test-session-42";

async fn serve(api: Router) -> Result<Client> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = Router::new().nest("/proxy/api/v1", api);
    tokio::spawn(axum::serve(listener, app).into_future());
    Client::new(&format!("http://{addr}/proxy/"))
}

async fn authorized(request: Request, next: Next) -> Response {
    if request
        .headers()
        .get(header::AUTHORIZATION)
        .is_some_and(|v| v == "Bearer test-session-42")
    {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

#[test]
fn server_url_and_client_contract() {
    fn check<T: Clone + Send + Sync>() {}
    check::<Client>();
    assert!(Client::new("https://[::1]:8787/api/v1/").is_ok());
    for url in [
        "",
        "localhost:8787",
        "file:///tmp",
        "http://user:pass@host/",
        "https://host/?token=abc",
        "https://host/#page",
    ] {
        assert!(Client::new(url).is_err(), "accepted {url}");
    }
}

#[tokio::test]
async fn sessions_are_independent_and_logout_has_no_body() -> Result<()> {
    let app = Router::new()
        .route("/auth/logout", post(|| async { StatusCode::NO_CONTENT }))
        .route_layer(middleware::from_fn(authorized))
        .route(
            "/auth/login",
            post(|Json(req): Json<LoginRequest>| async move {
                Json(json!({"token": TOKEN, "user": {
                    "id": Uuid::now_v7(), "email": req.email, "display_name": "Lee"
                }}))
            }),
        );
    let anonymous = serve(app).await?;
    let session = anonymous
        .login(&LoginRequest {
            email: "lee@example.org".into(),
            password: "pass".into(),
        })
        .await?;
    assert_eq!(session.user.email, "lee@example.org");
    let signed_in = anonymous.with_token(&session.token);
    assert!(!format!("{signed_in:?}").contains(TOKEN));
    signed_in.clone().logout().await?;
    assert!(
        anonymous
            .logout()
            .await
            .unwrap_err()
            .to_string()
            .contains("401")
    );
    Ok(())
}

#[tokio::test]
async fn manage_workspace_and_space_members() -> Result<()> {
    let workspace = Uuid::now_v7();
    let space = Uuid::now_v7();
    let user = Uuid::now_v7();
    let member = patch(move |Json(body): Json<serde_json::Value>| async move {
        Json(json!({
            "user": {"id": user, "email": "lee@example.org", "display_name": "Lee"},
            "role": body["role"]
        }))
    })
    .delete(|| async { StatusCode::NO_CONTENT });
    let app = Router::new()
        .route(
            &format!("/workspaces/{workspace}/members/{user}"),
            member.clone(),
        )
        .route(&format!("/spaces/{space}/members/{user}"), member)
        .layer(middleware::from_fn(authorized));
    let client = serve(app).await?.with_token(TOKEN);

    let updated = client
        .change_workspace_role(workspace, user, Role::Admin)
        .await?;
    assert_eq!((updated.user.id, updated.role), (user, Role::Admin));
    let updated = client.change_space_role(space, user, Role::Viewer).await?;
    assert_eq!((updated.user.id, updated.role), (user, Role::Viewer));
    client.remove_space_member(space, user).await?;
    client.remove_workspace_member(workspace, user).await?;
    Ok(())
}

#[tokio::test]
async fn transfer_space_posts_no_body_and_returns_the_new_owner() -> Result<()> {
    let space = Uuid::now_v7();
    let user = Uuid::now_v7();
    let app = Router::new()
        .route(
            &format!("/spaces/{space}/members/{user}/transfer"),
            post(move |body: String| async move {
                if !body.is_empty() {
                    return Err(StatusCode::BAD_REQUEST);
                }
                Ok(Json(json!({
                    "user": {"id": user, "email": "lee@example.org", "display_name": "Lee"},
                    "role": "owner"
                })))
            }),
        )
        .layer(middleware::from_fn(authorized));
    let client = serve(app).await?.with_token(TOKEN);
    let owner = client.transfer_space(space, user).await?;
    assert_eq!((owner.user.id, owner.role), (user, Role::Owner));
    Ok(())
}

#[tokio::test]
async fn membership_errors_keep_the_server_reason() -> Result<()> {
    let app = Router::new()
        .route(
            "/workspaces/{id}/members/{user}",
            patch(|| async {
                (
                    StatusCode::CONFLICT,
                    Json(json!({"code":"last_owner", "message":"Keep one owner"})),
                )
            }),
        )
        .route(
            "/spaces/{id}/members/{user}",
            delete(|| async {
                (
                    StatusCode::FORBIDDEN,
                    Json(json!({"code":"forbidden", "message":"Cannot remove this member"})),
                )
            }),
        )
        .layer(middleware::from_fn(authorized));
    let client = serve(app).await?.with_token(TOKEN);
    let user = Uuid::now_v7();
    let conflict = client
        .change_workspace_role(Uuid::now_v7(), user, Role::Member)
        .await
        .unwrap_err();
    let denied = client
        .remove_space_member(Uuid::now_v7(), user)
        .await
        .unwrap_err();
    for (error, code, message) in [
        (conflict, "last_owner", "Keep one owner"),
        (denied, "forbidden", "Cannot remove this member"),
    ] {
        let api = error.downcast_ref::<ApiError>().unwrap();
        assert_eq!(api.code, code);
        assert_eq!(api.message, message);
    }
    Ok(())
}

#[tokio::test]
async fn authenticated_board_and_versioned_issue_requests() -> Result<()> {
    let space_id = Uuid::now_v7();
    let issue_id = Uuid::now_v7();
    let shape = Shape {
        id: Uuid::now_v7(),
        color: 0x123456,
        width: 2.0,
        kind: ShapeKind::Issue {
            at: Point { x: -1.5, y: 3.0 },
            issue_id,
        },
    };
    let stored = shape.clone();
    let board = format!("/spaces/{space_id}/board");
    let app = Router::new()
        .route(
            &board,
            get(move || async move { Json(vec![stored]) })
                .post(|Json(shape): Json<Shape>| async move { (StatusCode::CREATED, Json(shape)) }),
        )
        .route(
            &format!("{board}/{}", shape.id),
            delete(|| async { StatusCode::NO_CONTENT }),
        )
        .route(
            &format!("/issues/{issue_id}"),
            get(|| async { StatusCode::FORBIDDEN }).patch(
                move |Json(edit): Json<UpdateIssue>| async move {
                    Json(json!({ "id": issue_id, "space_id": space_id, "key": "TS-1",
                    "title": edit.title, "status": edit.status, "version": edit.version + 1 }))
                },
            ),
        )
        .layer(middleware::from_fn(authorized));
    let client = serve(app).await?.with_token(TOKEN);
    assert_eq!(client.add_shape(space_id, &shape).await?, shape);
    assert_eq!(client.board(space_id).await?, std::slice::from_ref(&shape));
    client.delete_shape(space_id, shape.id).await?;
    let edit = UpdateIssue {
        title: "Проверить".into(),
        status: IssueStatus::InProgress,
        start_date: None,
        due_date: None,
        assignee_id: Default::default(),
        version: 13,
    };
    let issue = client.update_issue(issue_id, &edit).await?;
    assert_eq!(issue.version, 14);
    assert_eq!(issue.title, edit.title);
    assert!(
        client
            .issue(issue_id)
            .await
            .unwrap_err()
            .to_string()
            .contains("403")
    );
    Ok(())
}

#[tokio::test]
async fn errors_preserve_api_code_without_echoing_credentials() -> Result<()> {
    let denied = || async {
        (
            StatusCode::FORBIDDEN,
            Json(json!({"code":"forbidden", "message":format!("Denied {TOKEN}")})),
        )
    };
    let app = Router::new()
        .route("/me", get(denied))
        .route("/pages/{id}/sync", get(denied))
        .route(
            "/workspaces",
            get(|| async { (StatusCode::BAD_GATEWAY, TOKEN) }),
        );
    let client = serve(app).await?.with_token(TOKEN);
    for error in [
        client.me().await.unwrap_err(),
        client.connect_page(Uuid::now_v7()).await.unwrap_err(),
    ] {
        assert_eq!(error.downcast_ref::<ApiError>().unwrap().code, "forbidden");
        assert!(error.to_string().contains("Denied"));
        assert!(!format!("{error:?}").contains(TOKEN));
    }
    let error = client.workspaces().await.unwrap_err();
    assert!(error.to_string().contains("502"));
    assert!(!format!("{error:?}").contains(TOKEN));
    Ok(())
}

#[tokio::test]
async fn web_socket_rejects_a_mismatched_accept_key() -> Result<()> {
    let app = Router::new().route(
        "/pages/{id}/sync",
        get(|| async {
            (
                StatusCode::SWITCHING_PROTOCOLS,
                [
                    (header::CONNECTION, "Upgrade"),
                    (header::UPGRADE, "websocket"),
                    (header::SEC_WEBSOCKET_ACCEPT, "wrong-key"),
                ],
            )
        }),
    );
    let error = serve(app)
        .await?
        .connect_page(Uuid::now_v7())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Invalid WebSocket handshake"));
    Ok(())
}

#[tokio::test]
async fn page_sync_handles_control_frames_and_delivers_own_changes() -> Result<()> {
    let app = Router::new()
        .route("/pages/{id}/sync", get(sync))
        .layer(middleware::from_fn(authorized));
    let client = serve(app).await?.with_token(TOKEN);
    let page_id = Uuid::now_v7();
    let change_id = Uuid::now_v7();
    let update = vec![0, 128, 255];
    let mut socket = client.connect_page(page_id).await?;
    let first = timeout(Duration::from_secs(5), socket.recv()).await??;
    let ServerMessage::Snapshot { snapshot } = first else {
        panic!("expected a snapshot")
    };
    assert_eq!(snapshot.page.id, page_id);
    socket
        .send(&ClientMessage::Push {
            change_id,
            update: update.clone(),
        })
        .await?;
    assert_eq!(
        timeout(Duration::from_secs(5), socket.recv()).await??,
        ServerMessage::Applied {
            change_id,
            revision: 1,
            update
        }
    );
    let ServerMessage::Error { error } = timeout(Duration::from_secs(5), socket.recv()).await??
    else {
        panic!("expected a server error before close")
    };
    assert_eq!(error.code, "forbidden");
    assert!(!error.message.contains(TOKEN));
    assert!(
        timeout(Duration::from_secs(5), socket.recv())
            .await?
            .is_err()
    );
    Ok(())
}

async fn sync(Path(id): Path<Uuid>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |mut ws| async move {
        ws.send(Message::Ping(vec![7].into())).await.unwrap();
        assert_eq!(ws.recv().await.unwrap().unwrap(), Message::Pong(vec![7].into()));
        let snapshot = json!({"type": "snapshot", "snapshot": {
            "page": {"id": id, "space_id": Uuid::now_v7(), "title": "Заметка", "revision": 0}, "update": []
        }});
        ws.send(Message::text(snapshot.to_string())).await.unwrap();
        let Message::Text(text) = ws.recv().await.unwrap().unwrap() else { panic!("expected text") };
        let ClientMessage::Push { change_id, update } = serde_json::from_str(&text).unwrap();
        let ack = json!({"type": "applied", "change_id": change_id, "revision": 1, "update": update});
        ws.send(Message::text(ack.to_string())).await.unwrap();
        let error = json!({"type": "error", "error": {"code": "forbidden", "message": format!("Revoked {TOKEN}")}});
        ws.send(Message::text(error.to_string())).await.unwrap();
        ws.send(Message::Close(None)).await.unwrap();
    })
}

#[tokio::test]
async fn health_uses_proxy_prefix_without_session() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = Router::new().route(
        "/proxy/health",
        get(|request: Request| async move {
            assert!(!request.headers().contains_key(header::AUTHORIZATION));
            Json(json!({"status":"ok"}))
        }),
    );
    tokio::spawn(axum::serve(listener, app).into_future());
    Client::new(&format!("http://{addr}/proxy/api/v1"))?
        .with_token(TOKEN)
        .health()
        .await
}
