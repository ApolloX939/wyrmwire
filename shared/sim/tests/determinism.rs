//! The same seed and the same commands must give the same world, tick for
//! tick, on every machine. Client prediction depends on it.

use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map::{TileMap, TilePos};
use wyrmwire_sim::map_sim::{ColonistId, Command, MapSim};
use wyrmwire_sim::rng::SimRng;
use wyrmwire_sim::terrain::TerrainId;
use wyrmwire_sim::work::{MarkTool, WorkType};

const TICKS: u64 = 1_000;

/// A sim and a script of commands made from a seed: (tick, command).
fn scripted(seed: u64) -> (MapSim, Vec<(u64, Command)>) {
    let defs = Defs::builtin();
    let fill = defs.terrain.id_of("grass").unwrap();
    let mut map = TileMap::new(100, 70, fill).unwrap();
    let mut script_rng = SimRng::new(seed ^ 0xC0FFEE);
    let tree = defs.plants.id_of("tree");
    for _ in 0..400 {
        let pos = TilePos::new(script_rng.below(100) as i32, script_rng.below(70) as i32);
        map.set_plant(pos, tree);
    }
    let mut script: Vec<(u64, Command)> = (0..300)
        .map(|_| {
            let kind = script_rng.below(12);
            // Move orders come early, leaving time for work.
            let tick = script_rng.below(if kind == 3 { TICKS / 3 } else { TICKS });
            let pos = TilePos::new(
                script_rng.range(-2, 101) as i32,
                script_rng.range(-2, 71) as i32,
            );
            // Terrain changes, move orders for the 3 colonists, mine, chop,
            // and haul marks (and cancels), priorities, and stockpiles.
            let colonist = ColonistId(script_rng.below(3) as u32);
            let command = match kind {
                0..3 => {
                    let terrain = TerrainId(script_rng.below(defs.terrain.len() as u64) as u16);
                    Command::SetTerrain { pos, terrain }
                }
                3 => Command::MoveTo {
                    colonist,
                    target: pos,
                },
                4..9 => {
                    let to = TilePos::new(
                        pos.x + script_rng.range(-15, 16) as i32,
                        pos.y + script_rng.range(-15, 16) as i32,
                    );
                    let tool = [
                        MarkTool::Mine,
                        MarkTool::Chop,
                        MarkTool::Cancel,
                        MarkTool::Haul,
                    ][script_rng.below(4) as usize];
                    Command::Mark {
                        from: pos,
                        to,
                        tool,
                    }
                }
                9 => {
                    let to = TilePos::new(
                        pos.x + script_rng.range(-4, 5) as i32,
                        pos.y + script_rng.range(-4, 5) as i32,
                    );
                    Command::Zone {
                        from: pos,
                        to,
                        add: script_rng.chance_percent(80),
                    }
                }
                _ => {
                    if script_rng.chance_percent(20) {
                        Command::SetNumberedPriorities(script_rng.chance_percent(50))
                    } else {
                        Command::SetPriority {
                            colonist,
                            work: WorkType::ALL[script_rng.below(3) as usize],
                            priority: script_rng.below(5) as u8,
                        }
                    }
                }
            };
            (tick, command)
        })
        .collect();
    let items = [
        defs.items.id_of("stone").unwrap(),
        defs.items.id_of("wood").unwrap(),
    ];
    let mut sim = MapSim::new(map, defs, seed, 7);
    sim.spawn_starting_colonists(3);
    // Stacks lying about from the start, all marked for hauling.
    for _ in 0..30 {
        let pos = TilePos::new(script_rng.below(100) as i32, script_rng.below(70) as i32);
        let item = items[script_rng.below(2) as usize];
        sim.drop_items(pos, item, 1 + script_rng.below(75) as u32)
            .unwrap();
    }
    script.push((
        0,
        Command::Mark {
            from: TilePos::new(0, 0),
            to: TilePos::new(99, 69),
            tool: MarkTool::Haul,
        },
    ));
    (sim, script)
}

/// Runs the script and returns the state hash after every tick.
fn run(seed: u64) -> Vec<u64> {
    let (mut sim, mut script) = scripted(seed);
    script.sort_by_key(|(tick, _)| *tick);
    let mut script = script.into_iter().peekable();
    let mut hashes = Vec::with_capacity(TICKS as usize);
    for tick in 0..TICKS {
        while let Some((_, command)) = script.next_if(|(at, _)| *at == tick) {
            sim.submit(command);
        }
        sim.step();
        hashes.push(sim.state_hash());
    }
    hashes
}

#[test]
fn same_seed_and_commands_give_the_same_world_every_tick() {
    assert_eq!(run(42), run(42));
}

#[test]
fn a_different_seed_gives_a_different_world() {
    assert_ne!(run(42).last(), run(43).last());
}

#[test]
fn maps_running_side_by_side_match_maps_run_alone() {
    let alone = run(42);
    let (mut a, script_a) = scripted(42);
    let (mut b, _) = scripted(42);
    let mut script_a = script_a;
    script_a.sort_by_key(|(tick, _)| *tick);
    let mut script = script_a.into_iter().peekable();
    for tick in 0..TICKS {
        while let Some((_, command)) = script.next_if(|(at, _)| *at == tick) {
            a.submit(command.clone());
            b.submit(command);
        }
        // Step in a different order each tick.
        if tick % 2 == 0 {
            a.step();
            b.step();
        } else {
            b.step();
            a.step();
        }
    }
    assert_eq!(a.state_hash(), *alone.last().unwrap());
    assert_eq!(b.state_hash(), *alone.last().unwrap());
}

// Recorded once. CI runs this on Windows and Linux, so a mismatch means
// the platforms disagree or the sim's results changed.
#[test]
fn final_state_never_changes() {
    assert_eq!(*run(42).last().unwrap(), RECORDED);
}
const RECORDED: u64 = 2639142531494156358;

#[test]
fn the_script_moves_the_colonists() {
    let (mut sim, mut script) = scripted(42);
    let start: Vec<_> = sim.colonists().iter().map(|c| c.pos).collect();
    script.sort_by_key(|(tick, _)| *tick);
    let mut script = script.into_iter().peekable();
    let mut walked = 0;
    let mut working = 0;
    let mut carrying = 0;
    let mut worked = 0;
    for tick in 0..TICKS {
        while let Some((_, command)) = script.next_if(|(at, _)| *at == tick) {
            sim.submit(command);
        }
        sim.step();
        walked += sim
            .colonists()
            .iter()
            .filter(|c| !c.path.is_empty())
            .count();
        working += sim.colonists().iter().filter(|c| c.job.is_some()).count();
        worked += sim.work_progress().len();
        carrying += sim
            .colonists()
            .iter()
            .filter(|c| c.carrying.is_some())
            .count();
    }
    let end: Vec<_> = sim.colonists().iter().map(|c| c.pos).collect();
    assert_ne!(start, end);
    // Some marked work got done: its items lie on the map.
    // Some marked work got done, and loads went to stockpiles.
    assert!(worked > 0, "no marked work was done");
    let stored = (0..70)
        .flat_map(|y| (0..100).map(move |x| TilePos::new(x, y)))
        .filter(|&pos| sim.map().zoned(pos) && sim.map().stack(pos).is_some())
        .count();
    assert!(stored > 0, "nothing was hauled to a stockpile");
    assert!(
        carrying > 50,
        "colonists carried a load for only {carrying} colonist-ticks"
    );
    assert!(
        working > 500,
        "colonists had a job for only {working} colonist-ticks"
    );
    assert!(
        walked > 500,
        "colonists walked for only {walked} colonist-ticks"
    );
}
