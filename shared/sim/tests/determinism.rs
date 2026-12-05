//! The same seed and the same commands must give the same world, tick for
//! tick, on every machine. Client prediction depends on it.

use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map::{TileMap, TilePos};
use wyrmwire_sim::map_sim::{ColonistId, Command, MapSim};
use wyrmwire_sim::rng::SimRng;
use wyrmwire_sim::terrain::TerrainId;

const TICKS: u64 = 1_000;

/// A sim and a script of commands made from a seed: (tick, command).
fn scripted(seed: u64) -> (MapSim, Vec<(u64, Command)>) {
    let defs = Defs::builtin();
    let fill = defs.terrain.id_of("grass").unwrap();
    let map = TileMap::new(100, 70, fill).unwrap();
    let mut script_rng = SimRng::new(seed ^ 0xC0FFEE);
    let script = (0..300)
        .map(|_| {
            let tick = script_rng.below(TICKS);
            let pos = TilePos::new(
                script_rng.range(-2, 101) as i32,
                script_rng.range(-2, 71) as i32,
            );
            // Half terrain changes, half move orders for the 3 colonists.
            let command = if script_rng.chance_percent(50) {
                let terrain = TerrainId(script_rng.below(defs.terrain.len() as u64) as u16);
                Command::SetTerrain { pos, terrain }
            } else {
                let colonist = ColonistId(script_rng.below(3) as u32);
                Command::MoveTo {
                    colonist,
                    target: pos,
                }
            };
            (tick, command)
        })
        .collect();
    let mut sim = MapSim::new(map, defs, seed, 7);
    sim.spawn_starting_colonists(3);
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
const RECORDED: u64 = 8824784132906195587;

#[test]
fn the_script_moves_the_colonists() {
    let (mut sim, mut script) = scripted(42);
    let start: Vec<_> = sim.colonists().iter().map(|c| c.pos).collect();
    script.sort_by_key(|(tick, _)| *tick);
    let mut script = script.into_iter().peekable();
    let mut walked = 0;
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
    }
    let end: Vec<_> = sim.colonists().iter().map(|c| c.pos).collect();
    assert_ne!(start, end);
    assert!(
        walked > 500,
        "colonists walked for only {walked} colonist-ticks"
    );
}
