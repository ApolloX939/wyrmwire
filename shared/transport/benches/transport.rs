//! Transport benchmarks. Run with `cargo make bench`; reports are in
//! target/criterion/.

use std::hint::black_box;
use std::net::SocketAddr;
use std::time::Duration;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use wyrmwire_transport::noise::{ClientHandshake, accept};
use wyrmwire_transport::{Client, ClientId, Config, Keypair, Server, ServerEvent};

fn handshake(c: &mut Criterion) {
    let client = Keypair::generate();
    let server = Keypair::generate();
    c.bench_function("handshake/full", |b| {
        b.iter(|| {
            let (handshake, init) = ClientHandshake::start(&client, &server.public).unwrap();
            let accepted = accept(&server, &init).unwrap();
            black_box(handshake.finish(&accepted.response).unwrap())
        });
    });
    // What one handshake costs the server: the price of a fake one.
    let (_, init) = ClientHandshake::start(&client, &server.public).unwrap();
    c.bench_function("handshake/server_side", |b| {
        b.iter(|| black_box(accept(&server, &init).unwrap()));
    });
}

fn packets(c: &mut Criterion) {
    let client = Keypair::generate();
    let server = Keypair::generate();
    let (handshake, init) = ClientHandshake::start(&client, &server.public).unwrap();
    let accepted = accept(&server, &init).unwrap();
    let mut sender = handshake.finish(&accepted.response).unwrap();
    let mut receiver = accepted.session;
    let payload = vec![7u8; 1_200];
    let mut group = c.benchmark_group("packet");
    group.throughput(Throughput::Bytes(payload.len() as u64));
    group.bench_function("seal_and_open_1200", |b| {
        b.iter(|| {
            let (counter, sealed) = sender.seal(b"head", &payload);
            black_box(receiver.open(b"head", counter, &sealed).unwrap())
        });
    });
    group.finish();
}

/// Moves 1 MB of 1 KB messages from a server core to a client core over a
/// perfect in-memory network.
fn messages(c: &mut Criterion) {
    let addr = SocketAddr::from(([10, 0, 0, 1], 4000));
    let mut group = c.benchmark_group("messages");
    group.throughput(Throughput::Bytes(1024 * 1024));
    group.bench_function("1mb_server_to_client", |b| {
        let server_keys = Keypair::generate();
        let mut server = Server::new(server_keys.clone(), Config::default());
        let mut client = Client::new(
            Keypair::generate(),
            server_keys.public,
            Config::default(),
            Duration::ZERO,
        );
        let mut now = Duration::ZERO;
        let mut id = None;
        while id.is_none() {
            for p in client.take_packets() {
                server.receive_packet(addr, &p, now);
            }
            for (_, p) in server.take_packets() {
                client.receive_packet(&p, now);
            }
            if let Some(ServerEvent::Connected { client, .. }) = server.next_event() {
                id = Some(client);
            }
        }
        let id: ClientId = id.unwrap();
        let message = vec![3u8; 1024];
        b.iter(|| {
            for _ in 0..1024 {
                server.send(id, message.clone());
            }
            let mut received = 0;
            while received < 1024 {
                now += Duration::from_millis(50);
                server.update(now);
                client.update(now);
                for (_, p) in server.take_packets() {
                    client.receive_packet(&p, now);
                }
                for p in client.take_packets() {
                    server.receive_packet(addr, &p, now);
                }
                while client.receive_message().is_some() {
                    received += 1;
                }
            }
        });
    });
    group.finish();
}

criterion_group!(benches, handshake, packets, messages);
criterion_main!(benches);
