//! PostgreSQL store tests. They need the dev database:
//! `docker compose up -d postgres`, then `cargo make test-db`.
//! Each test gets its own fresh database with the migrations applied.

use sqlx::PgPool;
use time::macros::datetime;
use wyrmwire_account_service::accounts::{Accounts, LoginError, RecoverError};
use wyrmwire_account_service::clock::ManualClock;
use wyrmwire_account_service::hash::Hasher;
use wyrmwire_account_service::store::{
    AccountKey, AccountStore, LockState, NewAccount, PgStore, StoreError,
};

fn new_account(username: &str) -> NewAccount {
    NewAccount {
        username: username.to_owned(),
        username_key: username.to_ascii_lowercase(),
        password_hash: "password hash".to_owned(),
        recovery_code_hashes: vec!["first".to_owned(), "second".to_owned()],
        created_at: datetime!(2026-12-03 12:00 UTC),
        public_key: KEY,
    }
}

const KEY: AccountKey = [1; 32];
const OTHER_KEY: AccountKey = [2; 32];

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn creates_and_finds_accounts(pool: PgPool) {
    let store = PgStore::new(pool);
    let id = store.create_account(new_account("Apollo")).await.unwrap();
    let found = store.find_by_key("apollo").await.unwrap().unwrap();
    assert_eq!(found.id, id);
    assert_eq!(found.username, "Apollo");
    assert_eq!(found.password_hash, "password hash");
    assert_eq!(found.login, LockState::default());
    assert_eq!(found.recovery, LockState::default());
    assert_eq!(found.public_key, Some(KEY));
    assert!(store.find_by_key("nobody").await.unwrap().is_none());
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn username_keys_are_unique(pool: PgPool) {
    let store = PgStore::new(pool);
    store.create_account(new_account("Apollo")).await.unwrap();
    assert!(matches!(
        store.create_account(new_account("APOLLO")).await,
        Err(StoreError::UsernameTaken)
    ));
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn saves_lock_states(pool: PgPool) {
    let store = PgStore::new(pool);
    let id = store.create_account(new_account("Apollo")).await.unwrap();
    let login = LockState {
        failures: 3,
        locked_until: None,
    };
    let recovery = LockState {
        failures: 0,
        locked_until: Some(datetime!(2026-12-03 12:15 UTC)),
    };
    store.set_login_lock(id, login).await.unwrap();
    store.set_recovery_lock(id, recovery).await.unwrap();
    let found = store.find_by_key("apollo").await.unwrap().unwrap();
    assert_eq!(found.login, login);
    assert_eq!(found.recovery, recovery);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn completing_recovery_uses_the_code_once(pool: PgPool) {
    let store = PgStore::new(pool);
    let id = store.create_account(new_account("Apollo")).await.unwrap();
    let locked = LockState {
        failures: 2,
        locked_until: Some(datetime!(2026-12-03 12:15 UTC)),
    };
    store.set_login_lock(id, locked).await.unwrap();
    store.set_recovery_lock(id, locked).await.unwrap();

    let codes = store.unused_recovery_codes(id).await.unwrap();
    let hashes: Vec<&str> = codes.iter().map(|c| c.hash.as_str()).collect();
    assert_eq!(hashes, ["first", "second"]);

    let first = codes[0].id;
    assert!(
        store
            .complete_recovery(id, first, "new hash".to_owned(), OTHER_KEY)
            .await
            .unwrap()
    );
    assert!(
        !store
            .complete_recovery(id, first, "other hash".to_owned(), KEY)
            .await
            .unwrap()
    );

    let found = store.find_by_key("apollo").await.unwrap().unwrap();
    assert_eq!(found.password_hash, "new hash");
    assert_eq!(found.public_key, Some(OTHER_KEY));
    assert_eq!(found.login, LockState::default());
    assert_eq!(found.recovery, LockState::default());
    let left = store.unused_recovery_codes(id).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].hash, "second");
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn replacing_codes_drops_the_old_ones(pool: PgPool) {
    let store = PgStore::new(pool);
    let id = store.create_account(new_account("Apollo")).await.unwrap();
    store
        .replace_recovery_codes(id, vec!["third".to_owned()])
        .await
        .unwrap();
    let codes = store.unused_recovery_codes(id).await.unwrap();
    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].hash, "third");
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn account_rules_work_on_postgres(pool: PgPool) {
    let accounts = Accounts::new(
        PgStore::new(pool),
        ManualClock::new(datetime!(2026-12-03 12:00 UTC)),
        Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1),
    );
    let signed_up = accounts
        .sign_up("Apollo", "dragon fire", KEY)
        .await
        .unwrap();
    for _ in 0..5 {
        let _ = accounts.log_in("Apollo", "wrong secret", KEY).await;
    }
    assert!(matches!(
        accounts.log_in("Apollo", "dragon fire", KEY).await,
        Err(LoginError::Locked { .. })
    ));

    let code = signed_up.recovery_codes[0].as_str();
    accounts
        .recover("Apollo", code, "new secret", OTHER_KEY)
        .await
        .unwrap();
    assert!(matches!(
        accounts.recover("Apollo", code, "newer secret", KEY).await,
        Err(RecoverError::InvalidCredentials)
    ));
    let logged_in = accounts.log_in("apollo", "new secret", KEY).await.unwrap();
    assert_eq!(logged_in.id, signed_up.account_id);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn replaces_the_public_key(pool: PgPool) {
    let store = PgStore::new(pool);
    let id = store.create_account(new_account("Apollo")).await.unwrap();
    store.set_public_key(id, OTHER_KEY).await.unwrap();
    let found = store.find_by_key("apollo").await.unwrap().unwrap();
    assert_eq!(found.public_key, Some(OTHER_KEY));
}
