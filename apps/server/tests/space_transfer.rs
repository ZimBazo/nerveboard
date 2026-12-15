use std::env;

use anyhow::{Result, ensure};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use nerveboard_core::{Member, Role, Session, Space, Workspace};
use nerveboard_server::{app, migrate};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgPool, postgres::PgConnectOptions};
use tower::ServiceExt;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL with permission to create a schema"]
async fn transfer_space_ownership() -> Result<()> {
    let schema = format!("transfer_{}", Uuid::now_v7().simple());
    let options = env::var("TEST_DATABASE_URL")?
        .parse::<PgConnectOptions>()?
        .options([("search_path", schema.as_str())]);
    ensure!(
        options
            .get_database()
            .is_some_and(|db| db.ends_with("_test"))
    );
    let pool = PgPool::connect_with(options).await?;
    sqlx::query(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&pool)
        .await?;
    // Keep every connection in the same private schema and clean up even on assertion failure.
    let result = tokio::spawn(exercise_transfer(pool.clone())).await;
    sqlx::query(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(&pool)
        .await?;
    result?
}

struct Api(Router);

impl Api {
    async fn request(
        &self,
        actor: Option<&Session>,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(actor) = actor {
            request = request.header(header::AUTHORIZATION, format!("Bearer {}", actor.token));
        }
        let body = if body.is_null() {
            Body::empty()
        } else {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        };
        let response = self
            .0
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, value)
    }

    async fn create(&self, actor: &Session, path: &str, body: Value) -> Value {
        let (status, value) = self.request(Some(actor), Method::POST, path, body).await;
        assert_eq!(status, StatusCode::CREATED, "{path}");
        value
    }

    async fn register(&self, name: &str) -> Session {
        let input = json!({
            "email": format!("{name}@example.org"),
            "display_name": name,
            "password": "test-password"
        });
        let (status, value) = self
            .request(None, Method::POST, "/auth/register", input)
            .await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_value(value).unwrap()
    }

    async fn add(&self, actor: &Session, path: &str, user: &Session, role: Role) {
        let input = json!({"email": user.user.email, "role": role});
        self.create(actor, path, input).await;
    }

    async fn transfer(&self, actor: &Session, path: &str, to: &Session) -> (StatusCode, Value) {
        let path = format!("{path}/{}/transfer", to.user.id);
        self.request(Some(actor), Method::POST, &path, Value::Null)
            .await
    }

    async fn assert_transfer(&self, actor: &Session, path: &str, to: &Session) {
        let (status, value) = self.transfer(actor, path, to).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_value::<Member>(value).unwrap(),
            Member {
                user: to.user.clone(),
                role: Role::Owner,
            }
        );
    }

    async fn remove(&self, actor: &Session, path: &str, user: &Session) -> (StatusCode, Value) {
        let path = format!("{path}/{}", user.user.id);
        self.request(Some(actor), Method::DELETE, &path, Value::Null)
            .await
    }

    async fn members(&self, actor: &Session, path: &str) -> Vec<Member> {
        let (status, value) = self
            .request(Some(actor), Method::GET, path, Value::Null)
            .await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_value(value).unwrap()
    }
}

async fn exercise_transfer(pool: PgPool) -> Result<()> {
    use Role::{Admin, Owner, Viewer};
    migrate(&pool).await?;
    let api = Api(app(pool));
    let company = api.register("company").await;
    let owner = api.register("owner").await;
    let member = api.register("member").await;
    let admin = api.register("admin").await;
    let workspace: Workspace = serde_json::from_value(
        api.create(&company, "/workspaces", json!({"name": "Company"}))
            .await,
    )?;
    let workspace_path = format!("/workspaces/{}", workspace.id);
    let staff = format!("{workspace_path}/members");
    api.add(&company, &staff, &owner, Admin).await;
    api.add(&company, &staff, &member, Role::Member).await;
    api.add(&company, &staff, &admin, Role::Member).await;
    let spaces = format!("{workspace_path}/spaces");
    let space: Space =
        serde_json::from_value(api.create(&owner, &spaces, json!({"name": "Team"})).await)?;
    let other: Space =
        serde_json::from_value(api.create(&owner, &spaces, json!({"name": "Other"})).await)?;
    let team = format!("/spaces/{}/members", space.id);
    let other_team = format!("/spaces/{}/members", other.id);
    api.add(&owner, &team, &member, Role::Member).await;
    api.add(&owner, &team, &admin, Admin).await;

    let (status, error) = api.remove(&company, &staff, &owner).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["code"], "space_owner");
    assert_eq!(
        api.transfer(&owner, &team, &company).await.0,
        StatusCode::NOT_FOUND
    );
    api.add(&owner, &team, &company, Viewer).await;
    for (actor, target) in [
        (&owner, &owner),
        (&owner, &company),
        (&company, &member),
        (&admin, &member),
        (&member, &admin),
    ] {
        assert_eq!(
            api.transfer(actor, &team, target).await.0,
            StatusCode::FORBIDDEN
        );
    }

    let before = api.members(&company, &staff).await;
    api.assert_transfer(&owner, &team, &member).await;
    assert_eq!(
        api.remove(&owner, &team, &member).await.0,
        StatusCode::FORBIDDEN
    );
    // The previous owner is now an admin and is eligible to receive the space back.
    api.assert_transfer(&member, &team, &owner).await;

    let (first, second) = tokio::join!(
        api.transfer(&owner, &team, &member),
        api.transfer(&owner, &team, &admin),
    );
    let winner = match (first.0, second.0) {
        (StatusCode::OK, StatusCode::FORBIDDEN) => &member,
        (StatusCode::FORBIDDEN, StatusCode::OK) => &admin,
        statuses => panic!("expected exactly one successful transfer, got {statuses:?}"),
    };
    let members = api.members(winner, &team).await;
    let owners: Vec<_> = members
        .iter()
        .filter(|m| m.role == Owner)
        .map(|m| m.user.id)
        .collect();
    assert_eq!(owners, [winner.user.id]);
    assert!(
        members
            .iter()
            .any(|m| m.user == owner.user && m.role == Admin)
    );
    assert_eq!(api.members(&company, &staff).await, before);
    assert_eq!(
        api.remove(&company, &staff, winner).await.0,
        StatusCode::CONFLICT
    );
    // The creator still owns the other space until its own handoff.
    let (status, error) = api.remove(&company, &staff, &owner).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["code"], "space_owner");
    api.add(&owner, &other_team, winner, Role::Member).await;
    api.assert_transfer(&owner, &other_team, winner).await;
    assert!(
        api.members(winner, &other_team)
            .await
            .iter()
            .any(|m| m.user == owner.user && m.role == Admin)
    );
    assert_eq!(
        api.remove(&company, &staff, &owner).await.0,
        StatusCode::NO_CONTENT
    );
    for path in [&staff, &team, &other_team] {
        assert!(
            api.members(winner, path)
                .await
                .iter()
                .all(|m| m.user != owner.user)
        );
    }

    // The new owner's view must retain both original IDs, names, workspace and owner roles.
    let (status, value) = api
        .request(Some(winner), Method::GET, &spaces, Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    let retained = serde_json::from_value::<Vec<Space>>(value)?;
    assert_eq!(retained.len(), 2);
    assert!(retained.contains(&space));
    assert!(retained.contains(&other));
    Ok(())
}
