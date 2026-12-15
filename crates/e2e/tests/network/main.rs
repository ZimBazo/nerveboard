use std::{env, panic::AssertUnwindSafe, time::Duration};

use anyhow::{Context, Result, ensure};
use futures_util::FutureExt;
use nerveboard_client::Client;
use nerveboard_core::{AddMember, ApiError, LoginRequest, RegisterRequest, Role, Session, Space};
use sqlx::{AssertSqlSafe, Executor, PgPool, postgres::PgConnectOptions};
use tokio::{net::TcpListener, task::JoinSet, time::timeout};
use uuid::Uuid;

mod issues;
mod links;
mod live;
mod pages;
mod recovery;

struct Server {
    tasks: JoinSet<std::io::Result<()>>,
    options: PgConnectOptions,
    listener: std::net::TcpListener,
}

impl Server {
    async fn start(&mut self) -> Result<Client> {
        self.tasks.shutdown().await;
        let pool = PgPool::connect_with(self.options.clone()).await?;
        // Keep the port reserved across restarts, including between routers.
        let listener = TcpListener::from_std(self.listener.try_clone()?)?;
        let client = Client::new(&format!("http://{}", listener.local_addr()?))?;
        self.tasks
            .spawn(axum::serve(listener, nerveboard_server::app(pool)).into_future());
        Ok(client)
    }
}

async fn with_server(test: impl AsyncFnOnce(&mut Server) -> Result<()>) -> Result<()> {
    let url = env::var("TEST_DATABASE_URL")
        .context("Set TEST_DATABASE_URL to a PostgreSQL test database")?;
    // Only the generated identifier enters SQL. Every connection (including after
    // a restart) uses this schema alone, with no fallback to public.
    let schema = format!("nerveboard_e2e_{}", Uuid::now_v7().simple());
    let options = url
        .parse::<PgConnectOptions>()?
        .options([("search_path", &schema)]);
    ensure!(
        (url.starts_with("postgres://") || url.starts_with("postgresql://"))
            && options.get_database().is_some_and(|name| !name.is_empty()),
        "TEST_DATABASE_URL must name a PostgreSQL test database"
    );
    let db = PgPool::connect_with(options.clone()).await?;
    let mut server = Server {
        tasks: JoinSet::new(),
        options,
        listener: TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await?
            .into_std()?,
    };
    db.execute(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .await?;
    let run = async {
        let path: String = sqlx::query_scalar("SHOW search_path")
            .fetch_one(&db)
            .await?;
        ensure!(path == schema, "PostgreSQL did not select the test schema");
        nerveboard_server::migrate(&db).await?;
        test(&mut server).await
    };
    let result = AssertUnwindSafe(timeout(Duration::from_secs(60), run))
        .catch_unwind()
        .await;
    server.tasks.shutdown().await;
    db.execute(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .await?;
    db.close().await;
    match result {
        Ok(result) => result.context("network scenario exceeded 60 seconds")?,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

const PASSWORD: &str = "network test password";

async fn register(client: &Client, name: &str) -> Result<Session> {
    client
        .register(&RegisterRequest {
            display_name: name.into(),
            email: format!("{name}@example.org").to_lowercase(),
            password: PASSWORD.into(),
        })
        .await
}

async fn login(client: &Client, email: String) -> Result<Session> {
    client
        .login(&LoginRequest {
            email,
            password: PASSWORD.into(),
        })
        .await
}

async fn shared_space(client: &Client) -> Result<(Client, Client, Space)> {
    let alice = client.with_token(&register(client, "Alice").await?.token);
    let bob = register(client, "Bob").await?;
    let workspace = alice.create_workspace("Company").await?;
    let space = alice.create_space(workspace.id, "Delivery").await?;
    let member = AddMember {
        email: bob.user.email,
        role: Role::Member,
    };
    alice.add_workspace_member(workspace.id, &member).await?;
    alice.add_space_member(space.id, &member).await?;
    Ok((alice, client.with_token(&bob.token), space))
}

#[track_caller]
fn expect_error<T>(result: Result<T>, code: &str) {
    let Err(error) = result else {
        panic!("expected API error {code}")
    };
    assert_eq!(
        error
            .downcast_ref::<ApiError>()
            .map(|err| err.code.as_str()),
        Some(code),
        "{error:#}"
    );
}
