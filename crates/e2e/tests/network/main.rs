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
    let options = test_database_options(&url)?.options([("search_path", &schema)]);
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

fn test_database_options(url: &str) -> Result<PgConnectOptions> {
    ensure!(
        (url.starts_with("postgres://") || url.starts_with("postgresql://"))
            && !url.contains(['?', '#'])
            && !url.chars().any(|c| c.is_whitespace() || c.is_control()),
        "TEST_DATABASE_URL must be a PostgreSQL URL without query or fragment"
    );
    // PgConnectOptions otherwise fills a missing host from PGHOST or localhost.
    let authority = url.split('/').nth(2).unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    ensure!(
        !host.is_empty() && !host.starts_with(':'),
        "TEST_DATABASE_URL must explicitly name a loopback host"
    );
    let options = url.parse::<PgConnectOptions>()?;
    ensure!(
        matches!(
            options.get_host(),
            "127.0.0.1" | "localhost" | "::1" | "[::1]"
        ) && options.get_port() != 0
            && options.get_database().is_some_and(|name| name.len() > 5
                && name.ends_with("_test")
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
        "TEST_DATABASE_URL must name a loopback database ending in _test"
    );
    Ok(options)
}

#[test]
fn test_database_url_accepts_local_test_databases() {
    for host in ["127.0.0.1", "localhost", "[::1]"] {
        for scheme in ["postgres", "postgresql"] {
            let url = format!("{scheme}://test:test@{host}:55433/nerveboard_test");
            assert!(test_database_options(&url).is_ok(), "{url}");
        }
    }
}

#[test]
fn test_database_url_rejects_unsafe_targets_before_connecting() {
    for url in [
        // Explicit synthetic credentials avoid consulting pgpass during parsing.
        "postgres://test:test@localhost/production",
        "postgres://test:test@db.example.org/nerveboard_test",
        "postgres://test:test@127.0.0.1.example.org/nerveboard_test",
        "postgres://test:test@0.0.0.0/nerveboard_test",
        "postgres:///nerveboard_test",
        "postgres://test@/nerveboard_test",
        "postgres://:55433/nerveboard_test",
        "postgres://test:test@localhost:0/nerveboard_test",
        "postgres://localhost/nerveboard_test?host=db.example.org",
        "postgres://localhost/nerveboard_test?dbname=production",
        "postgres://localhost/nerveboard_test?options=-csearch_path=public",
        "postgres://localhost/nerveboard_test#fragment",
        "\npostgres://localhost/nerveboard_test",
        "host=localhost dbname=nerveboard_test",
        "",
    ] {
        assert!(test_database_options(url).is_err(), "{url}");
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
