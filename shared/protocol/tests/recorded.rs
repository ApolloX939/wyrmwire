//! The bytes of a few messages, recorded once. A failure means the wire
//! format changed: if that was on purpose, raise PROTOCOL_VERSION and
//! record the new bytes.

use wyrmwire_protocol::*;

fn hello() -> ClientMessage {
    ClientMessage::Hello(Hello {
        protocol_version: 1,
        ticket: vec![0xAB, 0xCD],
    })
}

fn move_to() -> ClientMessage {
    ClientMessage::Command(WireCommand::MoveTo {
        colonist: 300,
        target: Tile { x: -1, y: 64 },
    })
}

fn rejected() -> ServerMessage {
    ServerMessage::Rejected(RejectReason::VersionMismatch { server: 2 })
}

fn tick_update() -> ServerMessage {
    ServerMessage::TickUpdate(TickUpdate {
        tick: 1000,
        chunks: vec![WireChunk {
            x: 1,
            y: 0,
            runs: vec![
                Run {
                    terrain: 2,
                    length: 1000,
                },
                Run {
                    terrain: 0,
                    length: 24,
                },
            ],
        }],
        colonists: vec![WireColonist {
            id: 0,
            name: "Ash".to_owned(),
            tile: Tile { x: 3, y: 4 },
            path: vec![Tile { x: 4, y: 4 }],
            progress: 0,
            step_need: 1000,
            searching: false,
        }],
        motion: vec![WireMotion {
            id: 1,
            tile: Tile { x: 10, y: 10 },
            path_left: 5,
            progress: 20_000,
            step_need: 141_000,
            searching: true,
        }],
        removed_colonists: vec![7],
    })
}

/// Checks that the message encodes to the recorded bytes and back.
fn check<T>(message: T, recorded: &[u8])
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(encode(&message), recorded);
    assert_eq!(decode::<T>(recorded).unwrap(), message);
}

#[test]
fn the_protocol_version_matches_the_recordings() {
    assert_eq!(PROTOCOL_VERSION, 1);
}

#[test]
fn hello_never_changes() {
    check(hello(), &[0, 0, 1, 2, 171, 205]);
}

#[test]
fn move_to_never_changes() {
    check(move_to(), &[0, 1, 1, 172, 2, 1, 128, 1]);
}

#[test]
fn rejected_never_changes() {
    check(rejected(), &[0, 1, 0, 2]);
}

#[test]
fn tick_update_never_changes() {
    check(
        tick_update(),
        &[
            0, 3, 232, 7, 1, 1, 0, 2, 2, 232, 7, 0, 24, 1, 0, 3, 65, 115, 104, 6, 8, 1, 8, 8, 0,
            232, 7, 0, 1, 1, 20, 20, 5, 160, 156, 1, 200, 205, 8, 1, 1, 7,
        ],
    );
}
