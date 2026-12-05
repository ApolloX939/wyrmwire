//! One map's full-detail simulation: an ECS world, stepped one tick at a
//! time, with player commands applied at the start of each tick.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;

pub use crate::colonist::ColonistId;
pub use crate::colonist::PATH_BUDGET;
use crate::colonist::{
    BASE_TICKS_PER_TILE, MapPathfinder, Name, PathBudget, PathQueue, Position, Walker, order_walk,
    run_searches, walk,
};
use crate::data::Defs;
use crate::item::{ItemId, NoRoom, Stack, drop_items};
use crate::map::{TileMap, TilePos};
use crate::orders::{line_slots, match_to_slots};
use crate::path::{Pathfinder, nearest_tile};
use crate::rng::SimRng;
use crate::terrain::{TerrainDefs, TerrainId};
use crate::work::{
    Job, MAX_PRIORITY, MarkTool, WORK_TYPES, WorkState, WorkType, Worker, apply_marks, apply_zones,
    do_work, find_work, put_down,
};

/// Placeholder colonist names, embedded in every binary.
const NAMES: &str = include_str!("../../data/names.ron");

/// Something a player (or the server) asks the map to do.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Command {
    /// Changes a tile's terrain. For tests and debugging until building
    /// exists. Ignored off the map.
    SetTerrain { pos: TilePos, terrain: TerrainId },
    /// Sends a colonist walking to a tile, or as close as it can get.
    /// If another colonist stands on that tile or is headed there, it goes
    /// to the nearest free one instead. Replaces any earlier order. Ignored
    /// for unknown colonists.
    MoveTo {
        colonist: ColonistId,
        target: TilePos,
    },
    /// Spreads colonists evenly along a line, one per tile, each sent to
    /// the spot that keeps their paths from crossing. Unknown colonists are
    /// skipped.
    MoveLine {
        colonists: Vec<ColonistId>,
        from: TilePos,
        to: TilePos,
    },
    /// Marks the tiles from `from` to `to` (both included, any corners,
    /// clipped to the map) for work, or clears their marks. A mark goes
    /// only on a tile it fits.
    Mark {
        from: TilePos,
        to: TilePos,
        tool: MarkTool,
    },
    /// Sets a colonist's priority for a work type: 0 off, otherwise 1 to
    /// [`MAX_PRIORITY`](crate::work::MAX_PRIORITY) (higher numbers are
    /// clamped). Ignored for unknown colonists.
    SetPriority {
        colonist: ColonistId,
        work: WorkType,
        priority: u8,
    },
    /// Switches between checkboxes (checked work in the fixed order) and
    /// numbered priorities. The numbers are kept either way.
    SetNumberedPriorities(bool),
    /// Adds the tiles from `from` to `to` (both included) to the stockpile
    /// zones (only dry tiles colonists can walk on), or with `add` false,
    /// takes them out.
    Zone {
        from: TilePos,
        to: TilePos,
        add: bool,
    },
}

/// A colonist as seen from outside the sim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColonistView {
    pub id: ColonistId,
    pub name: String,
    pub pos: TilePos,
    /// Tiles still to walk, next first.
    pub path: Vec<TilePos>,
    /// Whether the route is still being searched for (the path is a best
    /// guess so far).
    pub searching: bool,
    /// Progress into the next step, out of `step_need` (0 when standing).
    pub progress: u32,
    pub step_need: u32,
    /// Work priorities, by work type (see [`Worker`]).
    pub priorities: [u8; WORK_TYPES],
    pub job: Option<Job>,
    /// Items the colonist is carrying.
    pub carrying: Option<Stack>,
}

/// The map's definitions: terrain and plants.
#[derive(Resource, Debug, Clone)]
pub(crate) struct MapDefs(pub(crate) Defs);

/// The next colonist id to hand out.
#[derive(Resource, Debug, Default)]
pub(crate) struct NextColonistId(pub(crate) u32);

/// Ticks run so far.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tick(pub u64);

/// This map's random numbers.
#[derive(Resource, Debug, Clone)]
pub struct MapRng(pub SimRng);

/// Commands waiting for the next tick, in the order they arrived.
#[derive(Resource, Debug, Default)]
pub(crate) struct PendingCommands(pub(crate) Vec<Command>);

/// One map's simulation.
pub struct MapSim {
    pub(crate) world: World,
    schedule: Schedule,
}

