//! Account storage. [`InMemoryStore`] is for tests; PostgreSQL comes later.

use std::future::Future;
use std::sync::Mutex;

use thiserror::Error;
use time::OffsetDateTime;

/// An account's database ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccountId(pub i64);

/// What sign-up saves.
#[derive(Debug, Clone)]
pub struct NewAccount {
    /// The username as typed.
    pub username: String,
    /// The lowercase form, unique across accounts.
    pub username_key: String,
    pub password_hash: String,
    pub recovery_code_hashes: Vec<String>,
    pub created_at: OffsetDateTime,
}

/// Failed attempts in a row, and when a lockout ends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LockState {
    pub failures: u32,
    pub locked_until: Option<OffsetDateTime>,
}

/// A stored account, as login needs it.
#[derive(Debug, Clone)]
pub struct AccountRecord {
    pub id: AccountId,
    pub username: String,
    pub password_hash: String,
    pub login: LockState,
}

/// Why the store couldn't do something.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("that username is taken")]
    UsernameTaken,
    #[error("storage failed: {0}")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Where accounts live.
pub trait AccountStore: Send + Sync {
    /// Saves a new account. Fails with [`StoreError::UsernameTaken`] if the
    /// username key is in use.
    fn create_account(
        &self,
        account: NewAccount,
    ) -> impl Future<Output = Result<AccountId, StoreError>> + Send;

    /// Finds an account by its lowercase username key.
    fn find_by_key(
        &self,
        username_key: &str,
    ) -> impl Future<Output = Result<Option<AccountRecord>, StoreError>> + Send;

    /// Saves the login failure count and lockout.
    fn set_login_lock(
        &self,
        id: AccountId,
        lock: LockState,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

#[derive(Debug)]
struct StoredAccount {
    record: AccountRecord,
    username_key: String,
    // Read once recovery is added.
    #[allow(dead_code)]
    recovery_code_hashes: Vec<String>,
}

/// Keeps accounts in memory. For tests.
#[derive(Debug, Default)]
pub struct InMemoryStore {
    accounts: Mutex<Vec<StoredAccount>>,
}

impl InMemoryStore {
    fn with_account<T>(
        &self,
        id: AccountId,
        f: impl FnOnce(&mut StoredAccount) -> T,
    ) -> Result<T, StoreError> {
        let mut accounts = self.accounts.lock().expect("store lock");
        accounts
            .iter_mut()
            .find(|a| a.record.id == id)
            .map(f)
            .ok_or_else(|| StoreError::Backend(format!("no account {}", id.0).into()))
    }
}

impl AccountStore for InMemoryStore {
    async fn create_account(&self, account: NewAccount) -> Result<AccountId, StoreError> {
        let mut accounts = self.accounts.lock().expect("store lock");
        if accounts
            .iter()
            .any(|a| a.username_key == account.username_key)
        {
            return Err(StoreError::UsernameTaken);
        }
        let id = AccountId(accounts.len() as i64 + 1);
        accounts.push(StoredAccount {
            record: AccountRecord {
                id,
                username: account.username,
                password_hash: account.password_hash,
                login: LockState::default(),
            },
            username_key: account.username_key,
            recovery_code_hashes: account.recovery_code_hashes,
        });
        Ok(id)
    }

    async fn find_by_key(&self, username_key: &str) -> Result<Option<AccountRecord>, StoreError> {
        let accounts = self.accounts.lock().expect("store lock");
        Ok(accounts
            .iter()
            .find(|a| a.username_key == username_key)
            .map(|a| a.record.clone()))
    }

    async fn set_login_lock(&self, id: AccountId, lock: LockState) -> Result<(), StoreError> {
        self.with_account(id, |a| a.record.login = lock)
    }
}
