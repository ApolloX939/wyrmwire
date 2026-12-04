//! Issuing login tickets, signed with the service's Ed25519 key. World
//! servers check them with [`wyrmwire_protocol::check_ticket`].

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use time::OffsetDateTime;
use wyrmwire_protocol::ticket::{TICKET_LIFETIME_SECS, TicketBody, ticket_bytes};

use crate::accounts::LoggedIn;
use crate::store::AccountKey;

/// Signs login tickets.
pub struct TicketIssuer {
    key: SigningKey,
}

impl TicketIssuer {
    /// An issuer with the signing key made from `secret` (32 random bytes,
    /// as kept in the signing key file).
    pub fn new(secret: [u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(&secret),
        }
    }

    /// The key world servers check tickets with.
    pub fn public_key(&self) -> VerifyingKey {
        self.key.verifying_key()
    }

    /// A ticket for `account`, whose connection proved `client_key`, to
    /// join the world server with Noise key `world_key`. Valid for
    /// [`TICKET_LIFETIME_SECS`] from `now`.
    pub fn issue(
        &self,
        account: &LoggedIn,
        client_key: AccountKey,
        world_key: [u8; 32],
        now: OffsetDateTime,
    ) -> Vec<u8> {
        // Times before 1970 don't happen; 0 would only make it expired.
        let issued_at = u64::try_from(now.unix_timestamp()).unwrap_or(0);
        let body = TicketBody {
            account_id: account.id.0,
            username: account.username.clone(),
            client_key,
            world_key,
            issued_at,
            expires_at: issued_at + TICKET_LIFETIME_SECS,
        };
        ticket_bytes(&body, |bytes| self.key.sign(bytes).to_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::AccountId;
    use time::macros::datetime;
    use wyrmwire_protocol::{TicketError, check_ticket};

    const NOW: OffsetDateTime = datetime!(2026-12-03 12:00 UTC);

    fn account() -> LoggedIn {
        LoggedIn {
            id: AccountId(42),
            username: "Apollo".to_owned(),
        }
    }

    fn unix(time: OffsetDateTime) -> u64 {
        time.unix_timestamp() as u64
    }

    #[test]
    fn world_servers_accept_its_tickets() {
        let issuer = TicketIssuer::new([5; 32]);
        let ticket = issuer.issue(&account(), [1; 32], [2; 32], NOW);
        let body =
            check_ticket(&ticket, &issuer.public_key(), &[2; 32], &[1; 32], unix(NOW)).unwrap();
        assert_eq!(
            body,
            TicketBody {
                account_id: 42,
                username: "Apollo".to_owned(),
                client_key: [1; 32],
                world_key: [2; 32],
                issued_at: unix(NOW),
                expires_at: unix(NOW) + TICKET_LIFETIME_SECS,
            }
        );
    }

    #[test]
    fn the_same_secret_makes_the_same_key() {
        let a = TicketIssuer::new([5; 32]);
        let b = TicketIssuer::new([5; 32]);
        let c = TicketIssuer::new([6; 32]);
        assert_eq!(a.public_key(), b.public_key());
        assert_ne!(a.public_key(), c.public_key());
        let ticket = c.issue(&account(), [1; 32], [2; 32], NOW);
        assert_eq!(
            check_ticket(&ticket, &a.public_key(), &[2; 32], &[1; 32], unix(NOW)),
            Err(TicketError::BadSignature)
        );
    }
}