impl MapSim {
    /// A sim for a map. `map_stream` picks this map's random stream from
    /// the world seed, so each map's numbers are independent.
    pub fn new(map: TileMap, defs: Defs, world_seed: u64, map_stream: u64) -> Self {
        let mut world = World::new();
        world.insert_resource(map);
        world.insert_resource(MapPathfinder(Pathfinder::new(&defs)));
        world.insert_resource(MapDefs(defs));
        world.insert_resource(NextColonistId::default());
        world.insert_resource(Tick(0));
        world.insert_resource(MapRng(SimRng::stream(world_seed, map_stream)));
        world.insert_resource(PendingCommands::default());
        world.insert_resource(PathBudget(PATH_BUDGET));
        world.insert_resource(PathQueue::default());
        world.insert_resource(WorkState::default());
        let mut schedule = Schedule::default();
        schedule.add_systems((apply_commands, find_work, run_searches, walk, do_work).chain());
        Self { world, schedule }
    }

    /// Queues a command for the next tick.
    pub fn submit(&mut self, command: Command) {
        self.world.resource_mut::<PendingCommands>().0.push(command);
    }

    /// Sets how many tiles path searches may explore per tick (default
    /// [`PATH_BUDGET`]).
    pub fn set_path_budget(&mut self, tiles: u32) {
        self.world.resource_mut::<PathBudget>().0 = tiles;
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

    /// The map's terrain types.
    pub fn terrain_defs(&self) -> &TerrainDefs {
        &self.defs().terrain
    }

    /// All the map's definitions.
    pub fn defs(&self) -> &Defs {
        &self.world.resource::<MapDefs>().0
    }

    /// Drops items at a tile and the nearest ones with room (see
    /// [`drop_items`]). If they don't all fit nearby, nothing is dropped.
    pub fn drop_items(&mut self, at: TilePos, item: ItemId, count: u32) -> Result<(), NoRoom> {
        self.world.resource_scope(|world, mut map: Mut<TileMap>| {
            let pathfinder = &world.resource::<MapPathfinder>().0;
            let items = &world.resource::<MapDefs>().0.items;
            drop_items(&mut map, pathfinder, items, at, item, count).map(|_| ())
        })
    }

    /// Adds a colonist on the passable tile nearest `near`. `None` if the
    /// map has no passable tile.
    pub fn spawn_colonist(&mut self, name: &str, near: TilePos) -> Option<ColonistId> {
        let pos = self
            .world
            .resource::<MapPathfinder>()
            .0
            .nearest_passable(self.map(), near)?;
        let mut next = self.world.resource_mut::<NextColonistId>();
        let id = ColonistId(next.0);
        next.0 += 1;
        self.world.spawn((
            id,
            Name(name.to_owned()),
            Position(pos),
            Walker::new(BASE_TICKS_PER_TILE),
            Worker::default(),
        ));
        self.world.resource_mut::<WorkState>().version += 1;
        Some(id)
    }

    /// Adds `count` colonists with distinct placeholder names, on dry,
    /// passable ground around the map's center.
    pub fn spawn_starting_colonists(&mut self, count: usize) -> Vec<ColonistId> {
        let mut names: Vec<String> = ron::from_str(NAMES).expect("built-in names are valid");
        // Shuffle with the map's random numbers (Fisher-Yates).
        let rng = &mut self.world.resource_mut::<MapRng>().0;
        for i in (1..names.len()).rev() {
            let j = rng.below(i as u64 + 1) as usize;
            names.swap(i, j);
        }
        let map = self.map();
        let center = TilePos::new(map.width() as i32 / 2, map.height() as i32 / 2);
        const OFFSETS: [(i32, i32); 5] = [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)];
        (0..count)
            .filter_map(|i| {
                let (dx, dy) = OFFSETS[i % OFFSETS.len()];
                let name = &names[i % names.len()];
                let spot = self.nearest_dry(TilePos::new(center.x + dx, center.y + dy))?;
                self.spawn_colonist(name, spot)
            })
            .collect()
    }

    /// The passable, non-water tile nearest to `pos`.
    fn nearest_dry(&self, pos: TilePos) -> Option<TilePos> {
        let map = self.map();
        let defs = &self.world.resource::<MapDefs>().0.terrain;
        let pathfinder = &self.world.resource::<MapPathfinder>().0;
        nearest_tile(map, pos, |tile| {
            pathfinder.passable(map, tile) && map.terrain(tile).is_some_and(|t| !defs.get(t).water)
        })
    }

