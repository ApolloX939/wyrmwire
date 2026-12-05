//! Sim benchmarks. Run with `cargo make bench`; reports are in
//! target/criterion/.

use std::hint::black_box;

use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group, criterion_main};
use wyrmwire_protocol::{MapSnapshot, TickUpdate, decode, encode};
use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map::{TileMap, TilePos};
use wyrmwire_sim::map_sim::{ColonistId, Command, MapSim};
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::path::Pathfinder;
use wyrmwire_sim::rng::SimRng;
use wyrmwire_sim::save::MapSave;
use wyrmwire_sim::terrain::TerrainId;
use wyrmwire_sim::work::MarkTool;

/// Map sizes: RimWorld's medium map, and a large one.
const SIZES: [u32; 2] = [250, 400];

const GRASS: TerrainId = TerrainId(1);
const ROCK: TerrainId = TerrainId(3);

fn sim(size: u32) -> MapSim {
    MapSim::new(
        TileMap::new(size, size, GRASS).unwrap(),
        Defs::builtin(),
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
    let generator = MapGenerator::new(&MapGenSettings::builtin(), &Defs::builtin()).unwrap();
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

/// A generated map with its terrain types.
fn generated(size: u32) -> (Defs, TileMap) {
    let defs = Defs::builtin();
    let generator = MapGenerator::new(&MapGenSettings::builtin(), &defs).unwrap();
    let map = generator.generate(size, size, 42).unwrap();
    (defs, map)
}

fn pathfinding(c: &mut Criterion) {
    let mut group = c.benchmark_group("path");
    for size in SIZES {
        let (defs, mut map) = generated(size);
        let finder = Pathfinder::new(&defs);
        let last = size as i32 - 1;
        let start = finder.nearest_passable(&map, TilePos::new(0, 0)).unwrap();
        let end = finder
            .nearest_passable(&map, TilePos::new(last, last))
            .unwrap();
        group.bench_with_input(BenchmarkId::new("corner_to_corner", size), &size, |b, _| {
            b.iter(|| black_box(finder.find(&map, start, end)));
        });
        group.bench_with_input(BenchmarkId::new("regions", size), &size, |b, _| {
            b.iter(|| black_box(finder.regions(&map)));
        });
        // Wall off the far corner with deep water: the search must explore
        // everything it can reach before settling for the nearest tile.
        let deep = defs.terrain.id_of("deep_water").unwrap();
        for i in 0..=last {
            map.set_terrain(TilePos::new(last - 1, i), deep);
        }
        let cut_off = TilePos::new(last, last / 2);
        group.bench_with_input(BenchmarkId::new("unreachable", size), &size, |b, _| {
            b.iter(|| black_box(finder.find(&map, start, cut_off)));
        });
    }
    group.finish();
}

fn walking(c: &mut Criterion) {
    let mut group = c.benchmark_group("tick_walking");
    for colonists in [3u32, 30] {
        group.bench_with_input(
            BenchmarkId::from_parameter(colonists),
            &colonists,
            |b, &colonists| {
                let (defs, map) = generated(250);
                let mut sim = MapSim::new(map, defs, 42, 1);
                for i in 0..colonists {
                    sim.spawn_colonist("Ash", TilePos::new(10 + i as i32 * 7, 10));
                }
                let mut rng = SimRng::new(3);
                let mut order = |sim: &mut MapSim| {
                    for i in 0..colonists {
                        let target = TilePos::new(rng.below(250) as i32, rng.below(250) as i32);
                        sim.submit(Command::MoveTo {
                            colonist: ColonistId(i),
                            target,
                        });
                    }
                };
                order(&mut sim);
                sim.step();
                // Re-order every 200 ticks so colonists keep walking; the
                // pathfinding for new orders is included.
                let mut ticks = 0;
                b.iter(|| {
                    ticks += 1;
                    if ticks % 200 == 0 {
                        order(&mut sim);
                    }
                    sim.step();
                });
            },
        );
    }
    group.finish();
}

fn working(c: &mut Criterion) {
    let mut group = c.benchmark_group("tick_working");
    // Everything marked, colonists finding, walking to and doing jobs.
    for colonists in [3u32, 30] {
        group.bench_with_input(
            BenchmarkId::new("all_marked", colonists),
            &colonists,
            |b, &colonists| {
                let (defs, map) = generated(250);
                let mut sim = MapSim::new(map, defs, 42, 1);
                for i in 0..colonists {
                    sim.spawn_colonist("Ash", TilePos::new(10 + i as i32 * 7, 10));
                }
                for tool in [MarkTool::Mine, MarkTool::Chop] {
                    sim.submit(Command::Mark {
                        from: TilePos::new(0, 0),
                        to: TilePos::new(249, 249),
                        tool,
                    });
                }
                sim.run(20);
                b.iter(|| sim.step());
            },
        );
    }
    // The worst case: idle colonists with no job they can reach, and a
    // change every tick that makes them all look again.
    group.bench_function("30_idle_searching_every_tick", |b| {
        let (defs, map) = generated(250);
        let mut sim = MapSim::new(map, defs, 42, 1);
        for i in 0..30 {
            sim.spawn_colonist("Ash", TilePos::new(10 + i * 7, 10));
        }
        sim.run(5);
        let mut flip = false;
        b.iter(|| {
            flip = !flip;
            sim.submit(Command::SetTerrain {
                pos: TilePos::new(0, 0),
                terrain: if flip { ROCK } else { GRASS },
            });
            sim.step();
        });
    });
    group.finish();
}

/// A generated map with 30 colonists. The benchmarks only mark stacks
/// for hauling, so hauling is the only work.
fn haulers() -> MapSim {
    let (defs, map) = generated(250);
    let mut sim = MapSim::new(map, defs, 42, 1);
    for i in 0..30 {
        sim.spawn_colonist("Ash", TilePos::new(10 + i * 7, 10));
    }
    sim
}

/// The top-left corner of the first `side` by `side` square, row by row
/// from the top, whose ground is all dry and walkable (trees may stand on
/// it; stockpiles skip them), and that doesn't overlap `avoid` (a square
/// of the same size).
fn open_square(sim: &MapSim, side: i32, avoid: Option<(i32, i32)>) -> (i32, i32) {
    let map = sim.map();
    let open = |x: i32, y: i32| {
        let pos = TilePos::new(x, y);
        map.terrain(pos).is_some_and(|t| {
            let def = sim.defs().terrain.get(t);
            def.passable && !def.water
        })
    };
    for y in (0..250 - side).step_by(5) {
        for x in (0..250 - side).step_by(5) {
            let apart =
                avoid.is_none_or(|(ax, ay)| (x - ax).abs() >= side || (y - ay).abs() >= side);
            if apart && (y..y + side).all(|y| (x..x + side).all(|x| open(x, y))) {
                return (x, y);
            }
        }
    }
    panic!("no open {side} by {side} square");
}

fn zone(sim: &mut MapSim, from: (i32, i32), to: (i32, i32), add: bool) {
    sim.submit(Command::Zone {
        from: TilePos::new(from.0, from.1),
        to: TilePos::new(to.0, to.1),
        add,
    });
}

/// Drops `stacks` stacks of stone or wood (1 to 60 each) at random
/// tiles in the rectangle, and marks the rectangle for hauling.
fn scatter(sim: &mut MapSim, rng: &mut SimRng, stacks: u32, from: (i32, i32), to: (i32, i32)) {
    let items = [
        sim.defs().items.id_of("stone").unwrap(),
        sim.defs().items.id_of("wood").unwrap(),
    ];
    for _ in 0..stacks {
        let pos = TilePos::new(
            from.0 + rng.below((to.0 - from.0 + 1) as u64) as i32,
            from.1 + rng.below((to.1 - from.1 + 1) as u64) as i32,
        );
        let item = items[rng.below(2) as usize];
        let _ = sim.drop_items(pos, item, 1 + rng.below(60) as u32);
    }
    sim.submit(Command::Mark {
        from: TilePos::new(from.0, from.1),
        to: TilePos::new(to.0, to.1),
        tool: MarkTool::Haul,
    });
}

/// Checks a benchmark's setup: whether colonists are hauling.
fn assert_hauling(sim: &MapSim, hauling: bool) {
    let busy = sim.colonists().iter().any(|c| c.job.is_some());
    assert_eq!(busy, hauling, "colonists hauling: {busy}");
}

fn hauling(c: &mut Criterion) {
    let mut group = c.benchmark_group("tick_hauling");
    // The usual: colonists picking up marked stacks and filling a
    // stockpile. Every 500 ticks the stockpile moves, and what's in the
    // old one is marked to haul to the new one, so hauling never runs out.
    group.bench_function("30_hauling", |b| {
        let mut sim = haulers();
        let mut rng = SimRng::new(3);
        let a = open_square(&sim, 16, None);
        let b2 = open_square(&sim, 16, Some(a));
        let piles = [a, b2].map(|(x, y)| ((x, y), (x + 15, y + 15)));
        zone(&mut sim, piles[0].0, piles[0].1, true);
        scatter(&mut sim, &mut rng, 200, (0, 0), (249, 249));
        sim.run(20);
        assert_hauling(&sim, true);
        let (mut ticks, mut pile) = (0, 0);
        b.iter(|| {
            ticks += 1;
            if ticks % 500 == 0 {
                let (old, new) = (piles[pile], piles[1 - pile]);
                zone(&mut sim, old.0, old.1, false);
                zone(&mut sim, new.0, new.1, true);
                sim.submit(Command::Mark {
                    from: TilePos::new(old.0.0, old.0.1),
                    to: TilePos::new(old.1.0, old.1.1),
                    tool: MarkTool::Haul,
                });
                pile = 1 - pile;
            }
            sim.step();
        });
    });
    // A big stockpile (the top 200 rows), so each search counts the room
    // in 50,000 tiles. Stacks keep coming in the rows below it.
    group.bench_function("30_hauling_big_stockpile", |b| {
        let mut sim = haulers();
        let mut rng = SimRng::new(3);
        zone(&mut sim, (0, 0), (249, 199), true);
        scatter(&mut sim, &mut rng, 200, (0, 200), (249, 249));
        sim.run(20);
        assert_hauling(&sim, true);
        let mut ticks = 0;
        b.iter(|| {
            ticks += 1;
            if ticks % 500 == 0 {
                scatter(&mut sim, &mut rng, 100, (0, 200), (249, 249));
            }
            sim.step();
        });
    });
    // The worst case: marked stacks everywhere but no room for them, in a
    // stockpile full of stone (nothing marked is stone) and an empty one
    // walled in where nobody can reach, and a change every tick that makes
    // every colonist look again.
    group.bench_function("30_no_room_searching_every_tick", |b| {
        let mut sim = haulers();
        let stone = sim.defs().items.id_of("stone").unwrap();
        let wood = sim.defs().items.id_of("wood").unwrap();
        let wall = sim.defs().terrain.id_of("rock_wall").unwrap();
        // 12 by 12 squares: a 10 by 10 stockpile, walled in for the second.
        let (fx, fy) = open_square(&sim, 12, None);
        let (wx, wy) = open_square(&sim, 12, Some((fx, fy)));
        zone(&mut sim, (fx + 1, fy + 1), (fx + 10, fy + 10), true);
        zone(&mut sim, (wx + 1, wy + 1), (wx + 10, wy + 10), true);
        sim.step();
        for y in fy + 1..fy + 11 {
            for x in fx + 1..fx + 11 {
                let pos = TilePos::new(x, y);
                if sim.map().zoned(pos) {
                    // An empty tile takes a whole stack itself.
                    let _ = sim.drop_items(pos, stone, 75);
                }
            }
        }
        for i in 0..12 {
            for pos in [
                TilePos::new(wx + i, wy),
                TilePos::new(wx + i, wy + 11),
                TilePos::new(wx, wy + i),
                TilePos::new(wx + 11, wy + i),
            ] {
                sim.submit(Command::SetTerrain { pos, terrain: wall });
            }
        }
        let mut rng = SimRng::new(3);
        for _ in 0..300 {
            let pos = TilePos::new(rng.below(250) as i32, rng.below(250) as i32);
            let _ = sim.drop_items(pos, wood, 1 + rng.below(60) as u32);
        }
        sim.submit(Command::Mark {
            from: TilePos::new(0, 0),
            to: TilePos::new(249, 249),
            tool: MarkTool::Haul,
        });
        sim.run(20);
        assert_hauling(&sim, false);
        let mut flip = false;
        b.iter(|| {
            flip = !flip;
            sim.submit(Command::SetTerrain {
                pos: TilePos::new(0, 0),
                terrain: if flip { ROCK } else { GRASS },
            });
            sim.step();
        });
    });
    group.finish();
}

/// A generated map with `colonists` colonists walking to random places,
/// already a few ticks into their walks.
fn busy_sim(size: u32, colonists: u32) -> MapSim {
    let (defs, map) = generated(size);
    let mut sim = MapSim::new(map, defs, 42, 1);
    for i in 0..colonists {
        sim.spawn_colonist("Ash", TilePos::new(10 + i as i32 * 7, 10));
    }
    let mut rng = SimRng::new(3);
    for i in 0..colonists {
        let target = TilePos::new(
            rng.below(u64::from(size)) as i32,
            rng.below(u64::from(size)) as i32,
        );
        sim.submit(Command::MoveTo {
            colonist: ColonistId(i),
            target,
        });
    }
    sim.run(30);
    sim.tick_update();
    sim
}

fn net(c: &mut Criterion) {
    let mut group = c.benchmark_group("net");
    for size in SIZES {
        let mut sim = busy_sim(size, 30);
        let snapshot = sim.snapshot();
        let bytes = encode(&snapshot);
        println!(
            "net/snapshot/{size}: {} bytes, {} chunks, {} runs",
            bytes.len(),
            snapshot.chunks.len(),
            snapshot
                .chunks
                .iter()
                .map(|c| c.terrain.len() + c.plants.len())
                .sum::<usize>()
        );
        group.bench_with_input(BenchmarkId::new("snapshot_encode", size), &size, |b, _| {
            b.iter(|| black_box(encode(&sim.snapshot())));
        });
        let defs = Defs::builtin();
        group.bench_with_input(BenchmarkId::new("snapshot_decode", size), &size, |b, _| {
            b.iter(|| {
                let snapshot: MapSnapshot = decode(&bytes).unwrap();
                black_box(TileMap::from_snapshot(&snapshot, &defs).unwrap())
            });
        });
        // A walking tick: every colonist moves, no terrain changes.
        sim.step();
        let update = encode(&sim.tick_update());
        println!(
            "net/tick_update/{size}: {} bytes with 30 colonists walking",
            update.len()
        );
        group.bench_with_input(BenchmarkId::new("tick_update", size), &size, |b, _| {
            b.iter(|| {
                sim.step();
                black_box(encode(&sim.tick_update()))
            });
        });
        group.bench_with_input(
            BenchmarkId::new("tick_update_decode", size),
            &size,
            |b, _| b.iter(|| black_box(decode::<TickUpdate>(&update).unwrap())),
        );
    }
    group.finish();
}

fn rng(c: &mut Criterion) {
    let mut rng = SimRng::new(42);
    c.bench_function("rng/next_u64", |b| b.iter(|| black_box(rng.next_u64())));
    c.bench_function("rng/below_6", |b| b.iter(|| black_box(rng.below(6))));
}

/// A generated 250x250 map with 50 colonists, half of them partway
/// through long path searches, as a world server would save it.
fn busy_world() -> MapSim {
    let defs = Defs::builtin();
    let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
        .unwrap()
        .generate(250, 250, 5)
        .unwrap();
    let mut sim = MapSim::new(map, defs, 5, 0);
    sim.set_path_budget(500);
    sim.spawn_starting_colonists(50);
    for (i, colonist) in sim
        .colonists()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % 2 == 0)
    {
        let corner = if i % 4 == 0 { 3 } else { 246 };
        sim.submit(Command::MoveTo {
            colonist: colonist.id,
            target: TilePos::new(corner, corner),
        });
    }
    sim.run(3);
    sim
}

fn saving(c: &mut Criterion) {
    c.bench_function("save/first_250x250_50_colonists", |b| {
        b.iter_batched(busy_world, |mut sim| sim.take_save(), BatchSize::LargeInput)
    });

    let mut sim = busy_world();
    sim.take_save();
    let mut tile = 0;
    c.bench_function("save/periodic_250x250_50_colonists", |b| {
        b.iter(|| {
            // One changed chunk, as building would change.
            tile = (tile + 1) % 250;
            sim.submit(Command::SetTerrain {
                pos: TilePos::new(tile, 10),
                terrain: if tile % 2 == 0 { GRASS } else { ROCK },
            });
            sim.step();
            sim.take_save()
        })
    });

    let full: MapSave = busy_world().take_save();
    c.bench_function("save/load_250x250_50_colonists", |b| {
        b.iter(|| MapSim::load(black_box(&full), Defs::builtin()).unwrap())
    });
}

/// Dropping items: onto an empty spot, and next to a crowd of full
/// stacks of another item, where most nearby tiles have no room.
fn items(c: &mut Criterion) {
    let defs = Defs::builtin();
    let stone = defs.items.id_of("stone").unwrap();
    let wood = defs.items.id_of("wood").unwrap();
    c.bench_function("items/drop_100", |b| {
        b.iter_batched_ref(
            || sim(250),
            |sim| black_box(sim.drop_items(TilePos::new(125, 125), stone, 100)),
            BatchSize::LargeInput,
        );
    });
    let crowded = || {
        let mut sim = sim(250);
        for _ in 0..250 {
            sim.drop_items(TilePos::new(125, 125), wood, 75).unwrap();
        }
        sim
    };
    c.bench_function("items/drop_100_crowded", |b| {
        b.iter_batched_ref(
            crowded,
            |sim| black_box(sim.drop_items(TilePos::new(125, 125), stone, 100)),
            BatchSize::LargeInput,
        );
    });
}

criterion_group!(
    benches,
    items,
    tick,
    state_hash,
    tile_map,
    mapgen,
    pathfinding,
    walking,
    working,
    hauling,
    net,
    rng,
    saving
);
criterion_main!(benches);
