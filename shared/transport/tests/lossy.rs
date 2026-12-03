//! Client and server over a simulated bad network: packets are dropped,
//! duplicated, delayed, and so reordered. Each test runs many seeds.

use std::net::SocketAddr;
use std::time::Duration;

use wyrmwire_transport::{
    Client, ClientId, ClientState, Config, DisconnectReason, Keypair, Server, ServerEvent,
};

const STEP: Duration = Duration::from_millis(10);
const SEEDS: u64 = 20;

/// SplitMix64: small, seedable random numbers for the simulation.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn percent(&mut self, chance: u64) -> bool {
        self.next() % 100 < chance
    }

    fn millis(&mut self, low: u64, high: u64) -> Duration {
        Duration::from_millis(low + self.next() % (high - low + 1))
    }
}

/// How bad the network is.
#[derive(Clone, Copy)]
struct Conditions {
    loss: u64,
    duplicate: u64,
    min_delay: u64,
    max_delay: u64,
}

const BAD: Conditions = Conditions {
    loss: 10,
    duplicate: 5,
    min_delay: 10,
    max_delay: 150,
};

const TERRIBLE: Conditions = Conditions {
    loss: 30,
    duplicate: 10,
    min_delay: 20,
    max_delay: 400,
};

#[derive(Clone, Copy)]
enum To {
    Server,
    Client,
}

struct InFlight {
    at: Duration,
    to: To,
    bytes: Vec<u8>,
}

struct Sim {
    rng: Rng,
    conditions: Conditions,
    /// While true, every packet is lost.
    outage: bool,
    now: Duration,
    flight: Vec<InFlight>,
    client: Client,
    server: Server,
    client_id: Option<ClientId>,
    events: Vec<ServerEvent>,
}

fn client_addr() -> SocketAddr {
    SocketAddr::from(([192, 168, 1, 20], 50_000))
}

impl Sim {
    fn new(seed: u64, conditions: Conditions) -> Self {
        let server_keys = Keypair::generate();
        Self {
            rng: Rng(seed),
            conditions,
            outage: false,
            now: Duration::ZERO,
            flight: Vec::new(),
            client: Client::new(
                Keypair::generate(),
                server_keys.public,
                Config::default(),
                Duration::ZERO,
            ),
            server: Server::new(server_keys, Config::default()),
            client_id: None,
            events: Vec::new(),
        }
    }

    fn send(&mut self, to: To, bytes: Vec<u8>) {
        if self.outage || self.rng.percent(self.conditions.loss) {
            return;
        }
        let copies = if self.rng.percent(self.conditions.duplicate) {
            2
        } else {
            1
        };
        for _ in 0..copies {
            let at = self.now
                + self
                    .rng
                    .millis(self.conditions.min_delay, self.conditions.max_delay);
            self.flight.push(InFlight {
                at,
                to,
                bytes: bytes.clone(),
            });
        }
    }

    /// Advances one step: delivers due packets, updates both sides, and
    /// sends what they produce.
    fn step(&mut self) {
        self.now += STEP;
        let now = self.now;
        let (due, later): (Vec<_>, Vec<_>) = self.flight.drain(..).partition(|p| p.at <= now);
        self.flight = later;
        for packet in due {
            match packet.to {
                To::Server => self
                    .server
                    .receive_packet(client_addr(), &packet.bytes, now),
                To::Client => self.client.receive_packet(&packet.bytes, now),
            }
        }
        self.client.update(now);
        self.server.update(now);
        for bytes in self.client.take_packets() {
            self.send(To::Server, bytes);
        }
        for (_, bytes) in self.server.take_packets() {
            self.send(To::Client, bytes);
        }
        while let Some(event) = self.server.next_event() {
            if let ServerEvent::Connected { client, .. } = event {
                self.client_id = Some(client);
            }
            self.events.push(event);
        }
    }

    fn run_for(&mut self, time: Duration) {
        let end = self.now + time;
        while self.now < end {
            self.step();
        }
    }

    fn run_until(&mut self, limit: Duration, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let end = self.now + limit;
        while self.now < end {
            self.step();
            if done(self) {
                return true;
            }
        }
        false
    }

    fn connect(&mut self) {
        let connected = self.run_until(Duration::from_secs(5), |sim| {
            sim.client_id.is_some() && *sim.client.state() == ClientState::Connected
        });
        assert!(connected, "didn't connect: {:?}", self.client.state());
    }

