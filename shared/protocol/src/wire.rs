//! Encoding: one format byte, then the message.
//!
//! Only postcard is used now. The format byte lets another format be added
//! later without breaking messages that are already understood.

use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

/// Format byte: postcard.
pub const POSTCARD: u8 = 0;

/// Why bytes couldn't be decoded as a message.
#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("empty message")]
    Empty,
    #[error("unknown message format {0}")]
    UnknownFormat(u8),
    #[error("malformed message: {0}")]
    Malformed(#[from] postcard::Error),
    #[error("{0} bytes left over after the message")]
    TrailingBytes(usize),
}

/// Encodes a message.
pub fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    let mut bytes = vec![POSTCARD];
    bytes.extend(postcard::to_allocvec(message).expect("messages always encode"));
    bytes
}

/// Decodes a message, refusing anything that isn't exactly one message.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, DecodeError> {
    let (&format, body) = bytes.split_first().ok_or(DecodeError::Empty)?;
    if format != POSTCARD {
        return Err(DecodeError::UnknownFormat(format));
    }
    let (message, rest) = postcard::take_from_bytes(body)?;
    if !rest.is_empty() {
        return Err(DecodeError::TrailingBytes(rest.len()));
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::*;

    fn client_messages() -> Vec<ClientMessage> {
        vec![
            ClientMessage::Hello(Hello {
                protocol_version: 1,
                ticket: vec![1, 2, 3],
            }),
            ClientMessage::Command(WireCommand::MoveTo {
                colonist: 7,
                target: Tile { x: -3, y: 40 },
            }),
            ClientMessage::Command(WireCommand::SetTerrain {
                tile: Tile { x: 1, y: 2 },
                terrain: 5,
            }),
        ]
    }

    fn colonist() -> WireColonist {
        WireColonist {
            id: 2,
            name: "Wren".to_owned(),
            tile: Tile { x: 10, y: 11 },
            path: vec![Tile { x: 11, y: 11 }, Tile { x: 12, y: 12 }],
            progress: 30_000,
            step_need: 100_000,
            searching: true,
        }
    }

    fn server_messages() -> Vec<ServerMessage> {
        let chunk = WireChunk {
            x: 1,
            y: 2,
            runs: vec![
                Run {
                    terrain: 1,
                    length: 1000,
                },
                Run {
                    terrain: 3,
                    length: 24,
                },
            ],
        };
        vec![
            ServerMessage::Welcome(Welcome { tick: 99 }),
            ServerMessage::Rejected(RejectReason::VersionMismatch { server: 1 }),
            ServerMessage::Rejected(RejectReason::BadTicket),
            ServerMessage::Rejected(RejectReason::Banned),
            ServerMessage::Rejected(RejectReason::Full),
            ServerMessage::MapSnapshot(MapSnapshot {
                tick: 5,
                width: 40,
                height: 70,
                chunks: vec![chunk.clone()],
                colonists: vec![colonist()],
            }),
            ServerMessage::TickUpdate(TickUpdate {
                tick: 6,
                chunks: vec![chunk],
                colonists: vec![colonist()],
                motion: vec![WireMotion {
                    id: 3,
                    tile: Tile { x: 8, y: 9 },
                    path_left: 12,
                    progress: 20_000,
                    step_need: 141_000,
                    searching: false,
                }],
                removed_colonists: vec![4],
            }),
        ]
    }

    #[test]
    fn every_message_round_trips() {
        for message in client_messages() {
            assert_eq!(decode::<ClientMessage>(&encode(&message)).unwrap(), message);
        }
        for message in server_messages() {
            assert_eq!(decode::<ServerMessage>(&encode(&message)).unwrap(), message);
        }
    }

    #[test]
    fn messages_start_with_the_postcard_format_byte() {
        let bytes = encode(&ServerMessage::Welcome(Welcome { tick: 1 }));
        assert_eq!(bytes[0], POSTCARD);
        assert_eq!(POSTCARD, 0);
    }

    #[test]
    fn refuses_empty_input() {
        assert!(matches!(
            decode::<ServerMessage>(&[]),
            Err(DecodeError::Empty)
        ));
    }

    #[test]
    fn refuses_unknown_formats() {
        let mut bytes = encode(&ServerMessage::Welcome(Welcome { tick: 1 }));
        bytes[0] = 9;
        assert!(matches!(
            decode::<ServerMessage>(&bytes),
            Err(DecodeError::UnknownFormat(9))
        ));
    }

    #[test]
    fn refuses_malformed_and_truncated_messages() {
        assert!(matches!(
            decode::<ServerMessage>(&[POSTCARD, 200]),
            Err(DecodeError::Malformed(_))
        ));
        let bytes = encode(&server_messages()[5]);
        assert!(matches!(
            decode::<ServerMessage>(&bytes[..bytes.len() - 3]),
            Err(DecodeError::Malformed(_))
        ));
    }

    #[test]
    fn refuses_trailing_bytes() {
        let mut bytes = encode(&ServerMessage::Welcome(Welcome { tick: 1 }));
        bytes.push(0);
        assert!(matches!(
            decode::<ServerMessage>(&bytes),
            Err(DecodeError::TrailingBytes(1))
        ));
    }
}
