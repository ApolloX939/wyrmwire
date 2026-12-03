//! The packets on the wire. Every packet starts with a kind byte:
//!
//! - Init (client to server): `[1][client index: u32][Noise message]`
//! - Response (server to client):
//!   `[2][server index: u32][client index: u32][Noise message]`
//! - Data: `[3][receiver's index: u32][counter: u64][sealed payload]`
//!
//! Numbers are little-endian. An index names a session on the side that
//! chose it. A response is smaller than the init it answers, so a forged
//! source address can't use the server to send someone more bytes than
//! the forger sent.

use crate::noise::{INIT_LEN, RESPONSE_LEN, TAG_LEN};

const INIT: u8 = 1;
const RESPONSE: u8 = 2;
const DATA: u8 = 3;

const INIT_PACKET_LEN: usize = 1 + 4 + INIT_LEN;
const RESPONSE_PACKET_LEN: usize = 1 + 4 + 4 + RESPONSE_LEN;
const DATA_HEADER_LEN: usize = 1 + 4 + 8;

/// The largest packet we send: IPv6's minimum MTU, so packets are never
/// split by the network.
pub const MAX_PACKET: usize = 1_280;

/// What a data packet's payload holds, in its first byte: nothing (it only
/// shows the connection is alive), a renet packet, or a disconnect notice.
pub(crate) const KEEPALIVE: u8 = 0;
pub(crate) const RENET: u8 = 1;
pub(crate) const DISCONNECT: u8 = 2;

/// A packet, parsed but not yet decrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packet<'a> {
    Init {
        sender: u32,
        noise: &'a [u8],
    },
    Response {
        sender: u32,
        receiver: u32,
        noise: &'a [u8],
    },
    Data {
        receiver: u32,
        counter: u64,
        sealed: &'a [u8],
    },
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

impl<'a> Packet<'a> {
    /// Parses a packet, or `None` if it isn't one of ours.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let (&kind, _) = bytes.split_first()?;
        match kind {
            INIT if bytes.len() == INIT_PACKET_LEN => Some(Self::Init {
                sender: u32_at(bytes, 1),
                noise: &bytes[5..],
            }),
            RESPONSE if bytes.len() == RESPONSE_PACKET_LEN => Some(Self::Response {
                sender: u32_at(bytes, 1),
                receiver: u32_at(bytes, 5),
                noise: &bytes[9..],
            }),
            DATA if bytes.len() >= DATA_HEADER_LEN + TAG_LEN => Some(Self::Data {
                receiver: u32_at(bytes, 1),
                counter: u64::from_le_bytes(bytes[5..13].try_into().expect("8 bytes")),
                sealed: &bytes[DATA_HEADER_LEN..],
            }),
            _ => None,
        }
    }
}

/// An init packet.
pub fn init(sender: u32, noise: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(INIT_PACKET_LEN);
    bytes.push(INIT);
    bytes.extend(sender.to_le_bytes());
    bytes.extend(noise);
    bytes
}

/// A response packet.
pub fn response(sender: u32, receiver: u32, noise: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(RESPONSE_PACKET_LEN);
    bytes.push(RESPONSE);
    bytes.extend(sender.to_le_bytes());
    bytes.extend(receiver.to_le_bytes());
    bytes.extend(noise);
    bytes
}

/// The part of a data packet's header that's authenticated with the
/// payload. (The counter is authenticated as the Noise nonce.)
pub fn data_header(receiver: u32) -> [u8; 5] {
    let mut header = [DATA, 0, 0, 0, 0];
    header[1..].copy_from_slice(&receiver.to_le_bytes());
    header
}

/// A data packet.
pub fn data(receiver: u32, counter: u64, sealed: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(DATA_HEADER_LEN + sealed.len());
    bytes.extend(data_header(receiver));
    bytes.extend(counter.to_le_bytes());
    bytes.extend(sealed);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::{INIT_LEN, RESPONSE_LEN};

    #[test]
    fn init_packets_round_trip() {
        let noise = [7; INIT_LEN];
        let bytes = init(42, &noise);
        assert_eq!(bytes.len(), 1 + 4 + INIT_LEN);
        assert_eq!(
            Packet::parse(&bytes),
            Some(Packet::Init {
                sender: 42,
                noise: &noise
            })
        );
    }

    #[test]
    fn response_packets_round_trip_and_are_smaller_than_inits() {
        let noise = [9; RESPONSE_LEN];
        let bytes = response(5, 42, &noise);
        assert!(bytes.len() < 1 + 4 + INIT_LEN);
        assert_eq!(
            Packet::parse(&bytes),
            Some(Packet::Response {
                sender: 5,
                receiver: 42,
                noise: &noise
            })
        );
    }

    #[test]
    fn data_packets_round_trip() {
        let bytes = data(5, 1_000_000, b"sealed bytes and a tag..");
        assert_eq!(
            Packet::parse(&bytes),
            Some(Packet::Data {
                receiver: 5,
                counter: 1_000_000,
                sealed: b"sealed bytes and a tag..",
            })
        );
        assert_eq!(data_header(5), bytes[..5]);
    }

    #[test]
    fn bad_packets_are_refused() {
        assert_eq!(Packet::parse(&[]), None);
        assert_eq!(Packet::parse(&[9, 0, 0, 0, 0]), None);
        let good_init = init(1, &[0; INIT_LEN]);
        assert_eq!(Packet::parse(&good_init[..good_init.len() - 1]), None);
        let good_response = response(1, 2, &[0; RESPONSE_LEN]);
        let mut long = good_response.clone();
        long.push(0);
        assert_eq!(Packet::parse(&long), None);
        // A data packet needs at least a tag after its header.
        assert_eq!(Packet::parse(&data(1, 2, &[0; 15])), None);
    }
}
