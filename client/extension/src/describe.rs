//! What to tell the player when something is refused or a connection
//! ends.

use wyrmwire_protocol::{
    AccountRefusal, CloseReason, PROTOCOL_VERSION, PasswordProblem, RejectReason, UsernameProblem,
};
use wyrmwire_transport::DisconnectReason;

use crate::connection::{AccountClosed, Left};

/// Why the account service refused. `now` is seconds since the Unix epoch,
/// for how long a lockout has left.
///
/// The length limits repeat the account service's rules
/// (`account-service/src/username.rs` and `password.rs`).
pub fn refusal(why: &AccountRefusal, now: i64) -> String {
    match why {
        AccountRefusal::VersionMismatch { server } => format!(
            "The account service runs a different version of the game (protocol {server}, this game {PROTOCOL_VERSION}). Update the game."
        ),
        AccountRefusal::BadUsername(problem) => match problem {
            UsernameProblem::TooShort => "Usernames need at least 3 characters.".to_owned(),
            UsernameProblem::TooLong => "Usernames can have at most 20 characters.".to_owned(),
            UsernameProblem::InvalidCharacter(c) => format!("Usernames can't contain \"{c}\"."),
        },
        AccountRefusal::BadPassword(problem) => match problem {
            PasswordProblem::TooShort => "Passwords need at least 6 characters.",
            PasswordProblem::TooLong => "Passwords can have at most 128 characters.",
            PasswordProblem::AllDigits => "Passwords can't be only digits.",
        }
        .to_owned(),
        AccountRefusal::UsernameTaken => "That username is taken.".to_owned(),
        AccountRefusal::WrongCredentials => {
            "Wrong username, password, or recovery code.".to_owned()
        }
        AccountRefusal::Locked { until } => {
            let minutes = ((until - now).max(1) + 59) / 60;
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            format!("Too many failed attempts. Try again in {minutes} {unit}.")
        }
        AccountRefusal::NotLoggedIn => "Log in first.".to_owned(),
        AccountRefusal::AlreadyLoggedIn => "Already logged in.".to_owned(),
        AccountRefusal::ServiceError => {
            "The account service had a problem. Try again later.".to_owned()
        }
    }
}

/// Why the account service connection ended.
pub fn account_closed(why: &AccountClosed) -> String {
    match why {
        AccountClosed::LoggedInElsewhere => "You logged in on another device.".to_owned(),
        AccountClosed::Lost(DisconnectReason::HandshakeTimedOut) => {
            "Can't reach the account service.".to_owned()
        }
        AccountClosed::Lost(_) => "Lost the connection to the account service.".to_owned(),
        AccountClosed::Broken(detail) => {
            format!("The account service sent something this game can't use ({detail}).")
        }
    }
}

/// Why the player isn't in the world.
pub fn left(why: &Left, now: i64) -> String {
    match why {
        Left::TicketRefused(refused) => {
            format!(
                "Couldn't get a ticket for this world: {}",
                refusal(refused, now)
            )
        }
        Left::Rejected(reason) => match reason {
            RejectReason::VersionMismatch { server } => format!(
                "This world runs a different version of the game (protocol {server}, this game {PROTOCOL_VERSION}). Update the game."
            ),
            RejectReason::BadTicket => "This world didn't accept your login.".to_owned(),
            RejectReason::Banned => "You're banned from this world.".to_owned(),
            RejectReason::Full => "This world is full.".to_owned(),
            RejectReason::TicketExpired => {
                "Your login for this world ran out. Check your device's clock.".to_owned()
            }
            RejectReason::TicketForAnotherWorld => {
                "This world's key doesn't match client.toml.".to_owned()
            }
        },
        Left::Closed(CloseReason::JoinedElsewhere) => {
            "You joined this world from another device.".to_owned()
        }
        Left::Lost(DisconnectReason::HandshakeTimedOut) => "Can't reach this world.".to_owned(),
        Left::Lost(_) => "Lost the connection to this world.".to_owned(),
        Left::Broken(detail) => {
            format!("This world sent something this game can't use ({detail}).")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_say_what_to_do() {
        let version_mismatch = format!(
            "The account service runs a different version of the game (protocol 7, this game {}). Update the game.",
            wyrmwire_protocol::PROTOCOL_VERSION
        );
        let cases = [
            (
                AccountRefusal::WrongCredentials,
                "Wrong username, password, or recovery code.",
            ),
            (AccountRefusal::UsernameTaken, "That username is taken."),
            (
                AccountRefusal::BadUsername(UsernameProblem::InvalidCharacter('/')),
                "Usernames can't contain \"/\".",
            ),
            (
                AccountRefusal::BadPassword(PasswordProblem::AllDigits),
                "Passwords can't be only digits.",
            ),
            (
                AccountRefusal::VersionMismatch { server: 7 },
                version_mismatch.as_str(),
            ),
        ];
        for (why, text) in cases {
            assert_eq!(refusal(&why, 0), text);
        }
    }

    #[test]
    fn a_lockout_says_how_long_is_left_in_whole_minutes() {
        let locked = AccountRefusal::Locked { until: 1_000 };
        assert_eq!(
            refusal(&locked, 1_000 - 14 * 60 - 1),
            "Too many failed attempts. Try again in 15 minutes."
        );
        assert_eq!(
            refusal(&locked, 1_000 - 30),
            "Too many failed attempts. Try again in 1 minute."
        );
    }

    #[test]
    fn leaving_a_world_says_why() {
        let cases = [
            (Left::Rejected(RejectReason::Full), "This world is full."),
            (
                Left::Closed(CloseReason::JoinedElsewhere),
                "You joined this world from another device.",
            ),
            (
                Left::Lost(DisconnectReason::HandshakeTimedOut),
                "Can't reach this world.",
            ),
            (
                Left::Lost(DisconnectReason::TimedOut),
                "Lost the connection to this world.",
            ),
            (
                Left::TicketRefused(AccountRefusal::NotLoggedIn),
                "Couldn't get a ticket for this world: Log in first.",
            ),
        ];
        for (why, text) in cases {
            assert_eq!(left(&why, 0), text);
        }
    }

    #[test]
    fn closing_the_account_link_says_why() {
        assert_eq!(
            account_closed(&AccountClosed::LoggedInElsewhere),
            "You logged in on another device."
        );
        assert_eq!(
            account_closed(&AccountClosed::Lost(DisconnectReason::HandshakeTimedOut)),
            "Can't reach the account service."
        );
    }
}
