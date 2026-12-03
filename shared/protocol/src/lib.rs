//! Wyrmwire network messages, shared by the servers and the client.

/// Version of the network protocol. Clients and servers compare it to check
/// they can talk to each other.
pub const PROTOCOL_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_version_starts_at_one() {
        assert_eq!(PROTOCOL_VERSION, 1);
    }
}
