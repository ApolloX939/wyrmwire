//! Login tickets: signed by the account service, checked by world servers
//! on their own, once, when a player connects.
//!
//! A ticket is a format byte, the postcard-encoded [`TicketBody`], then a
//! 64-byte Ed25519 signature over everything before it.

use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::RejectReason;

/// The ticket layout this build reads and writes.
pub const TICKET_FORMAT: u8 = 1;
/// How long a ticket is valid after it's issued.
pub const TICKET_LIFETIME_SECS: u64 = 5 * 60;
/// How far a world server's clock may differ from the account service's.
pub const CLOCK_ALLOWANCE_SECS: u64 = 30;
/// Length of the Ed25519 signature at the end of a ticket.
pub const SIGNATURE_LEN: usize = 64;

/// What a ticket says. Times are seconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketBody {
    pub account_id: i64,
    pub username: String,
    /// The account's Noise public key: the client must connect with it.
    pub client_key: [u8; 32],
    /// The Noise public key of the world server the ticket is for.
    pub world_key: [u8; 32],
    pub issued_at: u64,
    pub expires_at: u64,
}

/// Why a ticket was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TicketError {
    #[error("the ticket is damaged or in an unknown format")]
    Damaged,
    #[error("the ticket's signature is wrong")]
    BadSignature,
    #[error("the ticket is for another world server")]
    WrongWorld,
    #[error("the ticket is for another key than the connection's")]
    WrongKey,
    #[error("the ticket was issued in the future")]
    NotYetValid,
    #[error("the ticket has expired")]
    Expired,
}

impl TicketError {
    /// What to tell the player.
    pub fn reject_reason(self) -> RejectReason {
        match self {
            Self::Expired => RejectReason::TicketExpired,
            Self::WrongWorld => RejectReason::TicketForAnotherWorld,
            Self::Damaged | Self::BadSignature | Self::WrongKey | Self::NotYetValid => {
                RejectReason::BadTicket
            }
        }
    }
}

/// Builds a ticket, with `sign` making the signature over the bytes it's
/// given.
pub fn ticket_bytes(body: &TicketBody, sign: impl FnOnce(&[u8]) -> [u8; SIGNATURE_LEN]) -> Vec<u8> {
    let mut bytes = vec![TICKET_FORMAT];
    bytes = postcard::to_extend(body, bytes).expect("a ticket body always encodes");
    let signature = sign(&bytes);
    bytes.extend_from_slice(&signature);
    bytes
}

