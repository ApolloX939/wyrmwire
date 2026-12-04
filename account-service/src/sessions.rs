//! The account service's connections: who is logged in, and what each
//! request does. No I/O: the network loop runs the slow account [`Job`]s
//! (Argon2 and the database) and hands back their [`Outcome`]s.
//!
//! Each request gets exactly one reply, in order: while a connection's job
//! runs, its later requests wait.

use std::collections::{HashMap, VecDeque};

use time::OffsetDateTime;
use wyrmwire_protocol::{
    AccountRefusal, AccountReply, AccountRequest, PROTOCOL_VERSION, PasswordProblem,
    UsernameProblem, check_version,
};
pub use wyrmwire_transport::ClientId;

use crate::accounts::{LoggedIn, LoginError, RecoverError, SignUp, SignUpError};
use crate::password::PasswordError;
use crate::recovery::RecoveryCode;
use crate::store::{AccountId, AccountKey, StoreError};
use crate::tickets::TicketIssuer;
use crate::username::UsernameError;

/// Slow account work for the network loop to run off the loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    SignUp {
        username: String,
        password: String,
        key: AccountKey,
    },
    LogIn {
        username: String,
        password: String,
        key: AccountKey,
    },
    Recover {
        username: String,
        code: String,
        new_password: String,
        key: AccountKey,
    },
    NewCodes(AccountId),
}

/// How a [`Job`] went.
#[derive(Debug)]
pub enum Outcome {
    SignedUp(Result<SignUp, SignUpError>),
    LoggedIn(Result<LoggedIn, LoginError>),
    Recovered(Result<LoggedIn, RecoverError>),
    NewCodes(Result<Vec<RecoveryCode>, StoreError>),
}

/// What the network loop should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Send(ClientId, AccountReply),
    /// Run the job, then pass its outcome to [`Sessions::finished`].
    Run(ClientId, Job),
    /// Close the connection once the last message has had time to arrive.
    Close(ClientId),
}

/// The open connections.
pub struct Sessions {
    issuer: TicketIssuer,
    sessions: HashMap<ClientId, Session>,
    /// Which connection each logged-in account is on.
    logged_in: HashMap<AccountId, ClientId>,
}

struct Session {
    /// The key the connection proved in its handshake.
    key: AccountKey,
    account: Option<LoggedIn>,
    /// A job is running for this connection.
    busy: bool,
    waiting: VecDeque<AccountRequest>,
    /// Logged in elsewhere; ignored until it closes.
    closing: bool,
}

impl Sessions {
    pub fn new(issuer: TicketIssuer) -> Self {
        Self {
            issuer,
            sessions: HashMap::new(),
            logged_in: HashMap::new(),
        }
    }

    /// A client finished its handshake, proving `key`.
    pub fn connected(&mut self, client: ClientId, key: AccountKey) {
        self.sessions.insert(
            client,
            Session {
                key,
                account: None,
                busy: false,
                waiting: VecDeque::new(),
                closing: false,
            },
        );
    }

    /// A connection closed. A job still running for it finishes, but its
    /// reply goes nowhere.
    pub fn disconnected(&mut self, client: ClientId) {
        if let Some(account) = self.sessions.remove(&client).and_then(|s| s.account) {
            self.logged_in.remove(&account.id);
        }
    }

    /// The account a connection is logged in to.
    pub fn account(&self, client: ClientId) -> Option<&LoggedIn> {
        self.sessions.get(&client)?.account.as_ref()
    }

    /// Handles a request, or queues it behind a running job.
    pub fn request(
        &mut self,
        client: ClientId,
        request: AccountRequest,
        now: OffsetDateTime,
    ) -> Vec<Effect> {
        let Some(session) = self.sessions.get_mut(&client) else {
            return Vec::new();
        };
        if session.closing {
            return Vec::new();
        }
        session.waiting.push_back(request);
        let mut effects = Vec::new();
        self.pump(client, now, &mut effects);
        effects
    }

