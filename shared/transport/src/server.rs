//! The server's side of connections.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use renet::{Bytes, RenetServer};

use crate::config::Config;
use crate::noise::{Keypair, PublicKey, Session, accept};
use crate::packet::{self, DISCONNECT, KEEPALIVE, Packet, RENET};
use crate::{CHANNEL, DISCONNECT_COPIES, DisconnectReason, renet_config};

/// A connected client, as the server names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u32);

/// Something that happened to a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEvent {
    /// A client finished its handshake. `key` is its proven static key.
    Connected {
        client: ClientId,
        key: PublicKey,
        addr: SocketAddr,
    },
    Disconnected {
        client: ClientId,
        reason: DisconnectReason,
    },
}

/// A handshake that was answered, waiting for the client's first data
/// packet.
struct HalfOpen {
    addr: SocketAddr,
    client_index: u32,
    init: Vec<u8>,
    response: Vec<u8>,
    session: Session,
    key: PublicKey,
    started: Duration,
}

/// A connected client.
struct Connection {
    addr: SocketAddr,
    client_index: u32,
    session: Session,
    last_received: Duration,
    last_sent: Duration,
}

/// Handshake attempts from one IP address in the current second.
struct Attempts {
    since: Duration,
    count: u32,
}

/// A server's connections.
pub struct Server {
    keys: Keypair,
    config: Config,
    next_index: u32,
    half_open: BTreeMap<u32, HalfOpen>,
    connections: BTreeMap<u32, Connection>,
    attempts: HashMap<IpAddr, Attempts>,
    renet: RenetServer,
    last_update: Option<Duration>,
    outbox: Vec<(SocketAddr, Vec<u8>)>,
    events: VecDeque<ServerEvent>,
}

impl Server {
    pub fn new(keys: Keypair, config: Config) -> Self {
        Self {
            keys,
            config,
            next_index: 1,
            half_open: BTreeMap::new(),
            connections: BTreeMap::new(),
            attempts: HashMap::new(),
            renet: RenetServer::new(renet_config()),
            last_update: None,
            outbox: Vec::new(),
            events: VecDeque::new(),
        }
    }

    /// Connected clients.
    pub fn connected(&self) -> usize {
        self.connections.len()
    }

    /// Answered handshakes still waiting for the client's first packet.
    pub fn half_open(&self) -> usize {
        self.half_open.len()
    }

    /// Handles a packet from `from`.
    pub fn receive_packet(&mut self, from: SocketAddr, bytes: &[u8], now: Duration) {
        match Packet::parse(bytes) {
            Some(Packet::Init { sender, noise }) => {
                self.receive_init(from, sender, noise, bytes, now)
            }
            Some(Packet::Data {
                receiver,
                counter,
                sealed,
            }) => self.receive_data(from, receiver, counter, sealed, now),
            _ => {}
        }
    }

    fn receive_init(
        &mut self,
        from: SocketAddr,
        sender: u32,
        noise: &[u8],
        bytes: &[u8],
        now: Duration,
    ) {
        // A resent handshake gets the same answer, without new work.
        if let Some(open) = self
            .half_open
            .values()
            .find(|h| h.addr == from && h.client_index == sender && h.init == bytes)
        {
            self.outbox.push((from, open.response.clone()));
            return;
        }
        if !self.allow_attempt(from.ip(), now) || self.half_open.len() >= self.config.max_half_open
        {
            return;
        }
        let Ok(accepted) = accept(&self.keys, noise) else {
            return;
        };
        let index = self.new_index();
        let response = packet::response(index, sender, &accepted.response);
        self.outbox.push((from, response.clone()));
        self.half_open.insert(
            index,
            HalfOpen {
                addr: from,
                client_index: sender,
                init: bytes.to_vec(),
                response,
                session: accepted.session,
                key: accepted.client_key,
                started: now,
            },
        );
    }

    /// Counts a handshake attempt from `ip`; false if it's over the limit.
    fn allow_attempt(&mut self, ip: IpAddr, now: Duration) -> bool {
        let attempts = self.attempts.entry(ip).or_insert(Attempts {
            since: now,
            count: 0,
        });
        if now.saturating_sub(attempts.since) >= Duration::from_secs(1) {
            *attempts = Attempts {
                since: now,
                count: 0,
            };
        }
        if attempts.count >= self.config.handshakes_per_second {
            return false;
        }
        attempts.count += 1;
        true
    }

    /// An index no session is using.
    fn new_index(&mut self) -> u32 {
        loop {
            let index = self.next_index;
            self.next_index = self.next_index.wrapping_add(1).max(1);
            if !self.half_open.contains_key(&index) && !self.connections.contains_key(&index) {
                return index;
            }
        }
    }

