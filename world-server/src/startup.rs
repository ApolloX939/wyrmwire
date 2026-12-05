//! Startup: connect to PostgreSQL, retrying while it comes up, and bring
//! the schema up to date. The same as the account service's.

use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{ConnectOptions, Connection};
use thiserror::Error;
use tokio::time::Instant;

use crate::config::DatabaseConfig;
use crate::store::{PgStore, StoreError};

/// Time between connection attempts.
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// PostgreSQL's "the database system is starting up" error code.
const STARTING_UP: &str = "57P03";

/// Why startup failed.
#[derive(Debug, Error)]
pub enum StartupError {
    #[error("bad database URL: {0}")]
    BadUrl(#[source] sqlx::Error),
    #[error("database not reachable: {0}")]
    Unreachable(#[source] sqlx::Error),
    #[error("couldn't connect to the database: {0}")]
    Connect(#[source] sqlx::Error),
    #[error("couldn't update the database schema: {0}")]
    Migrate(#[source] StoreError),
}

/// Connects using the config and runs the migrations.
pub async fn open_store(config: &DatabaseConfig) -> Result<PgStore, StartupError> {
    let options: PgConnectOptions = config.url.parse().map_err(StartupError::BadUrl)?;
    open_store_with(options, config.connect_timeout(), config.max_connections).await
}

/// Connects, retrying for up to `timeout` while the database isn't up yet,
/// then runs the migrations.
pub async fn open_store_with(
    options: PgConnectOptions,
    timeout: Duration,
    max_connections: u32,
) -> Result<PgStore, StartupError> {
    let pool = connect(options, timeout, max_connections).await?;
    let store = PgStore::new(pool);
    store.migrate().await.map_err(StartupError::Migrate)?;
    Ok(store)
}

async fn connect(
    options: PgConnectOptions,
    timeout: Duration,
    max_connections: u32,
) -> Result<PgPool, StartupError> {
    let deadline = Instant::now() + timeout;
    // Try one plain connection at a time: it fails fast with the real
    // cause, where a pool would wait out its own timeout first.
    loop {
        match options.connect().await {
            Ok(probe) => {
                // Closing is a courtesy; the pool connects fresh anyway.
                let _ = probe.close().await;
                return PgPoolOptions::new()
                    .max_connections(max_connections)
                    .connect_with(options)
                    .await
                    .map_err(StartupError::Connect);
            }
            Err(err) if !is_not_up_yet(&err) => return Err(StartupError::Connect(err)),
            Err(err) if Instant::now() >= deadline => return Err(StartupError::Unreachable(err)),
            Err(err) => {
                eprintln!("Database not reachable yet ({err}); retrying.");
                tokio::time::sleep(RETRY_DELAY).await;
            }
        }
    }
}

/// Errors that mean the database may just not be up yet.
fn is_not_up_yet(err: &sqlx::Error) -> bool {
    match err {
        sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut => true,
        sqlx::Error::Database(db) => db.code().as_deref() == Some(STARTING_UP),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn config(url: &str, timeout_secs: u64) -> DatabaseConfig {
        DatabaseConfig {
            url: url.to_owned(),
            connect_timeout_secs: timeout_secs,
            max_connections: 2,
        }
    }

    #[tokio::test]
    async fn a_bad_url_fails_right_away() {
        let err = open_store(&config("not a url", 30)).await.unwrap_err();
        assert!(matches!(err, StartupError::BadUrl(_)), "{err}");
    }

    // Nothing listens on port 1, so connecting is refused.
    const UNREACHABLE: &str = "postgres://wyrmwire:x@127.0.0.1:1/wyrmwire_world";

    #[tokio::test]
    async fn gives_up_when_the_timeout_is_zero() {
        let err = open_store(&config(UNREACHABLE, 0)).await.unwrap_err();
        assert!(matches!(err, StartupError::Unreachable(_)), "{err}");
    }

    #[tokio::test]
    async fn retries_until_the_timeout() {
        let start = Instant::now();
        let err = open_store(&config(UNREACHABLE, 2)).await.unwrap_err();
        assert!(matches!(err, StartupError::Unreachable(_)), "{err}");
        assert!(
            start.elapsed() >= Duration::from_secs(2),
            "{:?}",
            start.elapsed()
        );
    }
}
