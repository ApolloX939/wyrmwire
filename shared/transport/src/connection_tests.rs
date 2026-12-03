//! Client and server cores talking through a hand-driven network.

use std::net::SocketAddr;
use std::time::Duration;

use crate::DisconnectReason;
use crate::client::{Client, ClientState};
use crate::config::Config;
use crate::noise::Keypair;
use crate::packet::MAX_PACKET;
use crate::server::{ClientId, Server, ServerEvent};

fn addr(n: u8) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, n], 4000))
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A server and one client at `addr(1)`, at time zero, not yet connected.
struct Net {
    server: Server,
    server_keys: Keypair,
    client: Client,
    client_keys: Keypair,
}

impl Net {
    fn new() -> Self {
        let server_keys = Keypair::generate();
        let client_keys = Keypair::generate();
        Self {
            server: Server::new(server_keys.clone(), Config::default()),
            client: Client::new(
                client_keys.clone(),
                server_keys.public,
                Config::default(),
                ms(0),
            ),
            server_keys,
            client_keys,
        }
    }

    /// Delivers everything each side has to send, until both are quiet.
    fn deliver(&mut self, now: Duration) {
        loop {
            let up = self.client.take_packets();
            let down = self.server.take_packets();
            if up.is_empty() && down.is_empty() {
                break;
            }
            for packet in up {
                self.server.receive_packet(addr(1), &packet, now);
            }
            for (to, packet) in down {
                assert_eq!(to, addr(1));
                self.client.receive_packet(&packet, now);
            }
        }
    }

    /// Updates both sides and delivers packets every `step` until `until`.
    fn run(&mut self, from: Duration, until: Duration, step: Duration) {
        let mut now = from;
        while now <= until {
            self.client.update(now);
            self.server.update(now);
            self.deliver(now);
            now += step;
        }
    }

    fn events(&mut self) -> Vec<ServerEvent> {
        std::iter::from_fn(|| self.server.next_event()).collect()
    }
}

#[test]
fn a_client_connects() {
    let mut net = Net::new();
    assert_eq!(*net.client.state(), ClientState::Connecting);
    net.deliver(ms(0));
    assert_eq!(*net.client.state(), ClientState::Connected);
    let events = net.events();
    assert_eq!(events.len(), 1);
    let ServerEvent::Connected {
        key, addr: from, ..
    } = &events[0]
    else {
        panic!("{events:?}");
    };
    assert_eq!(*key, net.client_keys.public);
    assert_eq!(*from, addr(1));
    assert_eq!(net.server.connected(), 1);
    assert_eq!(net.server.half_open(), 0);
}

#[test]
fn the_handshake_is_resent_until_answered() {
    let mut net = Net::new();
    let first = net.client.take_packets();
    assert_eq!(first.len(), 1);
    net.client.update(ms(400));
    assert!(net.client.take_packets().is_empty());
    net.client.update(ms(500));
    let again = net.client.take_packets();
    assert_eq!(again, first);
    // The server answers both copies with the same response and keeps
    // one half-open session.
    net.server.receive_packet(addr(1), &first[0], ms(500));
    net.server.receive_packet(addr(1), &again[0], ms(510));
    let responses = net.server.take_packets();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0], responses[1]);
    assert_eq!(net.server.half_open(), 1);
}

#[test]
fn a_client_with_the_wrong_server_key_gives_up() {
    let mut net = Net::new();
    net.client = Client::new(
        net.client_keys.clone(),
        Keypair::generate().public,
        Config::default(),
        ms(0),
    );
    net.run(ms(0), ms(4_900), ms(100));
    assert_eq!(*net.client.state(), ClientState::Connecting);
    net.run(ms(5_000), ms(5_000), ms(100));
    assert_eq!(
        *net.client.state(),
        ClientState::Disconnected(DisconnectReason::HandshakeTimedOut)
    );
    assert_eq!(net.server.connected() + net.server.half_open(), 0);
    assert!(net.events().is_empty());
}

#[test]
fn keepalives_hold_an_idle_connection_open() {
    let mut net = Net::new();
    net.run(ms(0), ms(30_000), ms(100));
    assert_eq!(*net.client.state(), ClientState::Connected);
    assert_eq!(net.server.connected(), 1);
}

