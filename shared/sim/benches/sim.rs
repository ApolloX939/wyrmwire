//! Sim benchmarks. Run with `cargo make bench`; reports are in
//! target/criterion/.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use wyrmwire_sim::map::{TileMap, TilePos};
use wyrmwire_sim::map_sim::{Command, MapSim};
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::rng::SimRng;
use wyrmwire_sim::terrain::{TerrainDefs, TerrainId};

/// Map sizes: RimWorld's medium map, and a large one.
const SIZES: [u32; 2] = [250, 400];

const GRASS: TerrainId = TerrainId(1);
const ROCK: TerrainId = TerrainId(3);

fn sim(size: u32) -> MapSim {
    MapSim::new(
        TileMap::new(size, size, GRASS).unwrap(),
        TerrainDefs::builtin(),
        42,
        1,
    )
}

fn tick(c: &mut Criterion) {
    let mut group = c.benchmark_group("tick");
    for size in SIZES {
        group.bench_with_input(BenchmarkId::new("empty", size), &size, |b, &size| {
            let mut sim = sim(size);
            b.iter(|| sim.step());
        });
        group.bench_with_input(BenchmarkId::new("100_commands", size), &size, |b, &size| {
            let mut sim = sim(size);
            let mut rng = SimRng::new(7);
            b.iter(|| {
                for _ in 0..100 {
                    let pos = TilePos::new(
                        rng.below(u64::from(size)) as i32,
                        rng.below(u64::from(size)) as i32,
                    );
                    let terrain = if rng.chance_percent(50) { ROCK } else { GRASS };
                    sim.submit(Command::SetTerrain { pos, terrain });
                }
                sim.step();
            });
        });
    }
    group.finish();
}

fn state_hash(c: &mut Criterion) {
    let mut group = c.benchmark_group("state_hash");
    for size in SIZES {
        group.bench_with_input(BenchmarkId::from_parameter(size), &size, |b, &size| {
            let sim = sim(size);
            b.iter(|| black_box(sim.state_hash()));
        });
    }
    group.finish();
}

fn tile_map(c: &mut Criterion) {
    let mut group = c.benchmark_group("tile_map");
    for size in SIZES {
        let side = size as i32;
        group.bench_with_input(BenchmarkId::new("read_all", size), &size, |b, &size| {
            let map = TileMap::new(size, size, GRASS).unwrap();
            b.iter(|| {
                let mut rock = 0u32;
                for y in 0..side {
                    for x in 0..side {
                        rock += u32::from(map.terrain(TilePos::new(x, y)) == Some(ROCK));
                    }
                }
                black_box(rock)
            });
        });
        group.bench_with_input(BenchmarkId::new("write_all", size), &size, |b, &size| {
            let mut map = TileMap::new(size, size, GRASS).unwrap();
            let mut terrain = ROCK;
            b.iter(|| {
                terrain = if terrain == ROCK { GRASS } else { ROCK };
                for y in 0..side {
                    for x in 0..side {
                        map.set_terrain(TilePos::new(x, y), terrain);
                    }
                }
                black_box(map.take_changed_chunks())
            });
        });
    }
    group.finish();
}

fn mapgen(c: &mut Criterion) {
    let generator = MapGenerator::new(&MapGenSettings::builtin(), &TerrainDefs::builtin()).unwrap();
    let mut group = c.benchmark_group("mapgen");
    for size in SIZES {
        group.bench_with_input(BenchmarkId::from_parameter(size), &size, |b, &size| {
            let mut seed = 0;
            b.iter(|| {
                seed += 1;
                black_box(generator.generate(size, size, seed).unwrap())
            });
        });
    }
    group.finish();
}

fn rng(c: &mut Criterion) {
    let mut rng = SimRng::new(42);
    c.bench_function("rng/next_u64", |b| b.iter(|| black_box(rng.next_u64())));
    c.bench_function("rng/below_6", |b| b.iter(|| black_box(rng.below(6))));
}

criterion_group!(benches, tick, state_hash, tile_map, mapgen, rng);
criterion_main!(benches);
