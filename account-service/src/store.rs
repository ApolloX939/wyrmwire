//! Account storage: [`PgStore`] for real use, [`InMemoryStore`] for unit
//! tests.

mod postgres;

pub use postgres::PgStore;

use std::future::Future;
use std::sync::Mutex;

use thiserror::Error;
use time::OffsetDateTime;

/// An account's database ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccountId(pub i64);

/// An account's Noise public key.
pub type AccountKey = [u8; 32];

/// A recovery code's database ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RecoveryCodeId(pub i64);

/// A recovery code that hasn't been used.
#[derive(Debug, Clone)]
pub struct StoredCode {
    pub id: RecoveryCodeId,
    pub hash: String,
}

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
    pub public_key: AccountKey,
}

/// Failed attempts in a row, and when a lockout ends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LockState {
    pub failures: u32,
    pub locked_until: Option<OffsetDateTime>,
}

/// A stored account, as login and recovery need it.
#[derive(Debug, Clone)]
pub struct AccountRecord {
    pub id: AccountId,
    pub username: String,
    pub password_hash: String,
    pub login: LockState,
    pub recovery: LockState,
    /// None only for accounts made before keys were registered.
    pub public_key: Option<AccountKey>,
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

    /// Saves the recovery failure count and lockout.
    fn set_recovery_lock(
        &self,
        id: AccountId,
        lock: LockState,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Replaces the account's Noise public key.
    fn set_public_key(
        &self,
        id: AccountId,
        key: AccountKey,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The account's recovery codes that haven't been used.
    fn unused_recovery_codes(
        &self,
        id: AccountId,
    ) -> impl Future<Output = Result<Vec<StoredCode>, StoreError>> + Send;

    /// In one step: marks the code used, sets the new password hash and
    /// public key, and clears both lockouts. Returns `false` and changes
    /// nothing if the code was already used.
    fn complete_recovery(
        &self,
        id: AccountId,
        code: RecoveryCodeId,
        password_hash: String,
        public_key: AccountKey,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Replaces all of the account's recovery codes, used or not.
    fn replace_recovery_codes(
        &self,
        id: AccountId,
        code_hashes: Vec<String>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

#[derive(Debug)]
struct StoredAccount {
    record: AccountRecord,
    username_key: String,
    codes: Vec<MemoryCode>,
}

#[derive(Debug)]
struct MemoryCode {
    id: RecoveryCodeId,
    hash: String,
    used: bool,
}

/// Keeps accounts in memory. For tests.
#[derive(Debug, Default)]
pub struct InMemoryStore {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    accounts: Vec<StoredAccount>,
    next_code_id: i64,
}

impl Inner {
    fn new_codes(&mut self, hashes: Vec<String>) -> Vec<MemoryCode> {
        hashes
            .into_iter()
            .map(|hash| {
                self.next_code_id += 1;
                MemoryCode {
                    id: RecoveryCodeId(self.next_code_id),
                    hash,
                    used: false,
                }
            })
            .collect()
    }
}

impl InMemoryStore {
    fn with_account<T>(
        &self,
        id: AccountId,
        f: impl FnOnce(&mut StoredAccount) -> T,
    ) -> Result<T, StoreError> {
        let mut inner = self.inner.lock().expect("store lock");
        inner
            .accounts
            .iter_mut()
            .find(|a| a.record.id == id)
            .map(f)
            .ok_or_else(|| no_account(id))
    }
}

fn no_account(id: AccountId) -> StoreError {
    StoreError::Backend(format!("no account {}", id.0).into())
}

impl AccountStore for InMemoryStore {
    async fn create_account(&self, account: NewAccount) -> Result<AccountId, StoreError> {
        let mut inner = self.inner.lock().expect("store lock");
        if inner
            .accounts
            .iter()
            .any(|a| a.username_key == account.username_key)
        {
            return Err(StoreError::UsernameTaken);
        }
        let id = AccountId(inner.accounts.len() as i64 + 1);
        let codes = inner.new_codes(account.recovery_code_hashes);
        inner.accounts.push(StoredAccount {
            record: AccountRecord {
                id,
                username: account.username,
                password_hash: account.password_hash,
                login: LockState::default(),
                recovery: LockState::default(),
                public_key: Some(account.public_key),
            },
            username_key: account.username_key,
            codes,
        });
        Ok(id)
    }

    async fn find_by_key(&self, username_key: &str) -> Result<Option<AccountRecord>, StoreError> {
        let inner = self.inner.lock().expect("store lock");
        Ok(inner
            .accounts
            .iter()
            .find(|a| a.username_key == username_key)
            .map(|a| a.record.clone()))
    }

    async fn set_login_lock(&self, id: AccountId, lock: LockState) -> Result<(), StoreError> {
        self.with_account(id, |a| a.record.login = lock)
    }

    async fn set_recovery_lock(&self, id: AccountId, lock: LockState) -> Result<(), StoreError> {
        self.with_account(id, |a| a.record.recovery = lock)
    }

    async fn set_public_key(&self, id: AccountId, key: AccountKey) -> Result<(), StoreError> {
        self.with_account(id, |a| a.record.public_key = Some(key))
    }

    async fn unused_recovery_codes(&self, id: AccountId) -> Result<Vec<StoredCode>, StoreError> {
        self.with_account(id, |a| {
            a.codes
                .iter()
                .filter(|c| !c.used)
                .map(|c| StoredCode {
                    id: c.id,
                    hash: c.hash.clone(),
                })
                .collect()
        })
    }

    async fn complete_recovery(
        &self,
        id: AccountId,
        code: RecoveryCodeId,
        password_hash: String,
        public_key: AccountKey,
    ) -> Result<bool, StoreError> {
        self.with_account(id, |a| {
            let Some(stored) = a.codes.iter_mut().find(|c| c.id == code && !c.used) else {
                return false;
            };
            stored.used = true;
            a.record.password_hash = password_hash;
            a.record.public_key = Some(public_key);
            a.record.login = LockState::default();
            a.record.recovery = LockState::default();
            true
        })
    }

    async fn replace_recovery_codes(
        &self,
        id: AccountId,
        code_hashes: Vec<String>,
    ) -> Result<(), StoreError> {
        let mut inner = self.inner.lock().expect("store lock");
        let codes = inner.new_codes(code_hashes);
        let account = inner
            .accounts
            .iter_mut()
            .find(|a| a.record.id == id)
            .ok_or_else(|| no_account(id))?;
        account.codes = codes;
        Ok(())
    }
}