#[test]
fn keepalives_go_out_after_a_second_of_silence() {
    let mut net = Net::new();
    net.deliver(ms(0));
    net.client.update(ms(900));
    assert!(net.client.take_packets().is_empty());
    net.client.update(ms(1_000));
    assert_eq!(net.client.take_packets().len(), 1);
}

#[test]
fn a_silent_server_times_out() {
    let mut net = Net::new();
    net.deliver(ms(0));
    net.client.update(ms(9_900));
    assert_eq!(*net.client.state(), ClientState::Connected);
    net.client.update(ms(10_000));
    assert_eq!(
        *net.client.state(),
        ClientState::Disconnected(DisconnectReason::TimedOut)
    );
}

#[test]
fn a_silent_client_times_out() {
    let mut net = Net::new();
    net.deliver(ms(0));
    let ServerEvent::Connected { client, .. } = net.events()[0] else {
        panic!()
    };
    net.server.update(ms(9_900));
    assert!(net.events().is_empty());
    net.server.update(ms(10_000));
    assert_eq!(
        net.events(),
        [ServerEvent::Disconnected {
            client,
            reason: DisconnectReason::TimedOut
        }]
    );
    assert_eq!(net.server.connected(), 0);
}

#[test]
fn half_open_sessions_expire() {
    let mut net = Net::new();
    let init = net.client.take_packets();
    net.server.receive_packet(addr(1), &init[0], ms(0));
    assert_eq!(net.server.half_open(), 1);
    net.server.update(ms(4_900));
    assert_eq!(net.server.half_open(), 1);
    net.server.update(ms(5_000));
    assert_eq!(net.server.half_open(), 0);
}

/// A fresh handshake init from a new client.
fn new_init(server: &Keypair) -> Vec<u8> {
    let mut client = Client::new(Keypair::generate(), server.public, Config::default(), ms(0));
    client.take_packets().remove(0)
}

#[test]
fn handshakes_are_rate_limited_per_address() {
    let mut net = Net::new();
    for i in 0..6 {
        net.server
            .receive_packet(addr(2), &new_init(&net.server_keys), ms(i * 100));
    }
    assert_eq!(net.server.take_packets().len(), 5);
    // Other addresses aren't affected.
    net.server
        .receive_packet(addr(3), &new_init(&net.server_keys), ms(600));
    assert_eq!(net.server.take_packets().len(), 1);
    // A second later, the address may try again.
    net.server.update(ms(1_000));
    net.server
        .receive_packet(addr(2), &new_init(&net.server_keys), ms(1_000));
    assert_eq!(net.server.take_packets().len(), 1);
}

#[test]
fn half_open_sessions_are_capped() {
    let server_keys = Keypair::generate();
    let config = Config {
        max_half_open: 3,
        ..Config::default()
    };
    let mut server = Server::new(server_keys.clone(), config);
    for i in 0..5 {
        server.receive_packet(addr(10 + i), &new_init(&server_keys), ms(0));
    }
    assert_eq!(server.take_packets().len(), 3);
    assert_eq!(server.half_open(), 3);
}

#[test]
fn garbage_is_ignored() {
    let mut net = Net::new();
    for junk in [&[][..], &[1, 2, 3], &[3; 40], &[2; 57], &[1; 101]] {
        net.server.receive_packet(addr(1), junk, ms(0));
        net.client.receive_packet(junk, ms(0));
    }
    assert!(net.server.take_packets().is_empty());
    assert_eq!(net.server.half_open(), 0);
    net.deliver(ms(0));
    assert_eq!(*net.client.state(), ClientState::Connected);
}

#[test]
fn a_connected_client_may_change_address() {
    let mut net = Net::new();
    net.deliver(ms(0));
    net.events();
    net.client.update(ms(1_000));
    for packet in net.client.take_packets() {
        net.server.receive_packet(addr(7), &packet, ms(1_000));
    }
    net.server.update(ms(2_000));
    let down = net.server.take_packets();
    assert!(!down.is_empty());
    assert!(down.iter().all(|(to, _)| *to == addr(7)));
}

impl Net {
    /// A connected pair at time zero, with the client's id on the server.
    fn connected() -> (Self, ClientId) {
        let mut net = Self::new();
        net.deliver(ms(0));
        let ServerEvent::Connected { client, .. } = net.events()[0] else {
            panic!()
        };
        (net, client)
    }

