//! Who is playing: joining with Hello, the player limit, and which player
//! controls the map. No I/O: the network task acts on the answers.

use wyrmwire_protocol::{Hello, RejectReason, check_version};
pub use wyrmwire_transport::ClientId;

/// The answer to a Hello.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Join {
    Joined,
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

/// The players who have joined, in the order they joined.
#[derive(Debug)]
pub struct Players {
    max: u32,
    accept_any_ticket: bool,
    joined: Vec<ClientId>,
}

impl Players {
    /// `accept_any_ticket` is the dev setting; without it, every ticket is
    /// refused until tickets can be checked.
    pub fn new(max: u32, accept_any_ticket: bool) -> Self {
        Self {
            max,
            accept_any_ticket,
            joined: Vec::new(),
        }
    }

    /// Handles a Hello: checks the protocol version, then the ticket, then
    /// that there's room.
    pub fn hello(&mut self, client: ClientId, hello: &Hello) -> Join {
        if self.is_joined(client) {
            return Join::AlreadyJoined;
        }
        if let Err(reason) = check_version(hello.protocol_version) {
            return Join::Rejected(reason);
        }
        if !self.accept_any_ticket {
            return Join::Rejected(RejectReason::BadTicket);
        }
        if self.joined.len() >= self.max as usize {
            return Join::Rejected(RejectReason::Full);
        }
        self.joined.push(client);
        Join::Joined
    }

    /// Removes a player who disconnected. Harmless if they never joined.
    pub fn leave(&mut self, client: ClientId) {
        self.joined.retain(|&c| c != client);
    }

    pub fn is_joined(&self, client: ClientId) -> bool {
        self.joined.contains(&client)
    }

    /// The player who controls the map: whoever has been here longest.
    pub fn controller(&self) -> Option<ClientId> {
        self.joined.first().copied()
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

    /// Joined players, in the order they joined.
    pub fn joined(&self) -> impl Iterator<Item = ClientId> + '_ {
        self.joined.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wyrmwire_protocol::{Hello, PROTOCOL_VERSION};

    fn hello() -> Hello {
        Hello {
            protocol_version: PROTOCOL_VERSION,
            ticket: Vec::new(),
        }
    }

    fn dev(max: u32) -> Players {
        Players::new(max, true)
    }

    const A: ClientId = ClientId(1);
    const B: ClientId = ClientId(2);
    const C: ClientId = ClientId(3);

    #[test]
    fn a_player_joins_and_controls_the_empty_map() {
        let mut players = dev(16);
        assert_eq!(players.hello(A, &hello()), Join::Joined);
        assert!(players.is_joined(A));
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
            players.hello(A, &old),
            Join::Rejected(RejectReason::VersionMismatch {
                server: PROTOCOL_VERSION
            })
        );
        assert!(!players.is_joined(A));
    }

    #[test]
    fn tickets_are_refused_unless_the_dev_setting_is_on() {
        let mut strict = Players::new(16, false);
        assert_eq!(
            strict.hello(A, &hello()),
            Join::Rejected(RejectReason::BadTicket)
        );
        let mut lax = dev(16);
        let any = Hello {
            ticket: vec![1, 2, 3],
            ..hello()
        };
        assert_eq!(lax.hello(A, &any), Join::Joined);
    }

    #[test]
    fn version_is_checked_before_the_ticket() {
        let mut strict = Players::new(16, false);
        let old = Hello {
            protocol_version: 0,
            ..hello()
        };
        assert!(matches!(
            strict.hello(A, &old),
            Join::Rejected(RejectReason::VersionMismatch { .. })
        ));
    }

    #[test]
    fn a_full_server_rejects_until_someone_leaves() {
        let mut players = dev(2);
        players.hello(A, &hello());
        players.hello(B, &hello());
        assert_eq!(
            players.hello(C, &hello()),
            Join::Rejected(RejectReason::Full)
        );
        players.leave(A);
        assert_eq!(players.hello(C, &hello()), Join::Joined);
    }

    #[test]
    fn saying_hello_twice_changes_nothing() {
        let mut players = dev(2);
        players.hello(A, &hello());
        assert_eq!(players.hello(A, &hello()), Join::AlreadyJoined);
        assert_eq!(players.joined().collect::<Vec<_>>(), [A]);
    }

    #[test]
    fn only_the_controller_may_command() {
        let mut players = dev(16);
        assert_eq!(players.check_command(A), CommandCheck::NotJoined);
        players.hello(A, &hello());
        players.hello(B, &hello());
        assert_eq!(players.check_command(A), CommandCheck::Allowed);
        assert_eq!(players.check_command(B), CommandCheck::NotController);
        assert_eq!(players.check_command(C), CommandCheck::NotJoined);
    }

    #[test]
    fn control_passes_to_the_longest_connected_player() {
        let mut players = dev(16);
        players.hello(A, &hello());
        players.hello(B, &hello());
        players.hello(C, &hello());
        players.leave(B);
        assert_eq!(players.controller(), Some(A));
        players.leave(A);
        assert_eq!(players.controller(), Some(C));
        players.leave(C);
        assert_eq!(players.controller(), None);
        players.hello(B, &hello());
        assert_eq!(players.controller(), Some(B));
    }

    #[test]
    fn leaving_without_joining_is_harmless() {
        let mut players = dev(16);
        players.hello(A, &hello());
        players.leave(B);
        assert_eq!(players.joined().collect::<Vec<_>>(), [A]);
    }

    #[test]
    fn players_are_listed_in_the_order_they_joined() {
        let mut players = dev(16);
        for id in [C, A, B] {
            players.hello(id, &hello());
        }
        assert_eq!(players.joined().collect::<Vec<_>>(), [C, A, B]);
    }
}
