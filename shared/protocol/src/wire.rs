//! Encoding: one format byte, then the message.
//!
//! Messages are postcard. Ones over [`COMPRESS_ABOVE`] bytes are also
//! compressed with zstd, which has its own format byte, so a receiver can
//! tell the two apart and new formats can be added later.

use std::io::Read;

use ruzstd::decoding::StreamingDecoder;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

/// Format byte: postcard.
pub const POSTCARD: u8 = 0;

/// Format byte: postcard, compressed with zstd.
pub const POSTCARD_ZSTD: u8 = 1;

/// Messages bigger than this many bytes are compressed.
pub const COMPRESS_ABOVE: usize = 8 * 1024;

/// The most bytes a compressed message may unpack to, so a small message
/// can't make the receiver unpack something huge.
pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;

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
    #[error("bad compressed message: {0}")]
    Decompress(String),
    #[error("compressed message unpacks to more than {MAX_MESSAGE} bytes")]
    TooLarge,
}

/// Encodes a message, compressing it if it's big and that makes it smaller.
pub fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    let body = postcard::to_allocvec(message).expect("messages always encode");
    if body.len() > COMPRESS_ABOVE {
        let packed = compress_to_vec(&body[..], CompressionLevel::Fastest);
        if packed.len() < body.len() {
            return with_format(POSTCARD_ZSTD, packed);
        }
    }
    with_format(POSTCARD, body)
}

fn with_format(format: u8, body: Vec<u8>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(body.len() + 1);
    bytes.push(format);
    bytes.extend(body);
    bytes
}

/// Decodes a message, refusing anything that isn't exactly one message.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, DecodeError> {
    let (&format, body) = bytes.split_first().ok_or(DecodeError::Empty)?;
    match format {
        POSTCARD => parse(body),
        POSTCARD_ZSTD => parse(&decompress(body)?),
        other => Err(DecodeError::UnknownFormat(other)),
    }
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, DecodeError> {
    let (message, rest) = postcard::take_from_bytes(body)?;
    if !rest.is_empty() {
        return Err(DecodeError::TrailingBytes(rest.len()));
    }
    Ok(message)
}

