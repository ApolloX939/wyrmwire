//! Account rules: sign-up, login, and lockout, on top of an [`AccountStore`].

use thiserror::Error;
use time::{Duration, OffsetDateTime};

use crate::clock::Clock;
use crate::hash::Hasher;
use crate::password::{PasswordError, check_password};
use crate::recovery::{RecoveryCode, generate_codes};
use crate::store::{AccountId, AccountStore, LockState, NewAccount, StoreError};
use crate::username::{Username, UsernameError};

/// Failed attempts in a row that lock an account.
pub const MAX_FAILURES: u32 = 5;
/// How long a lockout lasts.
pub const LOCK_DURATION: Duration = Duration::minutes(15);

/// A new account and its recovery codes. The codes are shown to the player
/// once and only their hashes are kept.
#[derive(Debug)]
pub struct SignUp {
    pub account_id: AccountId,
    pub recovery_codes: Vec<RecoveryCode>,
}

/// Why sign-up failed.
#[derive(Debug, Error)]
pub enum SignUpError {
    #[error(transparent)]
    Username(#[from] UsernameError),
    #[error(transparent)]
    Password(#[from] PasswordError),
    #[error("that username is taken")]
    UsernameTaken,
    #[error(transparent)]
    Store(StoreError),
}

impl From<StoreError> for SignUpError {
    fn from(err: StoreError) -> Self {
        match err {
            StoreError::UsernameTaken => Self::UsernameTaken,
            other => Self::Store(other),
        }
    }
}

/// Why login failed. Wrong passwords and unknown usernames give the same
/// error.
#[derive(Debug, Error)]
pub enum LoginError {
    #[error("wrong username or password")]
    InvalidCredentials,
    #[error("too many failed attempts; try again after {until}")]
    Locked { until: OffsetDateTime },
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// The account rules.
pub struct Accounts<S, C> {
    store: S,
    clock: C,
    hasher: Hasher,
    /// Checked against when the username is unknown, so the response takes
    /// as long as a real check.
    dummy_hash: String,
}

impl<S: AccountStore, C: Clock> Accounts<S, C> {
    pub fn new(store: S, clock: C, hasher: Hasher) -> Self {
        let dummy_hash = hasher.hash("not a real password");
        Self {
            store,
            clock,
            hasher,
            dummy_hash,
        }
    }

    pub fn clock(&self) -> &C {
        &self.clock
    }

    /// Creates an account and returns its new recovery codes.
    pub async fn sign_up(&self, username: &str, password: &str) -> Result<SignUp, SignUpError> {
        let username = Username::parse(username)?;
        check_password(password)?;
        let recovery_codes = generate_codes(&mut rand::rng());
        let account = NewAccount {
            username: username.as_str().to_owned(),
            username_key: username.key().to_owned(),
            password_hash: self.hasher.hash(password),
            recovery_code_hashes: recovery_codes
                .iter()
                .map(|code| self.hasher.hash(code.as_str()))
                .collect(),
            created_at: self.clock.now(),
        };
        let account_id = self.store.create_account(account).await?;
        Ok(SignUp {
            account_id,
            recovery_codes,
        })
    }

    /// Checks a username and password.
    pub async fn log_in(&self, username: &str, password: &str) -> Result<AccountId, LoginError> {
        let record = match Username::parse(username) {
            Ok(name) => self.store.find_by_key(name.key()).await?,
            Err(_) => None,
        };
        let Some(record) = record else {
            self.hasher.verify(password, &self.dummy_hash);
            return Err(LoginError::InvalidCredentials);
        };

        let now = self.clock.now();
        if let Some(until) = record.login.locked_until.filter(|until| now < *until) {
            return Err(LoginError::Locked { until });
        }

        if self.hasher.verify(password, &record.password_hash) {
            if record.login != LockState::default() {
                self.store
                    .set_login_lock(record.id, LockState::default())
                    .await?;
            }
            return Ok(record.id);
        }

        let lock = record_failure(record.login, now);
        self.store.set_login_lock(record.id, lock).await?;
        Err(LoginError::InvalidCredentials)
    }
}

/// Counts one more failure, locking the account when it reaches the limit.
fn record_failure(lock: LockState, now: OffsetDateTime) -> LockState {
    let failures = lock.failures + 1;
    if failures >= MAX_FAILURES {
        LockState {
            failures: 0,
            locked_until: Some(now + LOCK_DURATION),
        }
    } else {
        LockState {
            failures,
            locked_until: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use crate::hash::Hasher;
    use crate::password::PasswordError;
    use crate::store::InMemoryStore;
    use crate::username::UsernameError;
    use time::macros::datetime;

    fn accounts() -> Accounts<InMemoryStore, ManualClock> {
        Accounts::new(
            InMemoryStore::default(),
            ManualClock::new(datetime!(2026-12-03 12:00 UTC)),
            Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1),
        )
    }

    // The network layer runs these on Tokio tasks, so they must be `Send`.
    #[allow(dead_code)]
    fn futures_are_send(accounts: &Accounts<InMemoryStore, ManualClock>) {
        fn assert_send<T: Send>(_: T) {}
        assert_send(accounts.sign_up("", ""));
        assert_send(accounts.log_in("", ""));
    }

    #[tokio::test]
    async fn sign_up_then_log_in() {
        let accounts = accounts();
        let signed_up = accounts.sign_up("Apollo", "dragon fire").await.unwrap();
        assert_eq!(signed_up.recovery_codes.len(), 10);
        let logged_in = accounts.log_in("Apollo", "dragon fire").await.unwrap();
        assert_eq!(logged_in, signed_up.account_id);
    }

    #[tokio::test]
    async fn login_ignores_username_case() {
        let accounts = accounts();
        let signed_up = accounts.sign_up("Apollo", "dragon fire").await.unwrap();
        let logged_in = accounts.log_in("aPOLLO", "dragon fire").await.unwrap();
        assert_eq!(logged_in, signed_up.account_id);
    }

    #[tokio::test]
    async fn sign_up_checks_the_rules() {
        let accounts = accounts();
        assert!(matches!(
            accounts.sign_up("ab", "dragon fire").await,
            Err(SignUpError::Username(UsernameError::TooShort))
        ));
        assert!(matches!(
            accounts.sign_up("Apollo", "123456").await,
            Err(SignUpError::Password(PasswordError::AllDigits))
        ));
    }

    #[tokio::test]
    async fn usernames_are_unique_ignoring_case() {
        let accounts = accounts();
        accounts.sign_up("Apollo", "dragon fire").await.unwrap();
        assert!(matches!(
            accounts.sign_up("APOLLO", "other secret").await,
            Err(SignUpError::UsernameTaken)
        ));
    }

    #[tokio::test]
    async fn wrong_password_and_unknown_user_look_the_same() {
        let accounts = accounts();
        accounts.sign_up("Apollo", "dragon fire").await.unwrap();
        assert!(matches!(
            accounts.log_in("Apollo", "wrong secret").await,
            Err(LoginError::InvalidCredentials)
        ));
        assert!(matches!(
            accounts.log_in("Nobody", "dragon fire").await,
            Err(LoginError::InvalidCredentials)
        ));
        assert!(matches!(
            accounts.log_in("not/valid", "dragon fire").await,
            Err(LoginError::InvalidCredentials)
        ));
    }

    #[tokio::test]
    async fn five_failures_lock_the_account_for_fifteen_minutes() {
        let accounts = accounts();
        accounts.sign_up("Apollo", "dragon fire").await.unwrap();
        for _ in 0..5 {
            let _ = accounts.log_in("Apollo", "wrong secret").await;
        }
        let until = datetime!(2026-12-03 12:15 UTC);
        assert!(matches!(
            accounts.log_in("Apollo", "dragon fire").await,
            Err(LoginError::Locked { until: u }) if u == until
        ));

        accounts.clock().advance(time::Duration::minutes(14));
        assert!(matches!(
            accounts.log_in("Apollo", "dragon fire").await,
            Err(LoginError::Locked { .. })
        ));

        accounts.clock().advance(time::Duration::minutes(1));
        assert!(accounts.log_in("Apollo", "dragon fire").await.is_ok());
    }

    #[tokio::test]
    async fn a_successful_login_resets_the_failure_count() {
        let accounts = accounts();
        accounts.sign_up("Apollo", "dragon fire").await.unwrap();
        for _ in 0..4 {
            let _ = accounts.log_in("Apollo", "wrong secret").await;
        }
        accounts.log_in("Apollo", "dragon fire").await.unwrap();
        for _ in 0..4 {
            let _ = accounts.log_in("Apollo", "wrong secret").await;
        }
        assert!(accounts.log_in("Apollo", "dragon fire").await.is_ok());
    }

    #[tokio::test]
    async fn attempts_while_locked_do_not_extend_the_lock() {
        let accounts = accounts();
        accounts.sign_up("Apollo", "dragon fire").await.unwrap();
        for _ in 0..5 {
            let _ = accounts.log_in("Apollo", "wrong secret").await;
        }
        accounts.clock().advance(time::Duration::minutes(10));
        let _ = accounts.log_in("Apollo", "wrong secret").await;
        accounts.clock().advance(time::Duration::minutes(5));
        assert!(accounts.log_in("Apollo", "dragon fire").await.is_ok());
    }
}