    /// Handles a finished job, then any requests that waited for it.
    pub fn finished(
        &mut self,
        client: ClientId,
        outcome: Outcome,
        now: OffsetDateTime,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(session) = self.sessions.get_mut(&client) {
            session.busy = false;
        }
        let reply = match outcome {
            Outcome::SignedUp(Ok(signed_up)) => {
                let account = LoggedIn {
                    id: signed_up.account_id,
                    username: signed_up.username.clone(),
                };
                self.log_in(client, account, &mut effects);
                AccountReply::SignedUp {
                    account_id: signed_up.account_id.0,
                    username: signed_up.username,
                    recovery_codes: shown(signed_up.recovery_codes),
                }
            }
            Outcome::LoggedIn(Ok(account)) | Outcome::Recovered(Ok(account)) => {
                let reply = AccountReply::LoggedIn {
                    account_id: account.id.0,
                    username: account.username.clone(),
                };
                self.log_in(client, account, &mut effects);
                reply
            }
            Outcome::NewCodes(Ok(codes)) => AccountReply::RecoveryCodes(shown(codes)),
            Outcome::SignedUp(Err(err)) => AccountReply::Refused(sign_up_refusal(err)),
            Outcome::LoggedIn(Err(err)) => AccountReply::Refused(login_refusal(err)),
            Outcome::Recovered(Err(err)) => AccountReply::Refused(recover_refusal(err)),
            Outcome::NewCodes(Err(_)) => AccountReply::Refused(AccountRefusal::ServiceError),
        };
        if self.sessions.contains_key(&client) {
            effects.push(Effect::Send(client, reply));
            self.pump(client, now, &mut effects);
        }
        effects
    }

    /// Records a login, closing any other connection on the account. The
    /// connection may have closed already: the login still happened.
    fn log_in(&mut self, client: ClientId, account: LoggedIn, effects: &mut Vec<Effect>) {
        let id = account.id;
        if let Some(session) = self.sessions.get_mut(&client) {
            session.account = Some(account);
        }
        let older = if self.sessions.contains_key(&client) {
            self.logged_in.insert(id, client)
        } else {
            self.logged_in.remove(&id)
        };
        if let Some(older) = older.filter(|&older| older != client)
            && let Some(session) = self.sessions.get_mut(&older)
        {
            session.account = None;
            session.closing = true;
            session.waiting.clear();
            effects.push(Effect::Send(older, AccountReply::LoggedInElsewhere));
            effects.push(Effect::Close(older));
        }
    }

    /// Handles waiting requests until one needs a job.
    fn pump(&mut self, client: ClientId, now: OffsetDateTime, effects: &mut Vec<Effect>) {
        while let Some(session) = self.sessions.get_mut(&client) {
            if session.busy || session.closing {
                return;
            }
            let Some(request) = session.waiting.pop_front() else {
                return;
            };
            match self.handle(client, request, now) {
                Handled::Run(job) => {
                    if let Some(session) = self.sessions.get_mut(&client) {
                        session.busy = true;
                    }
                    effects.push(Effect::Run(client, job));
                }
                Handled::Reply(reply) => effects.push(Effect::Send(client, reply)),
            }
        }
    }

    /// What a request needs: a job, or just a reply.
    fn handle(&self, client: ClientId, request: AccountRequest, now: OffsetDateTime) -> Handled {
        let session = &self.sessions[&client];
        let key = session.key;
        let handled = match request {
            AccountRequest::SignUp {
                protocol_version,
                username,
                password,
            } => may_start(session, protocol_version).map(|()| Job::SignUp {
                username,
                password,
                key,
            }),
            AccountRequest::LogIn {
                protocol_version,
                username,
                password,
            } => may_start(session, protocol_version).map(|()| Job::LogIn {
                username,
                password,
                key,
            }),
            AccountRequest::Recover {
                protocol_version,
                username,
                code,
                new_password,
            } => may_start(session, protocol_version).map(|()| Job::Recover {
                username,
                code,
                new_password,
                key,
            }),
            AccountRequest::NewRecoveryCodes => {
                logged_in(session).map(|account| Job::NewCodes(account.id))
            }
            AccountRequest::Ticket { world_key } => {
                return match logged_in(session) {
                    Ok(account) => Handled::Reply(AccountReply::Ticket(
                        self.issuer.issue(account, key, world_key, now),
                    )),
                    Err(why) => Handled::Reply(AccountReply::Refused(why)),
                };
            }
        };
        match handled {
            Ok(job) => Handled::Run(job),
            Err(why) => Handled::Reply(AccountReply::Refused(why)),
        }
    }
}

/// What a request needs.
enum Handled {
    Run(Job),
    Reply(AccountReply),
}

/// Whether sign-up, login or recovery may run: the protocol versions
/// match, and the connection hasn't logged in.
fn may_start(session: &Session, protocol_version: u32) -> Result<(), AccountRefusal> {
    if check_version(protocol_version).is_err() {
        return Err(AccountRefusal::VersionMismatch {
            server: PROTOCOL_VERSION,
        });
    }
    match session.account {
        Some(_) => Err(AccountRefusal::AlreadyLoggedIn),
        None => Ok(()),
    }
}