    fn server_inbox(&mut self, client: ClientId) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| self.server.receive_message(client))
            .map(|m| m.to_vec())
            .collect()
    }

    fn client_inbox(&mut self) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| self.client.receive_message())
            .map(|m| m.to_vec())
            .collect()
    }
}

#[test]
fn messages_go_both_ways() {
    let (mut net, client) = Net::connected();
    net.client.send(b"hello server".to_vec());
    net.server.send(client, b"hello client".to_vec());
    net.run(ms(50), ms(100), ms(50));
    assert_eq!(net.server_inbox(client), [b"hello server".to_vec()]);
    assert_eq!(net.client_inbox(), [b"hello client".to_vec()]);
}

#[test]
fn many_messages_arrive_in_order() {
    let (mut net, client) = Net::connected();
    let messages: Vec<Vec<u8>> = (0..200u32).map(|i| i.to_le_bytes().to_vec()).collect();
    for message in &messages {
        net.client.send(message.clone());
        net.server.send(client, message.clone());
    }
    net.run(ms(50), ms(500), ms(50));
    assert_eq!(net.server_inbox(client), messages);
    assert_eq!(net.client_inbox(), messages);
}

#[test]
fn big_messages_arrive_whole() {
    let (mut net, client) = Net::connected();
    let big: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    net.server.send(client, big.clone());
    net.run(ms(50), ms(1_000), ms(50));
    assert_eq!(net.client_inbox(), [big]);
}

#[test]
fn every_packet_fits_in_the_smallest_ipv6_mtu() {
    let (mut net, client) = Net::connected();
    net.server.send(client, vec![7; 100_000]);
    let mut now = ms(50);
    for _ in 0..20 {
        net.client.update(now);
        net.server.update(now);
        let up = net.client.take_packets();
        let down = net.server.take_packets();
        for packet in &up {
            assert!(packet.len() <= MAX_PACKET, "{}", packet.len());
            net.server.receive_packet(addr(1), packet, now);
        }
        for (_, packet) in &down {
            assert!(packet.len() <= MAX_PACKET, "{}", packet.len());
            net.client.receive_packet(packet, now);
        }
        now += ms(50);
    }
    assert_eq!(MAX_PACKET, 1_280);
}

#[test]
fn messages_sent_while_connecting_are_delivered() {
    let mut net = Net::new();
    net.client.send(b"early".to_vec());
    net.run(ms(0), ms(200), ms(50));
    let ServerEvent::Connected { client, .. } = net.events()[0] else {
        panic!()
    };
    assert_eq!(net.server_inbox(client), [b"early".to_vec()]);
}

#[test]
fn a_client_can_disconnect() {
    let (mut net, client) = Net::connected();
    net.client.disconnect();
    assert_eq!(
        *net.client.state(),
        ClientState::Disconnected(DisconnectReason::Closed)
    );
    net.deliver(ms(10));
    assert_eq!(
        net.events(),
        [ServerEvent::Disconnected {
            client,
            reason: DisconnectReason::ClosedByPeer
        }]
    );
    assert_eq!(net.server.connected(), 0);
}

#[test]
fn a_server_can_disconnect_a_client() {
    let (mut net, client) = Net::connected();
    net.server.disconnect(client);
    assert_eq!(
        net.events(),
        [ServerEvent::Disconnected {
            client,
            reason: DisconnectReason::Closed
        }]
    );
    net.deliver(ms(10));
    assert_eq!(
        *net.client.state(),
        ClientState::Disconnected(DisconnectReason::ClosedByPeer)
    );
    assert_eq!(net.server.connected(), 0);
}

#[test]
fn a_disconnected_client_sends_nothing_more() {
    let (mut net, _) = Net::connected();
    net.client.disconnect();
    net.client.take_packets();
    net.client.send(b"late".to_vec());
    net.client.update(ms(5_000));
    assert!(net.client.take_packets().is_empty());
}

#[test]
fn unknown_clients_have_no_messages() {
    let (mut net, _) = Net::connected();
    assert!(net.server.receive_message(ClientId(999)).is_none());
    net.server.send(ClientId(999), b"nobody".to_vec());
    net.server.disconnect(ClientId(999));
    assert!(net.events().is_empty());
}