    /// Whether work priorities are numbered (or checkboxes).
    pub fn numbered_priorities(&self) -> bool {
        self.world.resource::<WorkState>().numbered
    }

    /// Work done so far on each tile that has any, in ticks.
    pub fn work_progress(&self) -> &BTreeMap<TilePos, u32> {
        &self.world.resource::<WorkState>().progress
    }

    /// All colonists, by id.
    pub fn colonists(&self) -> Vec<ColonistView> {
        let mut views = Vec::new();
        let world = &self.world;
        let pathfinder = &world.resource::<MapPathfinder>().0;
        let map = self.map();
        for entity in world.iter_entities() {
            let (Some(id), Some(name), Some(position), Some(walker), Some(worker)) = (
                entity.get::<ColonistId>(),
                entity.get::<Name>(),
                entity.get::<Position>(),
                entity.get::<Walker>(),
                entity.get::<Worker>(),
            ) else {
                continue;
            };
            let step_need = walker.path.front().map_or(0, |&next| {
                walker.step_need(pathfinder, map, position.0, next)
            });
            views.push(ColonistView {
                id: *id,
                name: name.0.clone(),
                pos: position.0,
                path: walker.path.iter().copied().collect(),
                searching: walker.searching(),
                progress: walker.progress,
                step_need,
                priorities: worker.priorities,
                job: worker.job,
                carrying: worker.carrying,
            });
        }
        views.sort_by_key(|view| view.id);
        views
    }

    pub fn colonist(&self, id: ColonistId) -> Option<ColonistView> {
        self.colonists().into_iter().find(|view| view.id == id)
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
            for plant in chunk.plants() {
                let value = plant.map_or(0, |p| u32::from(p.0) + 1);
                hash.write(&value.to_le_bytes());
            }
            for stack in chunk.stacks() {
                let (item, count) = stack.map_or((0, 0), |s| (u32::from(s.item.0) + 1, s.count));
                hash.write(&item.to_le_bytes());
                hash.write(&count.to_le_bytes());
            }
            for &zoned in chunk.zones() {
                hash.write(&[u8::from(zoned)]);
            }
        }
        for (pos, mark) in map.marks() {
            hash.write_u64(u64::from(pos.x as u32));
            hash.write_u64(u64::from(pos.y as u32));
            hash.write_u64(mark as u64);
        }
        let work = self.world.resource::<WorkState>();
        hash.write_u64(u64::from(work.numbered));
        hash.write_u64(work.version);
        for (pos, done) in &work.progress {
            hash.write_u64(u64::from(pos.x as u32));
            hash.write_u64(u64::from(pos.y as u32));
            hash.write_u64(u64::from(*done));
        }
        for (pos, until) in &work.blocked {
            hash.write_u64(u64::from(pos.x as u32));
            hash.write_u64(u64::from(pos.y as u32));
            hash.write_u64(*until);
        }
        let mut haul_from: Vec<(ColonistId, Option<TilePos>)> = self
            .world
            .iter_entities()
            .filter_map(|entity| Some((*entity.get::<ColonistId>()?, entity.get::<Worker>()?)))
            .map(|(id, worker)| (id, worker.haul_from))
            .collect();
        haul_from.sort();
        for (_, from) in haul_from {
            if let Some(from) = from {
                hash.write_u64(u64::from(from.x as u32));
                hash.write_u64(u64::from(from.y as u32));
            }
        }
        for colonist in self.colonists() {
            hash.write(&colonist.priorities);
            if let Some(stack) = colonist.carrying {
                hash.write_u64(u64::from(stack.item.0) + 1);
                hash.write_u64(u64::from(stack.count));
            }
            if let Some(job) = colonist.job {
                hash.write_u64(job.work as u64);
                hash.write_u64(u64::from(job.target.x as u32));
                hash.write_u64(u64::from(job.target.y as u32));
            }
            hash.write_u64(u64::from(colonist.id.0));
            hash.write(colonist.name.as_bytes());
            hash.write_u64(u64::from(colonist.pos.x as u32));
            hash.write_u64(u64::from(colonist.pos.y as u32));
            hash.write_u64(u64::from(colonist.progress));
            hash.write_u64(u64::from(colonist.searching));
            hash.write_u64(colonist.path.len() as u64);
            for tile in &colonist.path {
                hash.write_u64(u64::from(tile.x as u32));
                hash.write_u64(u64::from(tile.y as u32));
            }
        }
        let mut rng = self.world.resource::<MapRng>().0.clone();
        hash.write_u64(rng.next_u64());
        hash.finish()
    }
}