    fn receive_data(
        &mut self,
        from: SocketAddr,
        receiver: u32,
        counter: u64,
        sealed: &[u8],
        now: Duration,
    ) {
        let header = packet::data_header(receiver);
        if let Some(connection) = self.connections.get_mut(&receiver) {
            let Ok(payload) = connection.session.open(&header, counter, sealed) else {
                return;
            };
            connection.last_received = now;
            // Follow the client if its address changed (NAT rebinding).
            connection.addr = from;
            self.handle_payload(receiver, &payload);
            return;
        }
        let Some(open) = self.half_open.get_mut(&receiver) else {
            return;
        };
        let Ok(payload) = open.session.open(&header, counter, sealed) else {
            return;
        };
        let open = self.half_open.remove(&receiver).expect("just found");
        self.connections.insert(
            receiver,
            Connection {
                addr: from,
                client_index: open.client_index,
                session: open.session,
                last_received: now,
                last_sent: now,
            },
        );
        self.renet.add_connection(renet_id(receiver));
        self.events.push_back(ServerEvent::Connected {
            client: ClientId(receiver),
            key: open.key,
            addr: from,
        });
        self.handle_payload(receiver, &payload);
    }

    fn handle_payload(&mut self, index: u32, payload: &[u8]) {
        match payload.split_first() {
            Some((&RENET, body)) => {
                // Can't fail: the connection was just found.
                let _ = self.renet.process_packet_from(body, renet_id(index));
            }
            Some((&DISCONNECT, _)) => self.drop_connection(index, DisconnectReason::ClosedByPeer),
            _ => {}
        }
    }

    /// Forgets a connection and reports why.
    fn drop_connection(&mut self, index: u32, reason: DisconnectReason) {
        if self.connections.remove(&index).is_some() {
            self.renet.remove_connection(renet_id(index));
            self.events.push_back(ServerEvent::Disconnected {
                client: ClientId(index),
                reason,
            });
        }
    }

    /// Queues a message for a client. Dropped if it isn't connected.
    pub fn send(&mut self, client: ClientId, message: impl Into<Bytes>) {
        if self.connections.contains_key(&client.0) {
            self.renet
                .send_message(renet_id(client.0), CHANNEL, message);
        }
    }

    /// The next message from a client, in the order they were sent.
    pub fn receive_message(&mut self, client: ClientId) -> Option<Bytes> {
        if !self.connections.contains_key(&client.0) {
            return None;
        }
        self.renet.receive_message(renet_id(client.0), CHANNEL)
    }

    /// Closes a client's connection, telling the client.
    pub fn disconnect(&mut self, client: ClientId) {
        let Some(connection) = self.connections.get_mut(&client.0) else {
            return;
        };
        // The connection is dropped right after, so its send time no
        // longer matters.
        let at = connection.last_sent;
        for _ in 0..DISCONNECT_COPIES {
            let packet = connection.seal(&[DISCONNECT], at);
            self.outbox.push((connection.addr, packet));
        }
        self.drop_connection(client.0, DisconnectReason::Closed);
    }

    /// Runs timers: half-open expiry, keepalives, idle timeouts.
    pub fn update(&mut self, now: Duration) {
        let since = now.saturating_sub(self.last_update.unwrap_or(now));
        self.last_update = Some(now);
        self.renet.update(since);
        while let Some(event) = self.renet.get_event() {
            if let renet::ServerEvent::ClientDisconnected { client_id, reason } = event {
                let reason = DisconnectReason::Channel(format!("{reason:?}"));
                self.drop_connection(client_id as u32, reason);
            }
        }
        let config = &self.config;
        self.half_open
            .retain(|_, open| now.saturating_sub(open.started) < config.handshake_timeout);
        self.attempts
            .retain(|_, attempts| now.saturating_sub(attempts.since) < Duration::from_secs(1));
        let mut timed_out = Vec::new();
        for (&index, connection) in &mut self.connections {
            if now.saturating_sub(connection.last_received) >= config.idle_timeout {
                timed_out.push(index);
                continue;
            }
            let bodies = self
                .renet
                .get_packets_to_send(renet_id(index))
                .unwrap_or_default();
            for body in bodies {
                let packet = connection.seal(&[&[RENET], &body[..]].concat(), now);
                self.outbox.push((connection.addr, packet));
            }
            if now.saturating_sub(connection.last_sent) >= config.keepalive {
                let packet = connection.seal(&[KEEPALIVE], now);
                self.outbox.push((connection.addr, packet));
            }
        }
        for index in timed_out {
            self.drop_connection(index, DisconnectReason::TimedOut);
        }
    }

    /// The next connection event, oldest first.
    pub fn next_event(&mut self) -> Option<ServerEvent> {
        self.events.pop_front()
    }

    /// Takes the packets waiting to be sent, with their addresses.
    pub fn take_packets(&mut self) -> Vec<(SocketAddr, Vec<u8>)> {
        std::mem::take(&mut self.outbox)
    }
}

/// renet's name for a connection.
fn renet_id(index: u32) -> renet::ClientId {
    u64::from(index)
}

impl Connection {
    /// Seals a payload into a data packet for the client.
    fn seal(&mut self, payload: &[u8], now: Duration) -> Vec<u8> {
        let header = packet::data_header(self.client_index);
        let (counter, sealed) = self.session.seal(&header, payload);
        self.last_sent = now;
        packet::data(self.client_index, counter, &sealed)
    }
}
