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

fn move_line() -> ClientMessage {
    ClientMessage::Command(WireCommand::MoveLine {
        colonists: vec![2, 300],
        from: Tile { x: -1, y: 64 },
        to: Tile { x: 3, y: 64 },
    })
}

fn mark() -> ClientMessage {
    ClientMessage::Command(WireCommand::Mark {
        from: Tile { x: 1, y: 2 },
        to: Tile { x: 3, y: 4 },
        tool: WireTool::Chop,
    })
}

fn set_priority() -> ClientMessage {
    ClientMessage::Command(WireCommand::SetPriority {
        colonist: 2,
        work: 1,
        priority: 4,
    })
}

fn zone() -> ClientMessage {
    ClientMessage::Command(WireCommand::Zone {
        from: Tile { x: 1, y: 2 },
        to: Tile { x: 3, y: 4 },
        add: true,
    })
}

fn haul() -> ClientMessage {
    ClientMessage::Command(WireCommand::Mark {
        from: Tile { x: 1, y: 2 },
        to: Tile { x: 3, y: 4 },
        tool: WireTool::Haul,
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
            terrain: vec![
                Run {
                    value: 2,
                    length: 1000,
                },
                Run {
                    value: 0,
                    length: 24,
                },
            ],
            plants: vec![Run {
                value: 0,
                length: 1024,
            }],
            items: vec![WireStack {
                index: 33,
                item: 1,
                count: 75,
            }],
            marks: vec![WireMark { index: 34, mark: 1 }],
            zones: vec![Run {
                value: 1,
                length: 1024,
            }],
        }],
        colonists: vec![WireColonist {
            id: 0,
            name: "Ash".to_owned(),
            tile: Tile { x: 3, y: 4 },
            path: vec![Tile { x: 4, y: 4 }],
            progress: 0,
            step_need: 1000,
            searching: false,
            priorities: vec![3, 3, 0],
            job: Some(WireJob {
                work: 1,
                target: Tile { x: 5, y: 4 },
            }),
            carrying: Some(WireCarry { item: 1, count: 30 }),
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
        numbered_priorities: true,
        work_progress: vec![WireProgress {
            tile: Tile { x: 5, y: 4 },
            done: 200,
        }],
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
    assert_eq!(PROTOCOL_VERSION, 2);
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
fn move_line_never_changes() {
    check(move_line(), &[0, 1, 2, 2, 2, 172, 2, 1, 128, 1, 6, 128, 1]);
}

#[test]
fn work_commands_never_change() {
    check(mark(), &[0, 1, 3, 2, 4, 6, 8, 1]);
    check(set_priority(), &[0, 1, 4, 2, 1, 4]);
    check(zone(), &[0, 1, 6, 2, 4, 6, 8, 1]);
    check(haul(), &[0, 1, 3, 2, 4, 6, 8, 3]);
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
            0, 3, 232, 7, 1, 1, 0, 2, 2, 232, 7, 0, 24, 1, 0, 128, 8, 1, 33, 1, 75, 1, 34, 1, 1, 1,
            128, 8, 1, 0, 3, 65, 115, 104, 6, 8, 1, 8, 8, 0, 232, 7, 0, 3, 3, 3, 0, 1, 1, 10, 8, 1,
            1, 30, 1, 1, 20, 20, 5, 160, 156, 1, 200, 205, 8, 1, 1, 7, 1, 1, 10, 8, 200, 1,
        ],
    );
}

#[test]
fn ticket_layout_never_changes() {
    use ed25519_dalek::{Signer, SigningKey};
    let body = TicketBody {
        account_id: 5,
        username: "Ash".to_owned(),
        client_key: [1; 32],
        world_key: [2; 32],
        issued_at: 300,
        expires_at: 600,
    };
    let key = SigningKey::from_bytes(&[3; 32]);
    let ticket = ticket_bytes(&body, |bytes| key.sign(bytes).to_bytes());
    let mut recorded = vec![1, 10, 3, 65, 115, 104];
    recorded.extend([1; 32]);
    recorded.extend([2; 32]);
    recorded.extend([172, 2, 216, 4]);
    let signed_len = recorded.len();
    assert_eq!(ticket[..signed_len], recorded[..]);
    assert_eq!(
        ticket[signed_len..],
        [
            14, 144, 222, 85, 197, 214, 192, 41, 27, 237, 250, 39, 136, 224, 181, 89, 123, 175,
            233, 125, 223, 204, 138, 182, 64, 233, 197, 129, 67, 78, 62, 189, 34, 229, 231, 81,
            109, 99, 93, 211, 193, 60, 92, 180, 21, 108, 203, 246, 62, 202, 26, 42, 53, 57, 14,
            132, 17, 162, 83, 147, 3, 22, 83, 7,
        ]
    );
}

#[test]
fn log_in_never_changes() {
    check(
        AccountRequest::LogIn {
            protocol_version: 1,
            username: "Ash".to_owned(),
            password: "pw".to_owned(),
        },
        &[0, 1, 1, 3, 65, 115, 104, 2, 112, 119],
    );
}

#[test]
fn ticket_request_never_changes() {
    let mut recorded = vec![0, 4];
    recorded.extend([2; 32]);
    check(AccountRequest::Ticket { world_key: [2; 32] }, &recorded);
}

#[test]
fn account_replies_never_change() {
    check(
        AccountReply::LoggedIn {
            account_id: 5,
            username: "Ash".to_owned(),
        },
        &[0, 1, 10, 3, 65, 115, 104],
    );
    check(
        AccountReply::Refused(AccountRefusal::Locked { until: 1000 }),
        &[0, 4, 5, 208, 15],
    );
    check(
        AccountReply::Refused(AccountRefusal::BadUsername(
            UsernameProblem::InvalidCharacter('/'),
        )),
        &[0, 4, 1, 2, 1, 47],
    );
}