    fn id(&self) -> ClientId {
        self.client_id.expect("connected")
    }
}

fn numbered(count: u32) -> Vec<Vec<u8>> {
    (0..count).map(|i| i.to_le_bytes().to_vec()).collect()
}

#[test]
fn connects_over_a_bad_network() {
    for seed in 0..SEEDS {
        Sim::new(seed, BAD).connect();
    }
}

#[test]
fn connects_over_a_terrible_network() {
    let connected = (0..SEEDS)
        .filter(|&seed| {
            let mut sim = Sim::new(seed, TERRIBLE);
            sim.run_until(Duration::from_secs(5), |sim| {
                *sim.client.state() == ClientState::Connected
            })
        })
        .count();
    // Each try needs an init and a response through 30% loss; nearly every
    // seed gets one through in 10 tries.
    assert!(connected >= SEEDS as usize - 1, "{connected} of {SEEDS}");
}

#[test]
fn messages_arrive_complete_and_in_order() {
    for seed in 0..SEEDS {
        for conditions in [BAD, TERRIBLE] {
            let mut sim = Sim::new(seed, conditions);
            sim.connect();
            let id = sim.id();
            let messages = numbered(500);
            for message in &messages {
                sim.client.send(message.clone());
                sim.server.send(id, message.clone());
            }
            let (mut up, mut down) = (Vec::new(), Vec::new());
            let done = sim.run_until(Duration::from_secs(20), |sim| {
                up.extend(
                    std::iter::from_fn(|| sim.server.receive_message(id)).map(|m| m.to_vec()),
                );
                down.extend(
                    std::iter::from_fn(|| sim.client.receive_message()).map(|m| m.to_vec()),
                );
                up.len() == messages.len() && down.len() == messages.len()
            });
            assert!(done, "seed {seed}: {} up, {} down", up.len(), down.len());
            assert_eq!(up, messages, "seed {seed}");
            assert_eq!(down, messages, "seed {seed}");
        }
    }
}

#[test]
fn big_messages_arrive_whole() {
    for seed in 0..SEEDS {
        let mut sim = Sim::new(seed, BAD);
        sim.connect();
        let id = sim.id();
        let big: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 256) as u8).collect();
        sim.server.send(id, big.clone());
        let mut got = None;
        let done = sim.run_until(Duration::from_secs(20), |sim| {
            got = sim.client.receive_message();
            got.is_some()
        });
        assert!(done, "seed {seed}");
        assert_eq!(got.unwrap().to_vec(), big, "seed {seed}");
    }
}

#[test]
fn a_short_outage_loses_nothing() {
    for seed in 0..SEEDS {
        let mut sim = Sim::new(seed, BAD);
        sim.connect();
        let id = sim.id();
        sim.outage = true;
        let messages = numbered(50);
        for message in &messages {
            sim.server.send(id, message.clone());
        }
        sim.run_for(Duration::from_secs(5));
        sim.outage = false;
        let mut down = Vec::new();
        let done = sim.run_until(Duration::from_secs(10), |sim| {
            down.extend(std::iter::from_fn(|| sim.client.receive_message()).map(|m| m.to_vec()));
            down.len() == messages.len()
        });
        assert!(done, "seed {seed}: {} arrived", down.len());
        assert_eq!(down, messages);
        assert_eq!(*sim.client.state(), ClientState::Connected);
    }
}

#[test]
fn a_long_outage_times_out_both_sides() {
    let mut sim = Sim::new(1, BAD);
    sim.connect();
    let id = sim.id();
    sim.outage = true;
    sim.run_for(Duration::from_secs(11));
    assert_eq!(
        *sim.client.state(),
        ClientState::Disconnected(DisconnectReason::TimedOut)
    );
    assert!(sim.events.contains(&ServerEvent::Disconnected {
        client: id,
        reason: DisconnectReason::TimedOut
    }));
}

#[test]
fn a_disconnect_reaches_the_server_despite_loss() {
    let heard = (0..SEEDS)
        .filter(|&seed| {
            let mut sim = Sim::new(seed, BAD);
            sim.connect();
            let id = sim.id();
            sim.client.disconnect();
            sim.run_for(Duration::from_secs(1));
            sim.events.contains(&ServerEvent::Disconnected {
                client: id,
                reason: DisconnectReason::ClosedByPeer,
            })
        })
        .count();
    // Three copies at 10% loss: all lost one time in a thousand.
    assert_eq!(heard, SEEDS as usize);
}
