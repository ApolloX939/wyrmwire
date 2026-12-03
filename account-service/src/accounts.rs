//! Account rules: sign-up, login, recovery, and lockout, on top of an
//! [`AccountStore`].

use thiserror::Error;
use time::{Duration, OffsetDateTime};

use crate::clock::Clock;
use crate::hash::Hasher;
use crate::password::{PasswordError, check_password};
use crate::recovery::{RecoveryCode, generate_codes, normalize_code};
use crate::store::{AccountId, AccountRecord, AccountStore, LockState, NewAccount, StoreError};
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

/// Why recovery failed. Wrong codes and unknown usernames give the same
/// error.
#[derive(Debug, Error)]
pub enum RecoverError {
    #[error(transparent)]
    Password(#[from] PasswordError),
    #[error("wrong username or recovery code")]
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
        let (recovery_codes, recovery_code_hashes) = self.new_codes();
        let account = NewAccount {
            username: username.as_str().to_owned(),
            username_key: username.key().to_owned(),
            password_hash: self.hasher.hash(password),
            recovery_code_hashes,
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
        let Some(record) = self.find(username).await? else {
            self.hasher.verify(password, &self.dummy_hash);
            return Err(LoginError::InvalidCredentials);
        };

        let now = self.clock.now();
        if let Some(until) = active_lock(record.login, now) {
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

    /// Sets a new password using a recovery code, which is then used up.
    /// Also clears any lockouts.
    pub async fn recover(
        &self,
        username: &str,
        code: &str,
        new_password: &str,
    ) -> Result<AccountId, RecoverError> {
        check_password(new_password)?;
        let Some(record) = self.find(username).await? else {
            self.hasher.verify(code, &self.dummy_hash);
            return Err(RecoverError::InvalidCredentials);
        };

        let now = self.clock.now();
        if let Some(until) = active_lock(record.recovery, now) {
            return Err(RecoverError::Locked { until });
        }

        if let Some(code) = normalize_code(code) {
            let codes = self.store.unused_recovery_codes(record.id).await?;
            let matched = codes
                .into_iter()
                .find(|stored| self.hasher.verify(&code, &stored.hash));
            if let Some(stored) = matched {
                let password_hash = self.hasher.hash(new_password);
                // False only if another request used the same code first.
                if self
                    .store
                    .complete_recovery(record.id, stored.id, password_hash)
                    .await?
                {
                    return Ok(record.id);
                }
            }
        }

        let lock = record_failure(record.recovery, now);
        self.store.set_recovery_lock(record.id, lock).await?;
        Err(RecoverError::InvalidCredentials)
    }

    /// Gives the account a new set of recovery codes, cancelling the old
    /// ones.
    pub async fn regenerate_codes(&self, id: AccountId) -> Result<Vec<RecoveryCode>, StoreError> {
        let (codes, hashes) = self.new_codes();
        self.store.replace_recovery_codes(id, hashes).await?;
        Ok(codes)
    }

    /// Looks up an account by username. Invalid usernames find nothing.
    async fn find(&self, username: &str) -> Result<Option<AccountRecord>, StoreError> {
        match Username::parse(username) {
            Ok(name) => self.store.find_by_key(name.key()).await,
            Err(_) => Ok(None),
        }
    }

    /// A new set of recovery codes and their hashes.
    fn new_codes(&self) -> (Vec<RecoveryCode>, Vec<String>) {
        let codes = generate_codes(&mut rand::rng());
        let hashes = codes
            .iter()
            .map(|code| self.hasher.hash(code.as_str()))
            .collect();
        (codes, hashes)
    }
}

/// When the lockout ends, if it hasn't yet.
fn active_lock(lock: LockState, now: OffsetDateTime) -> Option<OffsetDateTime> {
    lock.locked_until.filter(|until| now < *until)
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
    use crate::store::{AccountId, InMemoryStore};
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
        assert_send(accounts.recover("", "", ""));
        assert_send(accounts.regenerate_codes(AccountId(1)));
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

    async fn signed_up(accounts: &Accounts<InMemoryStore, ManualClock>) -> SignUp {
        accounts.sign_up("Apollo", "dragon fire").await.unwrap()
    }

    #[tokio::test]
    async fn a_recovery_code_sets_a_new_password() {
        let accounts = accounts();
        let signed_up = signed_up(&accounts).await;
        let code = signed_up.recovery_codes[0].as_str().to_lowercase();
        let id = accounts
            .recover("apollo", &code, "new dragon fire")
            .await
            .unwrap();
        assert_eq!(id, signed_up.account_id);
        assert!(matches!(
            accounts.log_in("Apollo", "dragon fire").await,
            Err(LoginError::InvalidCredentials)
        ));
        assert!(accounts.log_in("Apollo", "new dragon fire").await.is_ok());
    }

    #[tokio::test]
    async fn each_recovery_code_works_once() {
        let accounts = accounts();
        let signed_up = signed_up(&accounts).await;
        let code = signed_up.recovery_codes[3].as_str();
        accounts
            .recover("Apollo", code, "new secret")
            .await
            .unwrap();
        assert!(matches!(
            accounts.recover("Apollo", code, "newer secret").await,
            Err(RecoverError::InvalidCredentials)
        ));
        let other = signed_up.recovery_codes[4].as_str();
        assert!(
            accounts
                .recover("Apollo", other, "newer secret")
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn recovery_checks_the_new_password_before_using_the_code() {
        let accounts = accounts();
        let signed_up = signed_up(&accounts).await;
        let code = signed_up.recovery_codes[0].as_str();
        assert!(matches!(
            accounts.recover("Apollo", code, "123456").await,
            Err(RecoverError::Password(PasswordError::AllDigits))
        ));
        assert!(accounts.recover("Apollo", code, "new secret").await.is_ok());
    }

    #[tokio::test]
    async fn bad_codes_and_unknown_users_look_the_same() {
        let accounts = accounts();
        signed_up(&accounts).await;
        for (user, code) in [
            ("Apollo", "BEAR-WAVE-DUNE"),
            ("Apollo", "not a code"),
            ("Nobody", "BEAR-WAVE-DUNE"),
            ("not/valid", "BEAR-WAVE-DUNE"),
        ] {
            assert!(
                matches!(
                    accounts.recover(user, code, "new secret").await,
                    Err(RecoverError::InvalidCredentials)
                ),
                "{user} {code}"
            );
        }
    }

    #[tokio::test]
    async fn recovery_clears_a_login_lockout() {
        let accounts = accounts();
        let signed_up = signed_up(&accounts).await;
        for _ in 0..5 {
            let _ = accounts.log_in("Apollo", "wrong secret").await;
        }
        let code = signed_up.recovery_codes[0].as_str();
        accounts
            .recover("Apollo", code, "new secret")
            .await
            .unwrap();
        assert!(accounts.log_in("Apollo", "new secret").await.is_ok());
    }

    #[tokio::test]
    async fn five_bad_codes_lock_recovery_but_not_login() {
        let accounts = accounts();
        let signed_up = signed_up(&accounts).await;
        for _ in 0..5 {
            let _ = accounts
                .recover("Apollo", "BEAR-WAVE-DUNE", "new secret")
                .await;
        }
        let code = signed_up.recovery_codes[0].as_str();
        assert!(matches!(
            accounts.recover("Apollo", code, "new secret").await,
            Err(RecoverError::Locked { until: u }) if u == datetime!(2026-12-03 12:15 UTC)
        ));
        assert!(accounts.log_in("Apollo", "dragon fire").await.is_ok());

        accounts.clock().advance(time::Duration::minutes(15));
        assert!(accounts.recover("Apollo", code, "new secret").await.is_ok());
    }

    #[tokio::test]
    async fn login_failures_do_not_lock_recovery() {
        let accounts = accounts();
        let signed_up = signed_up(&accounts).await;
        for _ in 0..5 {
            let _ = accounts.log_in("Apollo", "wrong secret").await;
        }
        for _ in 0..4 {
            let _ = accounts
                .recover("Apollo", "BEAR-WAVE-DUNE", "new secret")
                .await;
        }
        let code = signed_up.recovery_codes[0].as_str();
        assert!(accounts.recover("Apollo", code, "new secret").await.is_ok());
    }

    #[tokio::test]
    async fn regenerating_codes_cancels_the_old_ones() {
        let accounts = accounts();
        let signed_up = signed_up(&accounts).await;
        let new_codes = accounts
            .regenerate_codes(signed_up.account_id)
            .await
            .unwrap();
        assert_eq!(new_codes.len(), 10);
        let old = signed_up.recovery_codes[0].as_str();
        assert!(matches!(
            accounts.recover("Apollo", old, "new secret").await,
            Err(RecoverError::InvalidCredentials)
        ));
        let new = new_codes[0].as_str();
        assert!(accounts.recover("Apollo", new, "new secret").await.is_ok());
    }
}