/// Checks a ticket for a connection to the world server `world_key`, from a
/// client that proved `client_key`, at `now` (seconds since the Unix
/// epoch). Returns what it says if it's good.
pub fn check_ticket(
    bytes: &[u8],
    service_key: &VerifyingKey,
    world_key: &[u8; 32],
    client_key: &[u8; 32],
    now: u64,
) -> Result<TicketBody, TicketError> {
    let split = bytes
        .len()
        .checked_sub(SIGNATURE_LEN)
        .ok_or(TicketError::Damaged)?;
    let (signed, signature) = bytes.split_at(split);
    let Some((&TICKET_FORMAT, encoded)) = signed.split_first() else {
        return Err(TicketError::Damaged);
    };
    let signature =
        ed25519_dalek::Signature::from_slice(signature).map_err(|_| TicketError::BadSignature)?;
    service_key
        .verify_strict(signed, &signature)
        .map_err(|_| TicketError::BadSignature)?;
    let body: TicketBody = postcard::from_bytes(encoded).map_err(|_| TicketError::Damaged)?;

    if &body.world_key != world_key {
        return Err(TicketError::WrongWorld);
    }
    if &body.client_key != client_key {
        return Err(TicketError::WrongKey);
    }
    if body.issued_at > now.saturating_add(CLOCK_ALLOWANCE_SECS) {
        return Err(TicketError::NotYetValid);
    }
    if now > body.expires_at.saturating_add(CLOCK_ALLOWANCE_SECS) {
        return Err(TicketError::Expired);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    const NOW: u64 = 1_800_000_000;
    const WORLD: [u8; 32] = [7; 32];
    const CLIENT: [u8; 32] = [9; 32];

    fn service() -> SigningKey {
        SigningKey::from_bytes(&[1; 32])
    }

    fn body() -> TicketBody {
        TicketBody {
            account_id: 42,
            username: "Ash".to_owned(),
            client_key: CLIENT,
            world_key: WORLD,
            issued_at: NOW,
            expires_at: NOW + TICKET_LIFETIME_SECS,
        }
    }

    fn issue(body: &TicketBody, key: &SigningKey) -> Vec<u8> {
        ticket_bytes(body, |bytes| key.sign(bytes).to_bytes())
    }

    fn check_at(bytes: &[u8], now: u64) -> Result<TicketBody, TicketError> {
        check_ticket(bytes, &service().verifying_key(), &WORLD, &CLIENT, now)
    }

    #[test]
    fn a_good_ticket_is_accepted_and_read() {
        let ticket = issue(&body(), &service());
        assert_eq!(ticket[0], TICKET_FORMAT);
        assert_eq!(check_at(&ticket, NOW + 10), Ok(body()));
    }

    #[test]
    fn another_services_signature_is_refused() {
        let forged = issue(&body(), &SigningKey::from_bytes(&[2; 32]));
        assert_eq!(check_at(&forged, NOW), Err(TicketError::BadSignature));
    }

    #[test]
    fn any_changed_byte_is_refused() {
        let ticket = issue(&body(), &service());
        for i in 0..ticket.len() {
            let mut changed = ticket.clone();
            changed[i] ^= 1;
            assert!(check_at(&changed, NOW).is_err(), "byte {i}");
        }
    }

    #[test]
    fn damaged_tickets_are_refused() {
        let ticket = issue(&body(), &service());
        for bad in [
            &[][..],
            &ticket[..SIGNATURE_LEN],
            &ticket[..ticket.len() - 1],
        ] {
            assert!(check_at(bad, NOW).is_err());
        }
        assert_eq!(check_at(&[], NOW), Err(TicketError::Damaged));
        let mut other_format = ticket.clone();
        other_format[0] = TICKET_FORMAT + 1;
        assert_eq!(check_at(&other_format, NOW), Err(TicketError::Damaged));
    }

    #[test]
    fn a_ticket_for_another_world_is_refused() {
        let other = TicketBody {
            world_key: [8; 32],
            ..body()
        };
        let ticket = issue(&other, &service());
        assert_eq!(check_at(&ticket, NOW), Err(TicketError::WrongWorld));
    }

    #[test]
    fn a_ticket_for_another_key_is_refused() {
        let other = TicketBody {
            client_key: [8; 32],
            ..body()
        };
        let ticket = issue(&other, &service());
        assert_eq!(check_at(&ticket, NOW), Err(TicketError::WrongKey));
    }

    #[test]
    fn clocks_may_differ_by_the_allowance() {
        let ticket = issue(&body(), &service());
        let expires = NOW + TICKET_LIFETIME_SECS;
        assert!(check_at(&ticket, expires + CLOCK_ALLOWANCE_SECS).is_ok());
        assert_eq!(
            check_at(&ticket, expires + CLOCK_ALLOWANCE_SECS + 1),
            Err(TicketError::Expired)
        );
        assert!(check_at(&ticket, NOW - CLOCK_ALLOWANCE_SECS).is_ok());
        assert_eq!(
            check_at(&ticket, NOW - CLOCK_ALLOWANCE_SECS - 1),
            Err(TicketError::NotYetValid)
        );
    }

    #[test]
    fn errors_map_to_what_the_player_is_told() {
        assert_eq!(
            TicketError::Expired.reject_reason(),
            RejectReason::TicketExpired
        );
        assert_eq!(
            TicketError::WrongWorld.reject_reason(),
            RejectReason::TicketForAnotherWorld
        );
        for err in [
            TicketError::Damaged,
            TicketError::BadSignature,
            TicketError::WrongKey,
            TicketError::NotYetValid,
        ] {
            assert_eq!(err.reject_reason(), RejectReason::BadTicket);
        }
    }
}
