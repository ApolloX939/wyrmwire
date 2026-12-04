//! Wyrmwire network messages, shared by the servers and the client: world
//! messages, account service messages, and login tickets.
//!
//! Messages are plain Rust types with their own wire structs (not the
//! sim's types), so the wire format only changes on purpose. Every
//! encoded message starts with one format byte, then the message.

pub mod account;
pub mod chunk;
pub mod messages;
pub mod ticket;
pub mod wire;

pub use account::*;
pub use chunk::{CHUNK_TILES, ChunkError};
pub use messages::*;
pub use ticket::{TicketBody, TicketError, check_ticket, ticket_bytes};
pub use wire::{DecodeError, decode, encode};

/// Version of the network protocol. Clients and servers compare it to check
/// they can talk to each other.
pub const PROTOCOL_VERSION: u32 = 1;

/// Checks a client's protocol version against ours.
pub fn check_version(client_version: u32) -> Result<(), RejectReason> {
    if client_version == PROTOCOL_VERSION {
        Ok(())
    } else {
        Err(RejectReason::VersionMismatch {
            server: PROTOCOL_VERSION,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_version_starts_at_one() {
        assert_eq!(PROTOCOL_VERSION, 1);
    }

    #[test]
    fn matching_versions_are_accepted() {
        assert_eq!(check_version(PROTOCOL_VERSION), Ok(()));
        assert_eq!(
            check_version(PROTOCOL_VERSION + 1),
            Err(RejectReason::VersionMismatch {
                server: PROTOCOL_VERSION
            })
        );
    }
}