/// The connection's account, for requests that need a login.
fn logged_in(session: &Session) -> Result<&LoggedIn, AccountRefusal> {
    session.account.as_ref().ok_or(AccountRefusal::NotLoggedIn)
}

/// Recovery codes as the player sees them.
fn shown(codes: Vec<RecoveryCode>) -> Vec<String> {
    codes.iter().map(|code| code.as_str().to_owned()).collect()
}

fn username_problem(err: UsernameError) -> UsernameProblem {
    match err {
        UsernameError::TooShort => UsernameProblem::TooShort,
        UsernameError::TooLong => UsernameProblem::TooLong,
        UsernameError::InvalidCharacter(c) => UsernameProblem::InvalidCharacter(c),
    }
}

fn password_problem(err: PasswordError) -> PasswordProblem {
    match err {
        PasswordError::TooShort => PasswordProblem::TooShort,
        PasswordError::TooLong => PasswordProblem::TooLong,
        PasswordError::AllDigits => PasswordProblem::AllDigits,
    }
}

fn locked(until: OffsetDateTime) -> AccountRefusal {
    AccountRefusal::Locked {
        until: until.unix_timestamp(),
    }
}

fn sign_up_refusal(err: SignUpError) -> AccountRefusal {
    match err {
        SignUpError::Username(err) => AccountRefusal::BadUsername(username_problem(err)),
        SignUpError::Password(err) => AccountRefusal::BadPassword(password_problem(err)),
        SignUpError::UsernameTaken => AccountRefusal::UsernameTaken,
        SignUpError::Store(_) => AccountRefusal::ServiceError,
    }
}

fn login_refusal(err: LoginError) -> AccountRefusal {
    match err {
        LoginError::InvalidCredentials => AccountRefusal::WrongCredentials,
        LoginError::Locked { until } => locked(until),
        LoginError::Store(_) => AccountRefusal::ServiceError,
    }
}

