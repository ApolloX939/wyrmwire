//! Startup against PostgreSQL. Needs the dev database; see
//! `tests/postgres_store.rs`.

use sqlx::PgPool;
use sqlx::postgres::PgConnectOptions;
use wyrmwire_account_service::startup::{StartupError, open_store_with};
use wyrmwire_account_service::store::AccountStore;

fn options(pool: &PgPool) -> PgConnectOptions {
    pool.connect_options().as_ref().clone()
}

#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn connects_and_migrates(pool: PgPool) {
    let store = open_store_with(options(&pool), std::time::Duration::ZERO, 2)
        .await
        .unwrap();
    assert!(store.find_by_key("nobody").await.unwrap().is_none());
}

#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn migrating_twice_is_safe(pool: PgPool) {
    open_store_with(options(&pool), std::time::Duration::ZERO, 2)
        .await
        .unwrap();
    open_store_with(options(&pool), std::time::Duration::ZERO, 2)
        .await
        .unwrap();
}

#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn a_wrong_password_fails_without_retrying(pool: PgPool) {
    let start = std::time::Instant::now();
    let wrong = options(&pool).password("not the password");
    let err = open_store_with(wrong, std::time::Duration::from_secs(30), 2)
        .await
        .unwrap_err();
    assert!(matches!(err, StartupError::Connect(_)), "{err}");
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
}