/// Unpacks one zstd frame, refusing bytes after it.
fn decompress(mut packed: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let bad = |err: &dyn std::fmt::Display| DecodeError::Decompress(err.to_string());
    let decoder = StreamingDecoder::new(&mut packed).map_err(|e| bad(&e))?;
    let mut body = Vec::new();
    decoder
        .take(MAX_MESSAGE as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|e| bad(&e))?;
    if body.len() > MAX_MESSAGE {
        return Err(DecodeError::TooLarge);
    }
    if !packed.is_empty() {
        return Err(DecodeError::TrailingBytes(packed.len()));
    }
    Ok(body)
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
            ClientMessage::Command(WireCommand::MoveLine {
                colonists: vec![1, 7],
                from: Tile { x: 0, y: 5 },
                to: Tile { x: 9, y: -5 },
            }),
            ClientMessage::Command(WireCommand::SetTerrain {
                tile: Tile { x: 1, y: 2 },
                terrain: 5,
            }),
            ClientMessage::Command(WireCommand::Mark {
                from: Tile { x: 1, y: 2 },
                to: Tile { x: -3, y: 4 },
                tool: WireTool::Cancel,
            }),
            ClientMessage::Command(WireCommand::SetPriority {
                colonist: 3,
                work: 1,
                priority: 4,
            }),
            ClientMessage::Command(WireCommand::SetNumberedPriorities { numbered: true }),
            ClientMessage::Command(WireCommand::Mark {
                from: Tile { x: 1, y: 2 },
                to: Tile { x: 1, y: 2 },
                tool: WireTool::Haul,
            }),
            ClientMessage::Command(WireCommand::Zone {
                from: Tile { x: 1, y: 2 },
                to: Tile { x: -3, y: 4 },
                add: false,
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
            priorities: vec![3, 0, 1],
            job: Some(WireJob {
                work: 1,
                target: Tile { x: 12, y: 13 },
            }),
            carrying: Some(WireCarry { item: 2, count: 75 }),
        }
    }

    fn server_messages() -> Vec<ServerMessage> {
        let chunk = WireChunk {
            x: 1,
            y: 2,
            terrain: vec![
                Run {
                    value: 1,
                    length: 1000,
                },
                Run {
                    value: 3,
                    length: 24,
                },
            ],
            plants: vec![
                Run {
                    value: 0,
                    length: 1023,
                },
                Run {
                    value: 1,
                    length: 1,
                },
            ],
            items: vec![WireStack {
                index: 40,
                item: 1,
                count: 75,
            }],
            marks: vec![WireMark { index: 41, mark: 2 }],
            zones: vec![
                Run {
                    value: 0,
                    length: 1000,
                },
                Run {
                    value: 1,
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
                numbered_priorities: true,
                work_progress: vec![WireProgress {
                    tile: Tile { x: 2, y: 3 },
                    done: 150,
                }],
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
                numbered_priorities: false,
                work_progress: vec![WireProgress {
                    tile: Tile { x: 2, y: 3 },
                    done: 0,
                }],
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

    /// A snapshot with 20 checkered chunks: about 60 KB plain.
    fn big_snapshot() -> ServerMessage {
        let checkered: Vec<u16> = (0..crate::CHUNK_TILES).map(|i| (i % 2) as u16).collect();
        ServerMessage::MapSnapshot(MapSnapshot {
            tick: 1,
            width: 160,
            height: 128,
            chunks: (0..20)
                .map(|i| WireChunk::new(i % 5, i / 5, &checkered, &checkered, Vec::new()))
                .collect(),
            colonists: vec![colonist()],
            numbered_priorities: false,
            work_progress: Vec::new(),
        })
    }

    #[test]
    fn messages_over_8_kb_are_compressed() {
        assert_eq!(COMPRESS_ABOVE, 8 * 1024);
        let big = big_snapshot();
        let plain = postcard::to_allocvec(&big).unwrap();
        assert!(plain.len() > COMPRESS_ABOVE);
        let bytes = encode(&big);
        assert_eq!(bytes[0], POSTCARD_ZSTD);
        assert_eq!(POSTCARD_ZSTD, 1);
        assert!(bytes.len() < plain.len() / 4, "{} bytes", bytes.len());
        assert_eq!(decode::<ServerMessage>(&bytes).unwrap(), big);
    }

    #[test]
    fn small_messages_are_not_compressed() {
        for message in server_messages() {
            assert_eq!(encode(&message)[0], POSTCARD);
        }
    }

    #[test]
    fn refuses_corrupt_compressed_messages() {
        let bytes = encode(&big_snapshot());
        let truncated = &bytes[..bytes.len() / 2];
        assert!(decode::<ServerMessage>(truncated).is_err());
        let mut garbled = bytes.clone();
        garbled[1..5].fill(0xAA);
        assert!(matches!(
            decode::<ServerMessage>(&garbled),
            Err(DecodeError::Decompress(_))
        ));
    }

    #[test]
    fn refuses_bytes_after_a_compressed_message() {
        let mut bytes = encode(&big_snapshot());
        bytes.push(0);
        assert!(matches!(
            decode::<ServerMessage>(&bytes),
            Err(DecodeError::TrailingBytes(1))
        ));
    }

    #[test]
    fn refuses_messages_that_decompress_too_large() {
        let zeros = vec![0u8; MAX_MESSAGE + 1];
        let mut bytes = vec![POSTCARD_ZSTD];
        bytes.extend(ruzstd::encoding::compress_to_vec(
            &zeros[..],
            ruzstd::encoding::CompressionLevel::Fastest,
        ));
        assert!(bytes.len() < 10_000);
        assert!(matches!(
            decode::<ServerMessage>(&bytes),
            Err(DecodeError::TooLarge)
        ));
    }
}
