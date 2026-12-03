//! The client's side of a connection.

use std::time::Duration;

use crate::DisconnectReason;
use crate::config::Config;
use crate::noise::{ClientHandshake, Keypair, PublicKey, Session};
use crate::packet::{self, KEEPALIVE, Packet};

/// The client's index for its session. A client has only one.
const INDEX: u32 = 0;

/// Where a client's connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientState {
    Connecting,
    Connected,
    Disconnected(DisconnectReason),
}

enum Phase {
    Connecting {
        handshake: Box<ClientHandshake>,
        init: Vec<u8>,
        started: Duration,
        last_sent: Duration,
    },
    Connected(Box<Link>),
    Disconnected,
}

/// An open session and its timers.
struct Link {
    session: Session,
    server_index: u32,
    last_received: Duration,
    last_sent: Duration,
}

/// A client's connection to one server.
pub struct Client {
    keys: Keypair,
    server_key: PublicKey,
    config: Config,
    state: ClientState,
    phase: Phase,
    outbox: Vec<Vec<u8>>,
}

impl Client {
    /// Starts connecting to the server whose public key is `server_key`.
    pub fn new(keys: Keypair, server_key: PublicKey, config: Config, now: Duration) -> Self {
        let mut client = Self {
            keys,
            server_key,
            config,
            state: ClientState::Connecting,
            phase: Phase::Disconnected,
            outbox: Vec::new(),
        };
        client.start_handshake(now, now);
        client
    }

    pub fn state(&self) -> &ClientState {
        &self.state
    }

    /// Starts (or restarts) the handshake and queues its first message.
    fn start_handshake(&mut self, started: Duration, now: Duration) {
        let (handshake, noise) =
            ClientHandshake::start(&self.keys, &self.server_key).expect("our own keys are valid");
        let init = packet::init(INDEX, &noise);
        self.outbox.push(init.clone());
        self.phase = Phase::Connecting {
            handshake: Box::new(handshake),
            init,
            started,
            last_sent: now,
        };
    }

    /// Handles a packet from the server.
    pub fn receive_packet(&mut self, bytes: &[u8], now: Duration) {
        let Some(packet) = Packet::parse(bytes) else {
            return;
        };
        match (&mut self.phase, packet) {
            (
                Phase::Connecting { .. },
                Packet::Response {
                    sender,
                    receiver: INDEX,
                    noise,
                },
            ) => {
                let Phase::Connecting {
                    handshake, started, ..
                } = std::mem::replace(&mut self.phase, Phase::Disconnected)
                else {
                    unreachable!()
                };
                match handshake.finish(noise) {
                    Ok(session) => {
                        let mut link = Link {
                            session,
                            server_index: sender,
                            last_received: now,
                            last_sent: now,
                        };
                        // Tells the server the handshake finished.
                        self.outbox.push(link.seal(&[KEEPALIVE], now));
                        self.phase = Phase::Connected(Box::new(link));
                        self.state = ClientState::Connected;
                    }
                    // Not a real response: someone else's, or forged.
                    // Start over, keeping the original start time.
                    Err(_) => self.start_handshake(started, now),
                }
            }
            (
                Phase::Connected(link),
                Packet::Data {
                    receiver: INDEX,
                    counter,
                    sealed,
                },
            ) => {
                let header = packet::data_header(INDEX);
                if link.session.open(&header, counter, sealed).is_ok() {
                    link.last_received = now;
                }
            }
            _ => {}
        }
    }

    /// Runs timers: handshake resends and timeout, keepalives, idle
    /// timeout.
    pub fn update(&mut self, now: Duration) {
        let config = &self.config;
        match &mut self.phase {
            Phase::Connecting {
                init,
                started,
                last_sent,
                ..
            } => {
                if now.saturating_sub(*started) >= config.handshake_timeout {
                    self.disconnect_with(DisconnectReason::HandshakeTimedOut);
                } else if now.saturating_sub(*last_sent) >= config.handshake_resend {
                    self.outbox.push(init.clone());
                    *last_sent = now;
                }
            }
            Phase::Connected(link) => {
                if now.saturating_sub(link.last_received) >= config.idle_timeout {
                    self.disconnect_with(DisconnectReason::TimedOut);
                } else if now.saturating_sub(link.last_sent) >= config.keepalive {
                    let packet = link.seal(&[KEEPALIVE], now);
                    self.outbox.push(packet);
                }
            }
            Phase::Disconnected => {}
        }
    }

    fn disconnect_with(&mut self, reason: DisconnectReason) {
        self.phase = Phase::Disconnected;
        self.state = ClientState::Disconnected(reason);
    }

    /// Takes the packets waiting to be sent to the server.
    pub fn take_packets(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.outbox)
    }
}

impl Link {
    /// Seals a payload into a data packet for the server.
    fn seal(&mut self, payload: &[u8], now: Duration) -> Vec<u8> {
        let header = packet::data_header(self.server_index);
        let (counter, sealed) = self.session.seal(&header, payload);
        self.last_sent = now;
        packet::data(self.server_index, counter, &sealed)
    }
}
