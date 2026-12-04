//! World server benchmarks. Run with `cargo make bench`; reports are in
//! target/criterion/.
//!
//! Only the server's side is timed: delivering packets to the in-memory
//! clients (which keeps their acknowledgements flowing) is not.

use std::hint::black_box;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use wyrmwire_protocol::{ServerMessage, Tile, WireCommand, encode};
use wyrmwire_sim::speed::GameSpeed;
use wyrmwire_transport::{Bytes, Client, ClientId, Config, Keypair, Server, ServerEvent};
use wyrmwire_world_server::map_host::{
    ClientId as MapClient, FromMap, MapHost, ToMap, WorldSettings,
};

const TICK: Duration = Duration::from_millis(50);

fn addr(i: usize) -> SocketAddr {
    SocketAddr::from(([10, 0, (i / 250) as u8, (i % 250) as u8 + 1], 4000))
}

/// A transport server with `count` connected in-memory clients.
struct Players {
    server: Server,
    clients: Vec<(ClientId, Client)>,
    now: Duration,
}

impl Players {
    fn new(count: usize) -> Self {
        let keys = Keypair::generate();
        let config = Config {
            handshakes_per_second: 1_000,
            ..Config::default()
        };
        let mut server = Server::new(keys.clone(), config.clone());
        let mut clients = Vec::new();
        for i in 0..count {
            let mut client = Client::new(
                Keypair::generate(),
                keys.public,
                config.clone(),
                Duration::ZERO,
            );
            for p in client.take_packets() {
                server.receive_packet(addr(i), &p, Duration::ZERO);
            }
            for (_, p) in server.take_packets() {
                client.receive_packet(&p, Duration::ZERO);
            }
            for p in client.take_packets() {
                server.receive_packet(addr(i), &p, Duration::ZERO);
            }
            let Some(ServerEvent::Connected { client: id, .. }) = server.next_event() else {
                panic!("client {i} didn't connect");
            };
            clients.push((id, client));
        }
        Self {
            server,
            clients,
            now: Duration::ZERO,
        }
    }

    /// Delivers the server's packets to the clients and their answers
    /// back (not timed).
    fn deliver(&mut self, packets: Vec<(SocketAddr, Vec<u8>)>) {
        for (to, bytes) in packets {
            if let Some((_, client)) = self
                .clients
                .iter_mut()
                .enumerate()
                .find(|(i, _)| addr(*i) == to)
                .map(|(_, c)| c)
            {
                client.receive_packet(&bytes, self.now);
            }
        }
        for (i, (_, client)) in self.clients.iter_mut().enumerate() {
            client.update(self.now);
            while client.receive_message().is_some() {}
            for p in client.take_packets() {
                self.server.receive_packet(addr(i), &p, self.now);
            }
        }
    }
}

fn host(size: u32) -> MapHost {
    let mut host = MapHost::new(&WorldSettings {
        seed: 42,
        map_width: size,
        map_height: size,
        speed: GameSpeed::Normal,
    })
    .unwrap();
    // Keep the starting colonists walking.
    for colonist in 0..3 {
        host.handle(ToMap::Command {
            client: MapClient(1),
            command: WireCommand::MoveTo {
                colonist,
                target: Tile {
                    x: size as i32 - 5,
                    y: size as i32 - 5 - colonist as i32 * 10,
                },
            },
        });
    }
    host
}

/// One tick of the server's work: step the map, encode the update, send
/// it to every player, and encrypt the packets.
fn tick_fan_out(c: &mut Criterion) {
    let mut group = c.benchmark_group("server_tick");
    for count in [1usize, 8, 16] {
        group.bench_with_input(BenchmarkId::new("players", count), &count, |b, &count| {
            let mut host = host(250);
            let mut players = Players::new(count);
            b.iter_custom(|iterations| {
                let mut spent = Duration::ZERO;
                for _ in 0..iterations {
                    players.now += TICK;
                    let start = Instant::now();
                    for message in host.advance(TICK) {
                        if let FromMap::Update(update) = message {
                            let bytes = Bytes::from(encode(&ServerMessage::TickUpdate(update)));
                            for (id, _) in &players.clients {
                                players.server.send(*id, bytes.clone());
                            }
                        }
                    }
                    players.server.update(players.now);
                    let packets = players.server.take_packets();
                    spent += start.elapsed();
                    players.deliver(black_box(packets));
                }
                spent
            });
        });
    }
    group.finish();
}

/// Sending one joining player a 250x250 snapshot.
fn snapshot(c: &mut Criterion) {
    let host = host(250);
    let mut players = Players::new(1);
    let id = players.clients[0].0;
    c.bench_function("server_snapshot/250", |b| {
        b.iter_custom(|iterations| {
            let mut spent = Duration::ZERO;
            for _ in 0..iterations {
                players.now += TICK;
                let start = Instant::now();
                let bytes = encode(&ServerMessage::MapSnapshot(host.sim().snapshot()));
                players.server.send(id, bytes);
                players.server.update(players.now);
                let packets = players.server.take_packets();
                spent += start.elapsed();
                players.deliver(black_box(packets));
            }
            spent
        });
    });
}

criterion_group!(benches, tick_fan_out, snapshot);
criterion_main!(benches);