type Colonists<'w, 's> = Query<
    'w,
    's,
    (
        &'static ColonistId,
        &'static Position,
        &'static mut Walker,
        &'static mut Worker,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn apply_commands(
    mut pending: ResMut<PendingCommands>,
    mut map: ResMut<TileMap>,
    pathfinder: Res<MapPathfinder>,
    defs: Res<MapDefs>,
    mut work: ResMut<WorkState>,
    mut queue: ResMut<PathQueue>,
    mut colonists: Colonists,
) {
    for command in pending.0.drain(..) {
        match command {
            Command::SetTerrain { pos, terrain } => {
                map.set_terrain(pos, terrain);
                work.version += 1;
            }
            Command::Mark { from, to, tool } => {
                if apply_marks(&mut map, &defs.0, from, to, tool) {
                    work.version += 1;
                }
            }
            Command::SetPriority {
                colonist,
                work: kind,
                priority,
            } => {
                if let Some((.., mut worker)) =
                    colonists.iter_mut().find(|(id, ..)| **id == colonist)
                {
                    worker.priorities[kind.index()] = priority.min(MAX_PRIORITY);
                    worker.searched = None;
                }
            }
            Command::SetNumberedPriorities(numbered) => {
                if work.numbered != numbered {
                    work.numbered = numbered;
                    work.version += 1;
                }
            }
            Command::Zone { from, to, add } => {
                if apply_zones(&mut map, &pathfinder.0, &defs.0, from, to, add) {
                    work.version += 1;
                }
            }
            Command::MoveTo { colonist, target } => {
                send(
                    &mut map,
                    &pathfinder.0,
                    &defs.0,
                    &mut work,
                    &mut queue,
                    &mut colonists,
                    colonist,
                    target,
                );
            }
            Command::MoveLine {
                colonists: ids,
                from,
                to,
            } => {
                // In the order given, so the spreading is the same everywhere.
                let known: Vec<(ColonistId, TilePos)> = ids
                    .iter()
                    .filter_map(|id| {
                        colonists
                            .iter()
                            .find(|(c, ..)| *c == id)
                            .map(|(&c, position, ..)| (c, position.0))
                    })
                    .collect();
                let slots = line_slots(from, to, known.len());
                for (id, slot) in match_to_slots(&known, from, to, &slots) {
                    send(
                        &mut map,
                        &pathfinder.0,
                        &defs.0,
                        &mut work,
                        &mut queue,
                        &mut colonists,
                        id,
                        slot,
                    );
                }
            }
        }
    }
}

