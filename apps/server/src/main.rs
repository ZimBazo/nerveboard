use std::{env, net::SocketAddr, time::Duration};

use anyhow::{Context, Result, bail};
use nerveboard_server::{AppState, migrate, router};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

fn registration_allowed(bind: SocketAddr, setting: Option<&str>) -> Result<bool> {
    match setting {
        None => Ok(bind.ip().is_loopback()),
        Some("true" | "1") => Ok(true),
        Some("false" | "0") => Ok(false),
        Some(_) => bail!("NERVEBOARD_ALLOW_REGISTRATION must be true or false"),
    }
}

fn optional_env(name: &str) -> Result<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(_) => bail!("{name} must be valid UTF-8"),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let bind = optional_env("NERVEBOARD_BIND")?
        .as_deref()
        .unwrap_or("127.0.0.1:8787")
        .parse()
        .context("NERVEBOARD_BIND must be an IP address and port")?;
    let allow_registration = registration_allowed(
        bind,
        optional_env("NERVEBOARD_ALLOW_REGISTRATION")?.as_deref(),
    )?;
    let database_url = env::var("DATABASE_URL").context("DATABASE_URL is required")?;
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(5))
        .connect(&database_url)
        .await
        .context("connecting to PostgreSQL")?;
    migrate(&pool).await.context("migrating database")?;

    let listener = TcpListener::bind(bind).await?;
    tracing::info!(address = %listener.local_addr()?, allow_registration, "Nervboard listening");
    axum::serve(listener, router(AppState::new(pool, allow_registration)))
        .with_graceful_shutdown(async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                tracing::error!(%error, "error waiting for shutdown");
            }
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_defaults_to_open_registration() {
        let local = "127.0.0.1:8787".parse().unwrap();
        let public = "0.0.0.0:8787".parse().unwrap();
        assert!(registration_allowed(local, None).unwrap());
        assert!(!registration_allowed(public, None).unwrap());
        assert!(!registration_allowed(local, Some("false")).unwrap());
        assert!(registration_allowed(public, Some("true")).unwrap());
        assert!(registration_allowed(local, Some("typo")).is_err());
    }
}
