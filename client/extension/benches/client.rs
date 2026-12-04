//! Client benchmarks. Run with `cargo make bench`; reports are in
//! target/criterion/.
//!
//! The client's side of playing online: joining (decoding the snapshot and
//! building the map from it), applying each tick's update, and turning a
//! changed chunk into pixels. The map is the dev world's size.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use wyrmwire_client::map_view::chunk_rgb;
use wyrmwire_client::world_state::WorldState;
use wyrmwire_protocol::{MapSnapshot, ServerMessage, TickUpdate, decode, encode};
use wyrmwire_sim::map::{ChunkPos, TilePos};
use wyrmwire_sim::map_sim::{Command, MapSim};
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::terrain::TerrainDefs;

const SIDE: u32 = 250;
const COLONISTS: usize = 50;
const UPDATES: usize = 100;

/// A server-side map with walking colonists, its join snapshot, and the
/// updates for the ticks after it.
fn recorded() -> (MapSnapshot, Vec<TickUpdate>) {
    let defs = TerrainDefs::builtin();
    let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
        .unwrap()
        .generate(SIDE, SIDE, 7)
        .unwrap();
    let mut sim = MapSim::new(map, defs, 7, 0);
    sim.spawn_starting_colonists(COLONISTS);
    for (i, colonist) in sim.colonists().into_iter().enumerate() {
        let corner = if i % 2 == 0 { 5 } else { SIDE as i32 - 5 };
        sim.submit(Command::MoveTo {
            colonist: colonist.id,
            target: TilePos::new(corner, corner),
        });
    }
    let snapshot = sim.snapshot();
    sim.tick_update();
    let updates = (0..UPDATES)
        .map(|_| {
            sim.run(1);
            sim.tick_update()
        })
        .collect();
    (snapshot, updates)
}

fn client(c: &mut Criterion) {
    let defs = TerrainDefs::builtin();
    let (snapshot, updates) = recorded();
    let snapshot_bytes = encode(&ServerMessage::MapSnapshot(snapshot.clone()));

    c.bench_function("client/join_250x250", |b| {
        b.iter(|| {
            let ServerMessage::MapSnapshot(snapshot) = decode(black_box(&snapshot_bytes)).unwrap()
            else {
                unreachable!()
            };
            WorldState::from_snapshot(&snapshot, &defs).unwrap()
        })
    });

    c.bench_function(
        &format!("client/apply_{UPDATES}_ticks_{COLONISTS}_walking"),
        |b| {
            b.iter_batched(
                || WorldState::from_snapshot(&snapshot, &defs).unwrap(),
                |mut state| {
                    for update in &updates {
                        state.apply(black_box(update), &defs).unwrap();
                    }
                    state
                },
                BatchSize::LargeInput,
            )
        },
    );

    let state = WorldState::from_snapshot(&snapshot, &defs).unwrap();
    let chunk = state.map().chunk(ChunkPos { x: 3, y: 3 }).unwrap();
    c.bench_function("client/chunk_pixels", |b| {
        b.iter(|| chunk_rgb(black_box(chunk), &defs))
    });
}

criterion_group!(benches, client);
criterion_main!(benches);