/// Sends a colonist to `target`, or to the nearest passable tile that no
/// other colonist stands on or is headed to. Drops its job, if it had one,
/// and puts down what it carries where it stands.
#[allow(clippy::too_many_arguments)]
fn send(
    map: &mut TileMap,
    pathfinder: &Pathfinder,
    defs: &Defs,
    work: &mut WorkState,
    queue: &mut PathQueue,
    colonists: &mut Colonists,
    colonist: ColonistId,
    target: TilePos,
) {
    let taken: Vec<TilePos> = colonists
        .iter()
        .filter(|(id, ..)| **id != colonist)
        .map(|(_, position, walker, _)| walker.target.unwrap_or(position.0))
        .collect();
    let target = nearest_tile(map, target, |tile| {
        pathfinder.passable(map, tile) && !taken.contains(&tile)
    })
    .unwrap_or(target);
    let Some((&id, position, mut walker, mut worker)) =
        colonists.iter_mut().find(|(id, ..)| **id == colonist)
    else {
        return;
    };
    if worker.job.take().is_some() {
        work.version += 1;
    }
    worker.searched = None;
    put_down(map, pathfinder, &defs.items, position.0, &mut worker);
    order_walk(pathfinder, map, queue, id, position.0, &mut walker, target);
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
    use crate::data::Defs;
    use crate::map::TilePos;
    use crate::terrain::TerrainId;

    const SOIL: TerrainId = TerrainId(0);
    const SAND: TerrainId = TerrainId(2);
    const ROCK: TerrainId = TerrainId(3);
    const DEEP_WATER: TerrainId = TerrainId(5);

    fn sim() -> MapSim {
        MapSim::new(TileMap::new(40, 40, SOIL).unwrap(), Defs::builtin(), 42, 1)
    }

    fn set(x: i32, y: i32, terrain: TerrainId) -> Command {
        Command::SetTerrain {
            pos: TilePos::new(x, y),
            terrain,
        }
    }

    fn move_to(colonist: ColonistId, x: i32, y: i32) -> Command {
        Command::MoveTo {
            colonist,
            target: TilePos::new(x, y),
        }
    }

    fn pos(sim: &MapSim, id: ColonistId) -> TilePos {
        sim.colonist(id).unwrap().pos
    }

    /// Three colonists standing in a row, and the sim.
    fn three_standing() -> (MapSim, [ColonistId; 3]) {
        let mut sim = sim();
        let ids = [
            sim.spawn_colonist("Ash", TilePos::new(2, 2)).unwrap(),
            sim.spawn_colonist("Birch", TilePos::new(3, 2)).unwrap(),
            sim.spawn_colonist("Cedar", TilePos::new(4, 2)).unwrap(),
        ];
        (sim, ids)
    }

    #[test]
    fn colonists_sent_to_one_tile_each_get_their_own() {
        let (mut sim, ids) = three_standing();
        for id in ids {
            sim.submit(move_to(id, 20, 20));
        }
        sim.run(400);
        let mut ends: Vec<TilePos> = ids.iter().map(|&id| pos(&sim, id)).collect();
        assert!(ends.contains(&TilePos::new(20, 20)), "{ends:?}");
        for end in &ends {
            assert!(
                end.x.abs_diff(20) <= 1 && end.y.abs_diff(20) <= 1,
                "{ends:?}"
            );
        }
        ends.sort();
        ends.dedup();
        assert_eq!(ends.len(), 3);
    }

    #[test]
    fn a_colonist_sent_onto_someone_standing_stops_next_to_them() {
        let (mut sim, [a, b, _]) = three_standing();
        sim.submit(move_to(b, 2, 2));
        sim.run(100);
        assert_eq!(pos(&sim, a), TilePos::new(2, 2));
        let end = pos(&sim, b);
        assert_ne!(end, TilePos::new(2, 2));
        assert!(end.x.abs_diff(2) <= 1 && end.y.abs_diff(2) <= 1, "{end:?}");
    }

    #[test]
    fn dropped_items_are_part_of_the_state() {
        let defs = Defs::builtin();
        let wood = defs.items.id_of("wood").unwrap();
        let map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        let mut sim = MapSim::new(map.clone(), defs.clone(), 1, 1);
        sim.drop_items(TilePos::new(3, 3), wood, 80).unwrap();
        assert_eq!(sim.map().stack(TilePos::new(3, 3)).unwrap().count, 75);
        assert_eq!(sim.map().stack(TilePos::new(3, 2)).unwrap().count, 5);
        assert_ne!(sim.state_hash(), MapSim::new(map, defs, 1, 1).state_hash());
    }

    #[test]
    fn plants_are_part_of_the_state() {
        let defs = Defs::builtin();
        let map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        let mut planted = map.clone();
        planted.set_plant(TilePos::new(3, 3), defs.plants.id_of("tree"));
        assert_ne!(
            MapSim::new(map, defs.clone(), 1, 1).state_hash(),
            MapSim::new(planted, defs, 1, 1).state_hash()
        );
    }

    #[test]
    fn a_line_order_spreads_colonists_along_it_without_crossing() {
        let (mut sim, [a, b, c]) = three_standing();
        sim.submit(Command::MoveLine {
            colonists: vec![c, a, b],
            from: TilePos::new(10, 30),
            to: TilePos::new(18, 30),
        });
        sim.run(600);
        assert_eq!(pos(&sim, a), TilePos::new(10, 30));
        assert_eq!(pos(&sim, b), TilePos::new(14, 30));
        assert_eq!(pos(&sim, c), TilePos::new(18, 30));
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
    fn state_hash_includes_the_tick_the_rng_and_colonists() {
        let mut a = sim();
        let b = sim();
        a.step();
        assert_ne!(a.state_hash(), b.state_hash());
        let other_seed = MapSim::new(TileMap::new(40, 40, SOIL).unwrap(), Defs::builtin(), 43, 1);
        assert_ne!(other_seed.state_hash(), b.state_hash());
        let mut c = sim();
        c.spawn_colonist("Ash", TilePos::new(1, 1));
        assert_ne!(c.state_hash(), b.state_hash());
    }

    #[test]
    fn spawns_colonists_on_the_nearest_passable_tile() {
        let mut sim = sim();
        sim.submit(set(5, 5, DEEP_WATER));
        sim.step();
        let a = sim.spawn_colonist("Ash", TilePos::new(2, 3)).unwrap();
        let b = sim.spawn_colonist("Wren", TilePos::new(5, 5)).unwrap();
        assert_ne!(a, b);
        assert_eq!(pos(&sim, a), TilePos::new(2, 3));
        assert_ne!(pos(&sim, b), TilePos::new(5, 5));
        let b_pos = pos(&sim, b);
        assert!(b_pos.x.abs_diff(5) <= 1 && b_pos.y.abs_diff(5) <= 1);
        let names: Vec<_> = sim.colonists().iter().map(|c| c.name.clone()).collect();
        assert_eq!(names, ["Ash", "Wren"]);
    }

    #[test]
    fn walks_one_soil_tile_every_10_ticks() {
        let mut sim = sim();
        let id = sim.spawn_colonist("Ash", TilePos::new(0, 0)).unwrap();
        sim.submit(move_to(id, 4, 0));
        sim.run(9);
        assert_eq!(pos(&sim, id), TilePos::new(0, 0));
        sim.step();
        assert_eq!(pos(&sim, id), TilePos::new(1, 0));
        sim.run(29);
        assert_eq!(pos(&sim, id), TilePos::new(3, 0));
        sim.step();
        assert_eq!(pos(&sim, id), TilePos::new(4, 0));
        assert!(sim.colonist(id).unwrap().path.is_empty());
    }

    #[test]
    fn sand_is_slower_and_diagonals_are_longer() {
        let mut sim = sim();
        sim.submit(set(1, 0, SAND));
        sim.step();
        let id = sim.spawn_colonist("Ash", TilePos::new(0, 0)).unwrap();
        sim.submit(move_to(id, 1, 0));
        sim.run(12);
        assert_eq!(pos(&sim, id), TilePos::new(0, 0));
        sim.step();
        assert_eq!(pos(&sim, id), TilePos::new(1, 0), "sand: 13 ticks");

        let id = sim.spawn_colonist("Wren", TilePos::new(10, 10)).unwrap();
        sim.submit(move_to(id, 11, 11));
        sim.run(14);
        assert_eq!(pos(&sim, id), TilePos::new(10, 10));
        sim.step();
        assert_eq!(pos(&sim, id), TilePos::new(11, 11), "diagonal: 15 ticks");
    }

    #[test]
    fn unreachable_orders_go_as_close_as_possible() {
        let mut sim = sim();
        for y in 0..40 {
            sim.submit(set(10, y, DEEP_WATER));
        }
        sim.step();
        let id = sim.spawn_colonist("Ash", TilePos::new(5, 5)).unwrap();
        sim.submit(move_to(id, 20, 5));
        sim.run(100);
        assert_eq!(pos(&sim, id), TilePos::new(9, 5));
    }

    #[test]
    fn re_routes_when_the_way_is_blocked() {
        let mut sim = sim();
        let id = sim.spawn_colonist("Ash", TilePos::new(0, 5)).unwrap();
        sim.submit(move_to(id, 10, 5));
        sim.run(20);
        assert_eq!(pos(&sim, id), TilePos::new(2, 5));
        sim.submit(set(3, 5, DEEP_WATER));
        sim.submit(set(3, 4, DEEP_WATER));
        sim.submit(set(3, 6, DEEP_WATER));
        sim.run(200);
        assert_eq!(pos(&sim, id), TilePos::new(10, 5));
    }

    #[test]
    fn a_new_order_replaces_the_old_one() {
        let mut sim = sim();
        let id = sim.spawn_colonist("Ash", TilePos::new(5, 5)).unwrap();
        sim.submit(move_to(id, 15, 5));
        sim.run(20);
        sim.submit(move_to(id, 5, 5));
        sim.run(100);
        assert_eq!(pos(&sim, id), TilePos::new(5, 5));
    }

    fn big_sim() -> MapSim {
        MapSim::new(
            TileMap::new(200, 200, SOIL).unwrap(),
            Defs::builtin(),
            42,
            1,
        )
    }

    #[test]
    fn the_path_budget_is_5000_tiles_a_tick() {
        assert_eq!(PATH_BUDGET, 5_000);
    }

    #[test]
    fn long_orders_start_walking_before_the_search_finishes() {
        let mut sim = big_sim();
        sim.set_path_budget(50);
        let id = sim.spawn_colonist("Ash", TilePos::new(5, 100)).unwrap();
        sim.submit(move_to(id, 190, 100));
        sim.step();
        let colonist = sim.colonist(id).unwrap();
        assert!(colonist.searching);
        assert!(!colonist.path.is_empty());
        sim.run(9);
        assert_eq!(pos(&sim, id), TilePos::new(6, 100));
        sim.run(2_000);
        assert_eq!(pos(&sim, id), TilePos::new(190, 100));
        assert!(!sim.colonist(id).unwrap().searching);
    }

    #[test]
    fn the_budget_goes_to_the_oldest_search_first() {
        let mut sim = big_sim();
        sim.set_path_budget(50);
        let a = sim.spawn_colonist("Ash", TilePos::new(5, 50)).unwrap();
        let b = sim.spawn_colonist("Wren", TilePos::new(5, 150)).unwrap();
        sim.submit(move_to(a, 190, 50));
        sim.submit(move_to(b, 190, 150));
        sim.step();
        assert!(!sim.colonist(a).unwrap().path.is_empty());
        let waiting = sim.colonist(b).unwrap();
        assert!(waiting.searching);
        assert!(waiting.path.is_empty());
    }

    #[test]
    fn walks_back_when_the_first_guess_was_wrong() {
        // A wall with a gap only at the bottom: the first guesses head
        // straight for the wall.
        let mut sim = MapSim::new(TileMap::new(60, 30, SOIL).unwrap(), Defs::builtin(), 42, 1);
        for y in 0..26 {
            sim.submit(set(30, y, DEEP_WATER));
        }
        sim.step();
        // A small budget keeps the search running while it walks.
        sim.set_path_budget(5);
        let id = sim.spawn_colonist("Ash", TilePos::new(20, 5)).unwrap();
        sim.submit(move_to(id, 40, 5));
        let mut furthest_right_while_searching = 0;
        for _ in 0..3_000 {
            sim.step();
            let colonist = sim.colonist(id).unwrap();
            assert!(
                sim.map().terrain(colonist.pos) != Some(DEEP_WATER),
                "walked into water at {:?}",
                colonist.pos
            );
            if colonist.searching {
                furthest_right_while_searching = furthest_right_while_searching.max(colonist.pos.x);
            }
        }
        assert!(
            furthest_right_while_searching >= 26,
            "{furthest_right_while_searching}"
        );
        assert_eq!(pos(&sim, id), TilePos::new(40, 5));
    }

    #[test]
    fn orders_for_unknown_colonists_are_ignored() {
        let mut sim = sim();
        sim.submit(move_to(ColonistId(99), 1, 1));
        sim.step();
        assert_eq!(sim.tick(), 1);
    }

    #[test]
    fn starting_colonists_stand_on_dry_ground() {
        let mut sim = sim();
        let shallow = Defs::builtin().terrain.id_of("shallow_water").unwrap();
        for y in 17..=23 {
            for x in 17..=23 {
                sim.submit(set(x, y, shallow));
            }
        }
        sim.step();
        sim.spawn_starting_colonists(3);
        for colonist in sim.colonists() {
            assert_ne!(
                sim.map().terrain(colonist.pos),
                Some(shallow),
                "{} is in the water at {:?}",
                colonist.name,
                colonist.pos
            );
        }
    }

    #[test]
    fn starting_colonists_are_named_and_near_the_center() {
        let mut sim = sim();
        let ids = sim.spawn_starting_colonists(3);
        assert_eq!(ids.len(), 3);
        let colonists = sim.colonists();
        let mut names: Vec<_> = colonists.iter().map(|c| c.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 3, "{names:?}");
        for colonist in &colonists {
            assert!(colonist.pos.x.abs_diff(20) <= 2 && colonist.pos.y.abs_diff(20) <= 2);
        }
    }
}
