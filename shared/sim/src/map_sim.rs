//! One map's full-detail simulation: an ECS world, stepped one tick at a
//! time, with player commands applied at the start of each tick.

use bevy_ecs::prelude::*;

use crate::map::{TileMap, TilePos};
use crate::rng::SimRng;
use crate::terrain::TerrainId;

/// Something a player (or the server) asks the map to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Changes a tile's terrain. For tests and debugging until building
    /// exists. Ignored off the map.
    SetTerrain { pos: TilePos, terrain: TerrainId },
}

/// Ticks run so far.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tick(pub u64);

/// This map's random numbers.
#[derive(Resource, Debug, Clone)]
pub struct MapRng(pub SimRng);

/// Commands waiting for the next tick, in the order they arrived.
#[derive(Resource, Debug, Default)]
struct PendingCommands(Vec<Command>);

/// One map's simulation.
pub struct MapSim {
    world: World,
    schedule: Schedule,
}

impl MapSim {
    /// A sim for a map. `map_stream` picks this map's random stream from
    /// the world seed, so each map's numbers are independent.
    pub fn new(map: TileMap, world_seed: u64, map_stream: u64) -> Self {
        let mut world = World::new();
        world.insert_resource(map);
        world.insert_resource(Tick(0));
        world.insert_resource(MapRng(SimRng::stream(world_seed, map_stream)));
        world.insert_resource(PendingCommands::default());
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_commands);
        Self { world, schedule }
    }

    /// Queues a command for the next tick.
    pub fn submit(&mut self, command: Command) {
        self.world.resource_mut::<PendingCommands>().0.push(command);
    }

    /// Runs one tick.
    pub fn step(&mut self) {
        self.schedule.run(&mut self.world);
        self.world.resource_mut::<Tick>().0 += 1;
    }

    /// Runs several ticks.
    pub fn run(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.step();
        }
    }

    pub fn tick(&self) -> u64 {
        self.world.resource::<Tick>().0
    }

    pub fn map(&self) -> &TileMap {
        self.world.resource::<TileMap>()
    }

    /// A fingerprint of the whole state, for checking that two sims (such
    /// as the server and a client) agree. Stable across machines and
    /// builds.
    pub fn state_hash(&self) -> u64 {
        let mut hash = Fnv1a::new();
        hash.write_u64(self.tick());
        let map = self.map();
        hash.write_u64(u64::from(map.width()));
        hash.write_u64(u64::from(map.height()));
        for chunk in map.chunks() {
            for terrain in chunk.tiles() {
                hash.write(&terrain.0.to_le_bytes());
            }
        }
        let mut rng = self.world.resource::<MapRng>().0.clone();
        hash.write_u64(rng.next_u64());
        hash.finish()
    }
}

fn apply_commands(mut pending: ResMut<PendingCommands>, mut map: ResMut<TileMap>) {
    for command in pending.0.drain(..) {
        match command {
            Command::SetTerrain { pos, terrain } => {
                map.set_terrain(pos, terrain);
            }
        }
    }
}

/// FNV-1a, a simple hash that never changes between Rust versions (unlike
/// the standard library's).
struct Fnv1a(u64);

impl Fnv1a {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.write(&value.to_le_bytes());
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::TilePos;
    use crate::terrain::TerrainId;

    const SOIL: TerrainId = TerrainId(0);
    const ROCK: TerrainId = TerrainId(3);
    const SAND: TerrainId = TerrainId(2);

    fn sim() -> MapSim {
        MapSim::new(TileMap::new(40, 40, SOIL).unwrap(), 42, 1)
    }

    fn set(x: i32, y: i32, terrain: TerrainId) -> Command {
        Command::SetTerrain {
            pos: TilePos::new(x, y),
            terrain,
        }
    }

    #[test]
    fn starts_at_tick_zero_and_counts_steps() {
        let mut sim = sim();
        assert_eq!(sim.tick(), 0);
        sim.step();
        sim.step();
        assert_eq!(sim.tick(), 2);
        sim.run(10);
        assert_eq!(sim.tick(), 12);
    }

    #[test]
    fn commands_apply_on_the_next_step() {
        let mut sim = sim();
        sim.submit(set(3, 4, ROCK));
        assert_eq!(sim.map().terrain(TilePos::new(3, 4)), Some(SOIL));
        sim.step();
        assert_eq!(sim.map().terrain(TilePos::new(3, 4)), Some(ROCK));
    }

    #[test]
    fn commands_apply_in_the_order_submitted() {
        let mut sim = sim();
        sim.submit(set(3, 4, ROCK));
        sim.submit(set(3, 4, SAND));
        sim.step();
        assert_eq!(sim.map().terrain(TilePos::new(3, 4)), Some(SAND));
    }

    #[test]
    fn commands_off_the_map_are_ignored() {
        let mut sim = sim();
        sim.submit(set(99, 99, ROCK));
        sim.step();
        assert_eq!(sim.tick(), 1);
    }

    #[test]
    fn state_hash_follows_the_state() {
        let mut a = sim();
        let mut b = sim();
        assert_eq!(a.state_hash(), b.state_hash());
        a.submit(set(1, 1, ROCK));
        a.step();
        b.step();
        assert_ne!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn state_hash_includes_the_tick_and_the_rng() {
        let mut a = sim();
        let b = sim();
        a.step();
        assert_ne!(a.state_hash(), b.state_hash());
        let other_seed = MapSim::new(TileMap::new(40, 40, SOIL).unwrap(), 43, 1);
        assert_ne!(other_seed.state_hash(), b.state_hash());
    }
}
