//! Who is playing: joining with Hello and a login ticket, the player limit,
//! and which player controls the map. No I/O: the network task acts on the
//! answers.

use ed25519_dalek::VerifyingKey;
use wyrmwire_protocol::{Hello, RejectReason, check_ticket, check_version};
pub use wyrmwire_transport::ClientId;

/// How login tickets are checked.
#[derive(Debug, Clone)]
pub enum Tickets {
    /// The dev setting: anyone joins, with no account.
    AcceptAny,
    /// Tickets must be signed by the account service, for this world.
    Check {
        /// Boxed: it holds the decompressed curve point, which is large.
        service_key: Box<VerifyingKey>,
        /// This world server's Noise public key.
        world_key: [u8; 32],
    },
}

/// The account a player joined with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub username: String,
}

/// The answer to a Hello.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Join {
    /// `replaced` is the account's older connection, which this one took
    /// the place of and which should be closed.
    Joined {
        replaced: Option<ClientId>,
    },
    /// The player was already in; nothing changed.
    AlreadyJoined,
    Rejected(RejectReason),
}

/// Whether a player's command may go to the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandCheck {
    Allowed,
    /// Only the controlling player may command the map.
    NotController,
    /// The player hasn't joined (no accepted Hello).
    NotJoined,
}

#[derive(Debug)]
struct Player {
    client: ClientId,
    /// None with the dev setting.
    account: Option<Account>,
}

/// The players who have joined, in the order they joined.
#[derive(Debug)]
pub struct Players {
    max: u32,
    tickets: Tickets,
    joined: Vec<Player>,
}

impl Players {
    pub fn new(max: u32, tickets: Tickets) -> Self {
        Self {
            max,
            tickets,
            joined: Vec::new(),
        }
    }

    /// Handles a Hello from a client that proved `client_key` in its
    /// handshake, at `now` (seconds since the Unix epoch): checks the
    /// protocol version, then the ticket, then that there's room. An
    /// account that's already playing moves to the new connection, keeping
    /// its place.
    pub fn hello(
        &mut self,
        client: ClientId,
        client_key: &[u8; 32],
        hello: &Hello,
        now: u64,
    ) -> Join {
        if self.is_joined(client) {
            return Join::AlreadyJoined;
        }
        if let Err(reason) = check_version(hello.protocol_version) {
            return Join::Rejected(reason);
        }
        let account = match &self.tickets {
            Tickets::AcceptAny => None,
            Tickets::Check {
                service_key,
                world_key,
            } => match check_ticket(&hello.ticket, service_key, world_key, client_key, now) {
                Ok(body) => Some(Account {
                    id: body.account_id,
                    username: body.username,
                }),
                Err(err) => return Join::Rejected(err.reject_reason()),
            },
        };
        let same_account = account.as_ref().and_then(|account| {
            self.joined
                .iter_mut()
                .find(|p| p.account.as_ref().map(|a| a.id) == Some(account.id))
        });
        if let Some(player) = same_account {
            let replaced = std::mem::replace(&mut player.client, client);
            player.account = account;
            return Join::Joined {
                replaced: Some(replaced),
            };
        }
        if self.joined.len() >= self.max as usize {
            return Join::Rejected(RejectReason::Full);
        }
        self.joined.push(Player { client, account });
        Join::Joined { replaced: None }
    }

    /// Removes a player who disconnected. Harmless if they never joined.
    pub fn leave(&mut self, client: ClientId) {
        self.joined.retain(|player| player.client != client);
    }

    pub fn is_joined(&self, client: ClientId) -> bool {
        self.player(client).is_some()
    }

    /// The account a player joined with (none with the dev setting).
    pub fn account(&self, client: ClientId) -> Option<&Account> {
        self.player(client)?.account.as_ref()
    }

    /// The player who controls the map: whoever has been here longest.
    pub fn controller(&self) -> Option<ClientId> {
        self.joined.first().map(|player| player.client)
    }