fn recover_refusal(err: RecoverError) -> AccountRefusal {
    match err {
        RecoverError::Password(err) => AccountRefusal::BadPassword(password_problem(err)),
        RecoverError::InvalidCredentials => AccountRefusal::WrongCredentials,
        RecoverError::Locked { until } => locked(until),
        RecoverError::Store(_) => AccountRefusal::ServiceError,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::generate_codes;
    use time::macros::datetime;
    use wyrmwire_protocol::check_ticket;

    const NOW: OffsetDateTime = datetime!(2026-12-03 12:00 UTC);
    const A: ClientId = ClientId(1);
    const B: ClientId = ClientId(2);
    const KEY_A: AccountKey = [1; 32];
    const KEY_B: AccountKey = [2; 32];
    const WORLD: [u8; 32] = [7; 32];
    const SIGNING_SECRET: [u8; 32] = [9; 32];

    fn sessions() -> Sessions {
        let mut sessions = Sessions::new(TicketIssuer::new(SIGNING_SECRET));
        sessions.connected(A, KEY_A);
        sessions.connected(B, KEY_B);
        sessions
    }

    fn log_in_request() -> AccountRequest {
        AccountRequest::LogIn {
            protocol_version: PROTOCOL_VERSION,
            username: "apollo".to_owned(),
            password: "dragon fire".to_owned(),
        }
    }

    fn apollo() -> LoggedIn {
        LoggedIn {
            id: AccountId(5),
            username: "Apollo".to_owned(),
        }
    }

    fn logged_in_reply() -> AccountReply {
        AccountReply::LoggedIn {
            account_id: 5,
            username: "Apollo".to_owned(),
        }
    }

    /// Logs `client` in to Apollo's account.
    fn log_in(sessions: &mut Sessions, client: ClientId) -> Vec<Effect> {
        sessions.request(client, log_in_request(), NOW);
        sessions.finished(client, Outcome::LoggedIn(Ok(apollo())), NOW)
    }

    fn refused(client: ClientId, why: AccountRefusal) -> Vec<Effect> {
        vec![Effect::Send(client, AccountReply::Refused(why))]
    }

    #[test]
    fn login_runs_a_job_with_the_connections_key() {
        let mut sessions = sessions();
        assert_eq!(
            sessions.request(A, log_in_request(), NOW),
            [Effect::Run(
                A,
                Job::LogIn {
                    username: "apollo".to_owned(),
                    password: "dragon fire".to_owned(),
                    key: KEY_A,
                }
            )]
        );
        assert_eq!(sessions.account(A), None);
        assert_eq!(
            sessions.finished(A, Outcome::LoggedIn(Ok(apollo())), NOW),
            [Effect::Send(A, logged_in_reply())]
        );
        assert_eq!(sessions.account(A), Some(&apollo()));
    }

    #[test]
    fn sign_up_logs_in_and_sends_the_codes() {
        let mut sessions = sessions();
        let request = AccountRequest::SignUp {
            protocol_version: PROTOCOL_VERSION,
            username: "Apollo".to_owned(),
            password: "dragon fire".to_owned(),
        };
        assert_eq!(
            sessions.request(A, request, NOW),
            [Effect::Run(
                A,
                Job::SignUp {
                    username: "Apollo".to_owned(),
                    password: "dragon fire".to_owned(),
                    key: KEY_A,
                }
            )]
        );
        let codes = generate_codes(&mut rand::rng());
        let shown: Vec<String> = codes.iter().map(|c| c.as_str().to_owned()).collect();
        let outcome = Outcome::SignedUp(Ok(SignUp {
            account_id: AccountId(5),
            username: "Apollo".to_owned(),
            recovery_codes: codes,
        }));
        assert_eq!(
            sessions.finished(A, outcome, NOW),
            [Effect::Send(
                A,
                AccountReply::SignedUp {
                    account_id: 5,
                    username: "Apollo".to_owned(),
                    recovery_codes: shown,
                }
            )]
        );
        assert_eq!(sessions.account(A), Some(&apollo()));
    }

    #[test]
    fn recovery_runs_a_job_and_logs_in() {
        let mut sessions = sessions();
        let request = AccountRequest::Recover {
            protocol_version: PROTOCOL_VERSION,
            username: "apollo".to_owned(),
            code: "BEAR-WAVE-DUNE".to_owned(),
            new_password: "new secret".to_owned(),
        };
        assert_eq!(
            sessions.request(A, request, NOW),
            [Effect::Run(
                A,
                Job::Recover {
                    username: "apollo".to_owned(),
                    code: "BEAR-WAVE-DUNE".to_owned(),
                    new_password: "new secret".to_owned(),
                    key: KEY_A,
                }
            )]
        );
        assert_eq!(
            sessions.finished(A, Outcome::Recovered(Ok(apollo())), NOW),
            [Effect::Send(A, logged_in_reply())]
        );
        assert_eq!(sessions.account(A), Some(&apollo()));
    }

    #[test]
    fn another_protocol_version_is_refused_without_a_job() {
        let mut sessions = sessions();
        let old = AccountRequest::LogIn {
            protocol_version: PROTOCOL_VERSION + 1,
            username: "apollo".to_owned(),
            password: "dragon fire".to_owned(),
        };
        assert_eq!(
            sessions.request(A, old, NOW),
            refused(
                A,
                AccountRefusal::VersionMismatch {
                    server: PROTOCOL_VERSION
                }
            )
        );
    }

    #[test]
    fn codes_and_tickets_need_a_login() {
        let mut sessions = sessions();
        for request in [
            AccountRequest::NewRecoveryCodes,
            AccountRequest::Ticket { world_key: WORLD },
        ] {
            assert_eq!(
                sessions.request(A, request, NOW),
                refused(A, AccountRefusal::NotLoggedIn)
            );
        }
    }

    #[test]
    fn logging_in_twice_on_one_connection_is_refused() {
        let mut sessions = sessions();
        log_in(&mut sessions, A);
        assert_eq!(
            sessions.request(A, log_in_request(), NOW),
            refused(A, AccountRefusal::AlreadyLoggedIn)
        );
    }

    #[test]
    fn a_ticket_names_the_account_its_key_and_the_world() {
        let mut sessions = sessions();
        log_in(&mut sessions, A);
        let effects = sessions.request(A, AccountRequest::Ticket { world_key: WORLD }, NOW);
        let [Effect::Send(A, AccountReply::Ticket(ticket))] = &effects[..] else {
            panic!("expected a ticket, got {effects:?}");
        };
        let service_key = TicketIssuer::new(SIGNING_SECRET).public_key();
        let now = NOW.unix_timestamp() as u64;
        let body = check_ticket(ticket, &service_key, &WORLD, &KEY_A, now).unwrap();
        assert_eq!((body.account_id, body.username.as_str()), (5, "Apollo"));
    }

    #[test]
    fn requests_wait_for_the_running_job_so_replies_stay_in_order() {
        let mut sessions = sessions();
        assert!(matches!(
            &sessions.request(A, log_in_request(), NOW)[..],
            [Effect::Run(A, Job::LogIn { .. })]
        ));
        let ticket = AccountRequest::Ticket { world_key: WORLD };
        assert_eq!(sessions.request(A, ticket, NOW), []);
        assert_eq!(
            sessions.request(A, AccountRequest::NewRecoveryCodes, NOW),
            []
        );
        let effects = sessions.finished(A, Outcome::LoggedIn(Ok(apollo())), NOW);
        assert!(
            matches!(
                &effects[..],
                [
                    Effect::Send(A, AccountReply::LoggedIn { .. }),
                    Effect::Send(A, AccountReply::Ticket(_)),
                    Effect::Run(A, Job::NewCodes(AccountId(5))),
                ]
            ),
            "{effects:?}"
        );
        let codes = generate_codes(&mut rand::rng());
        let effects = sessions.finished(A, Outcome::NewCodes(Ok(codes)), NOW);
        assert!(
            matches!(&effects[..], [Effect::Send(A, AccountReply::RecoveryCodes(c))] if c.len() == 10),
            "{effects:?}"
        );
    }

    #[test]
    fn failures_say_why_and_leave_the_connection_logged_out() {
        let mut sessions = sessions();
        let until = datetime!(2026-12-03 12:15 UTC);
        let cases = [
            (
                Outcome::LoggedIn(Err(LoginError::InvalidCredentials)),
                AccountRefusal::WrongCredentials,
            ),
            (
                Outcome::LoggedIn(Err(LoginError::Locked { until })),
                AccountRefusal::Locked {
                    until: until.unix_timestamp(),
                },
            ),
            (
                Outcome::LoggedIn(Err(LoginError::Store(StoreError::UsernameTaken))),
                AccountRefusal::ServiceError,
            ),
            (
                Outcome::Recovered(Err(RecoverError::InvalidCredentials)),
                AccountRefusal::WrongCredentials,
            ),
            (
                Outcome::Recovered(Err(RecoverError::Password(PasswordError::AllDigits))),
                AccountRefusal::BadPassword(PasswordProblem::AllDigits),
            ),
            (
                Outcome::SignedUp(Err(SignUpError::UsernameTaken)),
                AccountRefusal::UsernameTaken,
            ),
            (
                Outcome::SignedUp(Err(SignUpError::Username(UsernameError::InvalidCharacter(
                    '/',
                )))),
                AccountRefusal::BadUsername(UsernameProblem::InvalidCharacter('/')),
            ),
            (
                Outcome::SignedUp(Err(SignUpError::Password(PasswordError::TooShort))),
                AccountRefusal::BadPassword(PasswordProblem::TooShort),
            ),
        ];
        for (outcome, why) in cases {
            sessions.request(A, log_in_request(), NOW);
            assert_eq!(sessions.finished(A, outcome, NOW), refused(A, why));
            assert_eq!(sessions.account(A), None);
        }
    }

    #[test]
    fn logging_in_elsewhere_closes_the_older_connection() {
        let mut sessions = sessions();
        log_in(&mut sessions, A);
        assert_eq!(
            log_in(&mut sessions, B),
            [
                Effect::Send(A, AccountReply::LoggedInElsewhere),
                Effect::Close(A),
                Effect::Send(B, logged_in_reply()),
            ]
        );
        assert_eq!(sessions.account(A), None);
        assert_eq!(sessions.account(B), Some(&apollo()));
        // The closing connection is ignored.
        let ticket = AccountRequest::Ticket { world_key: WORLD };
        assert_eq!(sessions.request(A, ticket, NOW), []);
        // When it closes, B stays logged in.
        sessions.disconnected(A);
        assert_eq!(sessions.account(B), Some(&apollo()));
    }

    #[test]
    fn a_job_for_a_closed_connection_sends_nothing() {
        let mut sessions = sessions();
        sessions.request(A, log_in_request(), NOW);
        sessions.disconnected(A);
        assert_eq!(
            sessions.finished(A, Outcome::LoggedIn(Ok(apollo())), NOW),
            []
        );
        // Nobody is left logged in on the closed connection.
        assert_eq!(
            log_in(&mut sessions, B),
            [Effect::Send(B, logged_in_reply())]
        );
    }

    #[test]
    fn a_login_that_finishes_after_closing_still_closes_the_other_device() {
        let mut sessions = sessions();
        log_in(&mut sessions, A);
        sessions.request(B, log_in_request(), NOW);
        sessions.disconnected(B);
        // B's login replaced the account's key, so A goes.
        assert_eq!(
            sessions.finished(B, Outcome::LoggedIn(Ok(apollo())), NOW),
            [
                Effect::Send(A, AccountReply::LoggedInElsewhere),
                Effect::Close(A),
            ]
        );
    }
}
