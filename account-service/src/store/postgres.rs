//! The PostgreSQL store. Queries are checked when they run, and the
//! integration tests in `tests/postgres_store.rs` run every one of them.

use sqlx::{PgPool, Postgres, Transaction};
use time::OffsetDateTime;

use super::{
    AccountId, AccountKey, AccountRecord, AccountStore, LockState, NewAccount, RecoveryCodeId,
    StoreError, StoredCode,
};

/// Keeps accounts in PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Brings the database schema up to date.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .map_err(backend)
    }
}

#[derive(sqlx::FromRow)]
struct AccountRow {
    id: i64,
    username: String,
    password_hash: String,
    login_failures: i32,
    login_locked_until: Option<OffsetDateTime>,
    recovery_failures: i32,
    recovery_locked_until: Option<OffsetDateTime>,
    public_key: Option<Vec<u8>>,
}

impl AccountRow {
    fn into_record(self) -> AccountRecord {
        AccountRecord {
            id: AccountId(self.id),
            username: self.username,
            password_hash: self.password_hash,
            login: lock_state(self.login_failures, self.login_locked_until),
            recovery: lock_state(self.recovery_failures, self.recovery_locked_until),
            // The column only holds 32-byte keys.
            public_key: self.public_key.and_then(|key| key.try_into().ok()),
        }
    }
}

fn backend(err: impl std::error::Error + Send + Sync + 'static) -> StoreError {
    StoreError::Backend(Box::new(err))
}

fn lock_state(failures: i32, locked_until: Option<OffsetDateTime>) -> LockState {
    LockState {
        failures: failures.try_into().unwrap_or(0),
        locked_until,
    }
}

fn failures(lock: LockState) -> i32 {
    lock.failures.try_into().unwrap_or(i32::MAX)
}

async fn insert_codes(
    tx: &mut Transaction<'_, Postgres>,
    id: AccountId,
    code_hashes: &[String],
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO recovery_codes (account_id, code_hash)
         SELECT $1, hash FROM UNNEST($2::TEXT[]) WITH ORDINALITY AS t(hash, n)
         ORDER BY n",
    )
    .bind(id.0)
    .bind(code_hashes)
    .execute(&mut **tx)
    .await
    .map_err(backend)?;
    Ok(())
}

impl AccountStore for PgStore {
    async fn create_account(&self, account: NewAccount) -> Result<AccountId, StoreError> {
        let mut tx = self.pool.begin().await.map_err(backend)?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO accounts (username, username_key, password_hash, created_at, public_key)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id",
        )
        .bind(&account.username)
        .bind(&account.username_key)
        .bind(&account.password_hash)
        .bind(account.created_at)
        .bind(&account.public_key[..])
        .fetch_one(&mut *tx)
        .await
        .map_err(|err| match err.as_database_error() {
            Some(db) if db.is_unique_violation() => StoreError::UsernameTaken,
            _ => backend(err),
        })?;
        let id = AccountId(id);
        insert_codes(&mut tx, id, &account.recovery_code_hashes).await?;
        tx.commit().await.map_err(backend)?;
        Ok(id)
    }

    async fn find_by_key(&self, username_key: &str) -> Result<Option<AccountRecord>, StoreError> {
        let row: Option<AccountRow> = sqlx::query_as(
            "SELECT id, username, password_hash,
                    login_failures, login_locked_until,
                    recovery_failures, recovery_locked_until, public_key
             FROM accounts WHERE username_key = $1",
        )
        .bind(username_key)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?;
        Ok(row.map(AccountRow::into_record))
    }

    async fn set_login_lock(&self, id: AccountId, lock: LockState) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE accounts SET login_failures = $2, login_locked_until = $3 WHERE id = $1",
        )
        .bind(id.0)
        .bind(failures(lock))
        .bind(lock.locked_until)
        .execute(&self.pool)
        .await
        .map_err(backend)?;
        Ok(())
    }

    async fn set_recovery_lock(&self, id: AccountId, lock: LockState) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE accounts SET recovery_failures = $2, recovery_locked_until = $3 WHERE id = $1",
        )
        .bind(id.0)
        .bind(failures(lock))
        .bind(lock.locked_until)
        .execute(&self.pool)
        .await
        .map_err(backend)?;
        Ok(())
    }

    async fn set_public_key(&self, id: AccountId, key: AccountKey) -> Result<(), StoreError> {
        sqlx::query("UPDATE accounts SET public_key = $2 WHERE id = $1")
            .bind(id.0)
            .bind(&key[..])
            .execute(&self.pool)
            .await
            .map_err(backend)?;
        Ok(())
    }

    async fn unused_recovery_codes(&self, id: AccountId) -> Result<Vec<StoredCode>, StoreError> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, code_hash FROM recovery_codes
             WHERE account_id = $1 AND NOT used
             ORDER BY id",
        )
        .bind(id.0)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;
        Ok(rows
            .into_iter()
            .map(|(id, hash)| StoredCode {
                id: RecoveryCodeId(id),
                hash,
            })
            .collect())
    }

    async fn complete_recovery(
        &self,
        id: AccountId,
        code: RecoveryCodeId,
        password_hash: String,
        public_key: AccountKey,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool.begin().await.map_err(backend)?;
        // Only one request can flip `used`, so a code can't be used twice.
        let used = sqlx::query(
            "UPDATE recovery_codes SET used = TRUE
             WHERE id = $1 AND account_id = $2 AND NOT used",
        )
        .bind(code.0)
        .bind(id.0)
        .execute(&mut *tx)
        .await
        .map_err(backend)?;
        if used.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE accounts SET password_hash = $2, public_key = $3,
                 login_failures = 0, login_locked_until = NULL,
                 recovery_failures = 0, recovery_locked_until = NULL
             WHERE id = $1",
        )
        .bind(id.0)
        .bind(password_hash)
        .bind(&public_key[..])
        .execute(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        Ok(true)
    }

    async fn replace_recovery_codes(
        &self,
        id: AccountId,
        code_hashes: Vec<String>,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(backend)?;
        sqlx::query("DELETE FROM recovery_codes WHERE account_id = $1")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        insert_codes(&mut tx, id, &code_hashes).await?;
        tx.commit().await.map_err(backend)?;
        Ok(())
    }
}