    /// Whether `client` may send commands to the map.
    pub fn check_command(&self, client: ClientId) -> CommandCheck {
        if !self.is_joined(client) {
            CommandCheck::NotJoined
        } else if self.controller() == Some(client) {
            CommandCheck::Allowed
        } else {
            CommandCheck::NotController
        }
    }

    fn player(&self, client: ClientId) -> Option<&Player> {
        self.joined.iter().find(|player| player.client == client)
    }

    /// Joined players, in the order they joined.
    pub fn joined(&self) -> impl Iterator<Item = ClientId> + '_ {
        self.joined.iter().map(|player| player.client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use wyrmwire_protocol::ticket::TICKET_LIFETIME_SECS;
    use wyrmwire_protocol::{Hello, PROTOCOL_VERSION, TicketBody, ticket_bytes};

    const A: ClientId = ClientId(1);
    const B: ClientId = ClientId(2);
    const C: ClientId = ClientId(3);
    const NOW: u64 = 1_800_000_000;
    const WORLD: [u8; 32] = [7; 32];
    const SERVICE_SECRET: [u8; 32] = [9; 32];

    fn key(client: ClientId) -> [u8; 32] {
        [client.0 as u8; 32]
    }

    fn hello() -> Hello {
        Hello {
            protocol_version: PROTOCOL_VERSION,
            ticket: Vec::new(),
        }
    }

    fn dev(max: u32) -> Players {
        Players::new(max, Tickets::AcceptAny)
    }

    fn checked(max: u32) -> Players {
        Players::new(
            max,
            Tickets::Check {
                service_key: Box::new(SigningKey::from_bytes(&SERVICE_SECRET).verifying_key()),
                world_key: WORLD,
            },
        )
    }

    /// A Hello with a ticket for `account` on the connection of `client`.
    fn ticket_hello(account: i64, client: ClientId) -> Hello {
        let body = TicketBody {
            account_id: account,
            username: format!("player{account}"),
            client_key: key(client),
            world_key: WORLD,
            issued_at: NOW,
            expires_at: NOW + TICKET_LIFETIME_SECS,
        };
        let service = SigningKey::from_bytes(&SERVICE_SECRET);
        Hello {
            ticket: ticket_bytes(&body, |bytes| service.sign(bytes).to_bytes()),
            ..hello()
        }
    }

    /// `client` says hello as a dev player.
    fn join(players: &mut Players, client: ClientId) -> Join {
        players.hello(client, &key(client), &hello(), NOW)
    }

    const JOINED: Join = Join::Joined { replaced: None };

    #[test]
    fn a_player_joins_and_controls_the_empty_map() {
        let mut players = dev(16);
        assert_eq!(join(&mut players, A), JOINED);
        assert!(players.is_joined(A));
        assert_eq!(players.account(A), None);
        assert_eq!(players.controller(), Some(A));
        assert_eq!(players.check_command(A), CommandCheck::Allowed);
    }

    #[test]
    fn a_different_protocol_version_is_rejected() {
        let mut players = dev(16);
        let old = Hello {
            protocol_version: PROTOCOL_VERSION + 1,
            ..hello()
        };
        assert_eq!(
            players.hello(A, &key(A), &old, NOW),
            Join::Rejected(RejectReason::VersionMismatch {
                server: PROTOCOL_VERSION
            })
        );
        assert!(!players.is_joined(A));
    }

    #[test]
    fn the_dev_setting_accepts_any_ticket() {
        let mut players = dev(16);
        let any = Hello {
            ticket: vec![1, 2, 3],
            ..hello()
        };
        assert_eq!(players.hello(A, &key(A), &any, NOW), JOINED);
    }

    #[test]
    fn a_good_ticket_joins_with_its_account() {
        let mut players = checked(16);
        assert_eq!(players.hello(A, &key(A), &ticket_hello(5, A), NOW), JOINED);
        assert_eq!(
            players.account(A),
            Some(&Account {
                id: 5,
                username: "player5".to_owned()
            })
        );
    }

    #[test]
    fn bad_tickets_are_rejected_with_the_reason() {
        let mut players = checked(16);
        let cases = [
            (hello(), NOW, RejectReason::BadTicket),
            // Another connection's ticket.
            (ticket_hello(5, B), NOW, RejectReason::BadTicket),
            (
                ticket_hello(5, A),
                NOW + TICKET_LIFETIME_SECS + 3600,
                RejectReason::TicketExpired,
            ),
        ];
        for (hello, now, reason) in cases {
            assert_eq!(
                players.hello(A, &key(A), &hello, now),
                Join::Rejected(reason)
            );
            assert!(!players.is_joined(A));
        }
    }

    #[test]
    fn a_ticket_for_another_world_is_rejected() {
        let mut players = Players::new(
            16,
            Tickets::Check {
                service_key: Box::new(SigningKey::from_bytes(&SERVICE_SECRET).verifying_key()),
                world_key: [8; 32],
            },
        );
        assert_eq!(
            players.hello(A, &key(A), &ticket_hello(5, A), NOW),
            Join::Rejected(RejectReason::TicketForAnotherWorld)
        );
    }

    #[test]
    fn version_is_checked_before_the_ticket() {
        let mut players = checked(16);
        let old = Hello {
            protocol_version: 0,
            ..hello()
        };
        assert!(matches!(
            players.hello(A, &key(A), &old, NOW),
            Join::Rejected(RejectReason::VersionMismatch { .. })
        ));
    }

    #[test]
    fn joining_again_replaces_the_older_connection_in_its_place() {
        let mut players = checked(2);
        players.hello(A, &key(A), &ticket_hello(5, A), NOW);
        players.hello(B, &key(B), &ticket_hello(6, B), NOW);
        // Full, but account 5 is already here, so it moves to C.
        assert_eq!(
            players.hello(C, &key(C), &ticket_hello(5, C), NOW),
            Join::Joined { replaced: Some(A) }
        );
        assert_eq!(players.joined().collect::<Vec<_>>(), [C, B]);
        assert!(!players.is_joined(A));
        assert_eq!(players.controller(), Some(C));
        assert_eq!(players.account(C).map(|a| a.id), Some(5));
    }

    #[test]
    fn a_full_server_rejects_until_someone_leaves() {
        let mut players = dev(2);
        join(&mut players, A);
        join(&mut players, B);
        assert_eq!(join(&mut players, C), Join::Rejected(RejectReason::Full));
        players.leave(A);
        assert_eq!(join(&mut players, C), JOINED);
    }

    #[test]
    fn saying_hello_twice_changes_nothing() {
        let mut players = dev(2);
        join(&mut players, A);
        assert_eq!(join(&mut players, A), Join::AlreadyJoined);
        assert_eq!(players.joined().collect::<Vec<_>>(), [A]);
    }

    #[test]
    fn only_the_controller_may_command() {
        let mut players = dev(16);
        assert_eq!(players.check_command(A), CommandCheck::NotJoined);
        join(&mut players, A);
        join(&mut players, B);
        assert_eq!(players.check_command(A), CommandCheck::Allowed);
        assert_eq!(players.check_command(B), CommandCheck::NotController);
        assert_eq!(players.check_command(C), CommandCheck::NotJoined);
    }

    #[test]
    fn control_passes_to_the_longest_connected_player() {
        let mut players = dev(16);
        join(&mut players, A);
        join(&mut players, B);
        join(&mut players, C);
        players.leave(B);
        assert_eq!(players.controller(), Some(A));
        players.leave(A);
        assert_eq!(players.controller(), Some(C));
        players.leave(C);
        assert_eq!(players.controller(), None);
        join(&mut players, B);
        assert_eq!(players.controller(), Some(B));
    }

    #[test]
    fn leaving_without_joining_is_harmless() {
        let mut players = dev(16);
        join(&mut players, A);
        players.leave(B);
        assert_eq!(players.joined().collect::<Vec<_>>(), [A]);
    }

    #[test]
    fn players_are_listed_in_the_order_they_joined() {
        let mut players = dev(16);
        for id in [C, A, B] {
            join(&mut players, id);
        }
        assert_eq!(players.joined().collect::<Vec<_>>(), [C, A, B]);
    }
}
