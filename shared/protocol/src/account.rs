//! The messages between clients and the account service.
//!
//! The service answers each request with exactly one reply, in order, so a
//! client matches replies to requests by counting. The only message that
//! isn't a reply is [`AccountReply::LoggedInElsewhere`], sent just before
//! the service closes the connection.

use serde::{Deserialize, Serialize};

/// From a client to the account service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountRequest {
    /// Makes an account and logs in. The connection's Noise key becomes the
    /// account's key.
    SignUp {
        protocol_version: u32,
        username: String,
        password: String,
    },
    /// Logs in. The connection's Noise key replaces the account's key, and
    /// any other device logged in to the account is disconnected.
    LogIn {
        protocol_version: u32,
        username: String,
        password: String,
    },
    /// Sets a new password with a recovery code, then logs in like
    /// [`LogIn`](Self::LogIn).
    Recover {
        protocol_version: u32,
        username: String,
        code: String,
        new_password: String,
    },
    /// A new set of 10 recovery codes, cancelling the old ones. Needs a
    /// login.
    NewRecoveryCodes,
    /// A login ticket for the world server with this Noise public key.
    /// Needs a login.
    Ticket { world_key: [u8; 32] },
}

/// From the account service to a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountReply {
    /// Signed up and logged in. The codes are shown to the player once.
    SignedUp {
        account_id: i64,
        username: String,
        recovery_codes: Vec<String>,
    },
    /// Logged in, by login or recovery. The username is as typed at
    /// sign-up.
    LoggedIn { account_id: i64, username: String },
    /// The new recovery codes.
    RecoveryCodes(Vec<String>),
    /// A ticket to put in the world server's Hello.
    Ticket(Vec<u8>),
    /// The request was refused; nothing changed.
    Refused(AccountRefusal),
    /// Another device logged in to the account. The service closes this
    /// connection.
    LoggedInElsewhere,
}

/// Why the account service refused a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountRefusal {
    /// The client's protocol version differs from the service's.
    VersionMismatch {
        server: u32,
    },
    BadUsername(UsernameProblem),
    BadPassword(PasswordProblem),
    UsernameTaken,
    /// Wrong username, password, or recovery code; which one isn't said.
    WrongCredentials,
    /// Too many failed attempts. Seconds since the Unix epoch.
    Locked {
        until: i64,
    },
    /// The request needs a login first.
    NotLoggedIn,
    /// Sign-up, login and recovery only come first on a connection.
    AlreadyLoggedIn,
    /// The service failed; try again later.
    ServiceError,
}

/// Why a username was refused at sign-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UsernameProblem {
    TooShort,
    TooLong,
    InvalidCharacter(char),
}

/// Why a new password was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PasswordProblem {
    TooShort,
    TooLong,
    AllDigits,
}
