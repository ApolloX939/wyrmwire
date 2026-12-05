//! Saving and loading a map's whole state, so a loaded map runs exactly as
//! if it had never stopped: tiles, tick, random numbers, colonists with
//! their routes and searches, and commands not yet applied.
//!
//! The state is split the way the store keeps it: the map's chunks and its
//! colonists as separate records, so a save can write only what changed,
//! and the rest in one record. Each record is a format version byte, then
//! the encoded data.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use wyrmwire_protocol::{Run, WireChunk, WireMark, WireStack, decode, encode};

use crate::colonist::{Name, PathQueue, Position, Walker};
use crate::data::Defs;
use crate::item::Stack;
use crate::map::{ChunkPos, TileMap, TilePos};
use crate::map_sim::{ColonistId, Command, MapRng, MapSim, NextColonistId, PendingCommands, Tick};
use crate::net::{decode_chunk, wire_chunk};
use crate::path::{Search, SearchRecord};
use crate::rng::SimRng;
use crate::terrain::TerrainId;
use crate::work::{Job, WORK_TYPES, WorkState, Worker};

/// The record format this build writes and reads.
pub const SAVE_VERSION: u8 = 5;

/// A map's saved state, or the part of it that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapSave {
    pub width: u32,
    pub height: u32,
    pub tick: u64,
    /// Everything else: random numbers, the next colonist id, commands not
    /// yet applied, and the path search queue.
    pub state: Vec<u8>,
    /// Chunks: every one when loading or in a map's first save, otherwise
    /// those changed since the last save.
    pub chunks: Vec<(ChunkPos, Vec<u8>)>,
    /// Every colonist, by id.
    pub colonists: Vec<(u32, Vec<u8>)>,
}

/// Why a save couldn't be loaded.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SaveError {
    #[error("the save is from a newer or unknown format (version {0})")]
    UnknownVersion(u8),
    #[error(
        "the save is from an older format (version {0}) this build can't read; clear the world to start a new one"
    )]
    OldVersion(u8),
    #[error("the save is damaged: {0}")]
    Damaged(String),
    #[error("the save has no chunk ({x}, {y})")]
    MissingChunk { x: u32, y: u32 },
}

/// The map's state besides its chunks and colonists.
#[derive(Serialize, Deserialize)]
struct StateRecord {
    rng: SimRng,
    next_colonist_id: u32,
    /// Commands not yet applied, in the order they arrived.
    pending: Vec<Command>,
    /// Colonists with a search running, oldest first.
    path_queue: Vec<ColonistId>,
    numbered_priorities: bool,
    /// Work done on targets, in ticks.
    work_progress: Vec<(TilePos, u32)>,
    /// Targets waiting for room for their items, until a tick.
    blocked: Vec<(TilePos, u64)>,
    work_version: u64,
}

/// One chunk's layers, run-length encoded as on the wire.
#[derive(Serialize, Deserialize)]
struct ChunkRecord {
    terrain: Vec<Run>,
    plants: Vec<Run>,
    items: Vec<WireStack>,
    marks: Vec<WireMark>,
    zones: Vec<Run>,
}

#[derive(Serialize, Deserialize)]
struct ColonistRecord {
    name: String,
    pos: TilePos,
    ticks_per_tile: u32,
    target: Option<TilePos>,
    path: Vec<TilePos>,
    progress: u32,
    search: Option<SearchRecord>,
    trail: Vec<TilePos>,
    priorities: [u8; WORK_TYPES],
    job: Option<Job>,
    searched: Option<u64>,
    carrying: Option<Stack>,
    haul_from: Option<TilePos>,
}

impl MapSim {
    /// The state to save: the chunks changed since the last call (all of
    /// them the first time), and everything else.
    pub fn take_save(&mut self) -> MapSave {
        let unsaved = self.world.resource_mut::<TileMap>().take_unsaved_chunks();
        let map = self.map();
        let (width, height) = (map.width(), map.height());
        let chunks = unsaved
            .into_iter()
            .map(|pos| {
                let chunk = wire_chunk(map, pos);
                let saved = ChunkRecord {
                    terrain: chunk.terrain,
                    plants: chunk.plants,
                    items: chunk.items,
                    marks: chunk.marks,
                    zones: chunk.zones,
                };
                (pos, record(&saved))
            })
            .collect();
        let work = self.world.resource::<WorkState>();
        let state = record(&StateRecord {
            rng: self.world.resource::<MapRng>().0.clone(),
            next_colonist_id: self.world.resource::<NextColonistId>().0,
            pending: self.world.resource::<PendingCommands>().0.clone(),
            path_queue: self
                .world
                .resource::<PathQueue>()
                .0
                .iter()
                .copied()
                .collect(),
            numbered_priorities: work.numbered,
            work_progress: work
                .progress
                .iter()
                .map(|(&pos, &done)| (pos, done))
                .collect(),
            blocked: work
                .blocked
                .iter()
                .map(|(&pos, &until)| (pos, until))
                .collect(),
            work_version: work.version,
        });
        let mut colonists: Vec<(u32, Vec<u8>)> = self
            .world
            .query::<(&ColonistId, &Name, &Position, &Walker, &Worker)>()
            .iter(&self.world)
            .map(|(id, name, position, walker, worker)| {
                let colonist = ColonistRecord {
                    name: name.0.clone(),
                    pos: position.0,
                    ticks_per_tile: walker.ticks_per_tile,
                    target: walker.target,
                    path: walker.path.iter().copied().collect(),
                    progress: walker.progress,
                    search: walker.search.as_ref().map(|search| search.record()),
                    trail: walker.trail.clone(),
                    priorities: worker.priorities,
                    job: worker.job,
                    searched: worker.searched,
                    carrying: worker.carrying,
                    haul_from: worker.haul_from,
                };
                (id.0, record(&colonist))
            })
            .collect();
        colonists.sort_by_key(|(id, _)| *id);
        MapSave {
            width,
            height,
            tick: self.tick(),
            state,
            chunks,
            colonists,
        }
    }

    /// A map from a complete save.
    pub fn load(save: &MapSave, defs: Defs) -> Result<Self, SaveError> {
        let map = load_map(save, &defs)?;
        let state: StateRecord = read(&save.state)?;
        let (width, height) = (map.width(), map.height());
        let mut sim = MapSim::new(map, defs, 0, 0);
        let world = &mut sim.world;
        world.insert_resource(Tick(save.tick));
        world.insert_resource(MapRng(state.rng));
        world.insert_resource(NextColonistId(state.next_colonist_id));
        world.insert_resource(PendingCommands(state.pending));
        world.insert_resource(PathQueue(state.path_queue.into()));
        world.insert_resource(WorkState {
            numbered: state.numbered_priorities,
            progress: state.work_progress.into_iter().collect(),
            blocked: state.blocked.into_iter().collect(),
            version: state.work_version,
            progress_changed: Default::default(),
        });
        for (id, bytes) in &save.colonists {
            let colonist: ColonistRecord = read(bytes)?;
            let map = world.resource::<TileMap>();
            if !map.contains(colonist.pos) {
                return Err(SaveError::Damaged(format!("colonist {id} is off the map")));
            }
            let search = match colonist.search {
                Some(record) => Some(Box::new(
                    Search::from_record(record, width, height).ok_or_else(|| {
                        SaveError::Damaged(format!(
                            "colonist {id}'s path search doesn't fit the map"
                        ))
                    })?,
                )),
                None => None,
            };
            world.spawn((
                ColonistId(*id),
                Name(colonist.name),
                Position(colonist.pos),
                Walker {
                    ticks_per_tile: colonist.ticks_per_tile,
                    target: colonist.target,
                    path: colonist.path.into(),
                    progress: colonist.progress,
                    search,
                    trail: colonist.trail,
                },
                Worker {
                    priorities: colonist.priorities,
                    job: colonist.job,
                    searched: colonist.searched,
                    carrying: colonist.carrying,
                    haul_from: colonist.haul_from,
                },
            ));
        }
        Ok(sim)
    }
}

/// The map from a save's chunks, which must all be there once.
fn load_map(save: &MapSave, defs: &Defs) -> Result<TileMap, SaveError> {
    let damaged = |err: &dyn std::fmt::Display| SaveError::Damaged(err.to_string());
    let mut map =
        TileMap::new(save.width, save.height, TerrainId(0)).map_err(|err| damaged(&err))?;
    let (wide, high) = (map.chunks_wide(), map.chunks_high());
    let mut seen = vec![false; wide as usize * high as usize];
    for (pos, bytes) in &save.chunks {
        let saved: ChunkRecord = read(bytes)?;
        let chunk = WireChunk {
            x: pos.x,
            y: pos.y,
            terrain: saved.terrain,
            plants: saved.plants,
            items: saved.items,
            marks: saved.marks,
            zones: saved.zones,
        };
        let (pos, tiles) = decode_chunk(wide, high, &chunk, defs).map_err(|err| damaged(&err))?;
        let index = (pos.y * wide + pos.x) as usize;
        if std::mem::replace(&mut seen[index], true) {
            return Err(SaveError::Damaged(format!(
                "chunk ({}, {}) is saved twice",
                pos.x, pos.y
            )));
        }
        map.replace_chunk(pos, tiles);
    }
    if let Some(index) = seen.iter().position(|&s| !s) {
        let index = index as u32;
        return Err(SaveError::MissingChunk {
            x: index % wide,
            y: index / wide,
        });
    }
    map.forget_changes();
    Ok(map)
}

/// A record: the format version, then the encoded value.
fn record<T: Serialize>(value: &T) -> Vec<u8> {
    let mut bytes = vec![SAVE_VERSION];
    bytes.extend(encode(value));
    bytes
}

fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, SaveError> {
    match bytes.split_first() {
        Some((&SAVE_VERSION, rest)) => {
            decode(rest).map_err(|err| SaveError::Damaged(err.to_string()))
        }
        Some((&version, _)) if version < SAVE_VERSION => Err(SaveError::OldVersion(version)),
        Some((&version, _)) => Err(SaveError::UnknownVersion(version)),
        None => Err(SaveError::Damaged("an empty record".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Defs;
    use crate::map::TilePos;
    use crate::map_sim::Command;
    use crate::mapgen::{MapGenSettings, MapGenerator};
    use crate::terrain::TerrainId;
    use crate::work::{MarkTool, WorkType};

    const SIDE: u32 = 120;

    /// A generated map with colonists sent far away on a small search
    /// budget, so their searches take many ticks.
    fn busy_sim() -> MapSim {
        let defs = Defs::builtin();
        let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
            .unwrap()
            .generate(SIDE, SIDE, 11)
            .unwrap();
        let mut sim = MapSim::new(map, defs, 11, 0);
        sim.set_path_budget(150);
        sim.spawn_starting_colonists(5);
        for (i, colonist) in sim.colonists().into_iter().enumerate() {
            let far = if i % 2 == 0 { 3 } else { SIDE as i32 - 4 };
            sim.submit(Command::MoveTo {
                colonist: colonist.id,
                target: TilePos::new(far, (i as i32 * 23) % SIDE as i32),
            });
        }
        sim.run(4);
        sim
    }

    fn loaded(save: &MapSave) -> MapSim {
        let mut sim = MapSim::load(save, Defs::builtin()).unwrap();
        sim.set_path_budget(150);
        sim
    }

    #[test]
    fn a_loaded_map_runs_exactly_like_the_original() {
        let mut original = busy_sim();
        assert!(original.colonists().iter().any(|c| c.searching));
        let first = original.colonists()[0].id;
        // An order that arrived but isn't applied yet.
        original.submit(Command::MoveTo {
            colonist: first,
            target: TilePos::new(60, 60),
        });
        let mut copy = loaded(&original.take_save());
        assert_eq!(copy.tick(), original.tick());
        assert_eq!(copy.state_hash(), original.state_hash());
        for _ in 0..400 {
            original.step();
            copy.step();
            assert_eq!(copy.colonists(), original.colonists());
            assert_eq!(copy.state_hash(), original.state_hash());
        }
    }

    #[test]
    fn work_in_progress_is_saved_exactly() {
        let defs = Defs::builtin();
        let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
            .unwrap()
            .generate(SIDE, SIDE, 11)
            .unwrap();
        let mut original = MapSim::new(map, defs, 11, 0);
        original.spawn_starting_colonists(5);
        let first = original.colonists()[0].id;
        original.submit(Command::SetNumberedPriorities(true));
        original.submit(Command::SetPriority {
            colonist: first,
            work: WorkType::Chopping,
            priority: 1,
        });
        for tool in [MarkTool::Mine, MarkTool::Chop] {
            original.submit(Command::Mark {
                from: TilePos::new(0, 0),
                to: TilePos::new(SIDE as i32 - 1, SIDE as i32 - 1),
                tool,
            });
        }
        original.run(300);
        assert!(original.colonists().iter().any(|c| c.job.is_some()));
        let mut copy = MapSim::load(&original.take_save(), Defs::builtin()).unwrap();
        assert_eq!(copy.state_hash(), original.state_hash());
        assert!(copy.numbered_priorities());
        for _ in 0..600 {
            original.step();
            copy.step();
            assert_eq!(copy.colonists(), original.colonists());
            assert_eq!(copy.state_hash(), original.state_hash());
        }
    }

    #[test]
    fn hauling_is_saved_exactly() {
        let defs = Defs::builtin();
        let wood = defs.items.id_of("wood").unwrap();
        let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
            .unwrap()
            .generate(SIDE, SIDE, 11)
            .unwrap();
        let mut original = MapSim::new(map, defs, 11, 0);
        original.spawn_starting_colonists(3);
        let home = original.colonists()[0].pos;
        let at = |dx: i32, dy: i32| TilePos::new(home.x + dx, home.y + dy);
        original.submit(Command::Zone {
            from: at(-2, -2),
            to: at(2, 2),
            add: true,
        });
        for dx in [-12, 12] {
            for dy in [-3, 0, 3] {
                let _ = original.drop_items(at(dx, dy), wood, 40);
            }
        }
        original.submit(Command::Mark {
            from: at(-15, -15),
            to: at(15, 15),
            tool: MarkTool::Haul,
        });
        let mut ticks = 0;
        while !original.colonists().iter().any(|c| c.carrying.is_some()) {
            original.step();
            ticks += 1;
            assert!(ticks < 500, "nobody picked anything up");
        }
        original.run(3);
        let mut copy = MapSim::load(&original.take_save(), Defs::builtin()).unwrap();
        assert_eq!(copy.state_hash(), original.state_hash());
        assert_eq!(copy.colonists(), original.colonists());
        for _ in 0..400 {
            original.step();
            copy.step();
            assert_eq!(copy.colonists(), original.colonists());
            assert_eq!(copy.state_hash(), original.state_hash());
        }
        assert!(copy.map().zoned(home));
    }

    #[test]
    fn stacks_of_items_are_saved() {
        let defs = Defs::builtin();
        let stack = crate::item::Stack {
            item: defs.items.id_of("stone").unwrap(),
            count: 75,
        };
        let mut map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        map.set_stack(TilePos::new(35, 2), Some(stack));
        let mut sim = MapSim::new(map, defs.clone(), 42, 1);
        let loaded = MapSim::load(&sim.take_save(), defs).unwrap();
        assert_eq!(loaded.map().stack(TilePos::new(35, 2)), Some(stack));
        assert_eq!(loaded.state_hash(), sim.state_hash());
    }

    #[test]
    fn plants_are_saved() {
        let defs = Defs::builtin();
        let tree = defs.plants.id_of("tree");
        let mut map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        map.set_plant(TilePos::new(35, 2), tree);
        let mut sim = MapSim::new(map, defs.clone(), 42, 1);
        let loaded = MapSim::load(&sim.take_save(), defs).unwrap();
        assert_eq!(loaded.map().plant(TilePos::new(35, 2)), tree);
        assert_eq!(loaded.map().plant(TilePos::new(34, 2)), None);
        assert_eq!(loaded.state_hash(), sim.state_hash());
    }

    #[test]
    fn the_first_save_has_every_chunk_and_later_ones_only_changes() {
        let mut sim = busy_sim();
        let first = sim.take_save();
        assert_eq!(first.chunks.len(), 16);
        assert_eq!(first.colonists.len(), 5);

        let tile = TilePos::new(70, 40);
        let other = TerrainId(if sim.map().terrain(tile) == Some(TerrainId(3)) {
            0
        } else {
            3
        });
        sim.submit(Command::SetTerrain {
            pos: tile,
            terrain: other,
        });
        sim.step();
        // Tick updates take their own changes; saves keep theirs.
        sim.tick_update();
        let later = sim.take_save();
        let positions: Vec<ChunkPos> = later.chunks.iter().map(|(pos, _)| *pos).collect();
        assert_eq!(positions, [ChunkPos { x: 2, y: 1 }]);
        assert_eq!(later.colonists.len(), 5);
        assert!(sim.take_save().chunks.is_empty());
    }

    /// The records' bytes don't change by accident (for example with a
    /// dependency update), or older saves would stop loading. A deliberate
    /// change needs a new [`SAVE_VERSION`].
    #[test]
    fn the_record_format_is_stable() {
        let mut sim = MapSim::new(
            TileMap::new(40, 40, TerrainId(0)).unwrap(),
            Defs::builtin(),
            42,
            1,
        );
        let id = sim.spawn_colonist("Ash", TilePos::new(2, 3)).unwrap();
        sim.submit(Command::MoveTo {
            colonist: id,
            target: TilePos::new(5, 3),
        });
        sim.submit(Command::SetNumberedPriorities(true));
        sim.submit(Command::SetPriority {
            colonist: id,
            work: WorkType::Hauling,
            priority: 2,
        });
        sim.step();
        sim.submit(Command::SetTerrain {
            pos: TilePos::new(1, 1),
            terrain: TerrainId(3),
        });
        let save = sim.take_save();
        assert_eq!(
            save.state,
            [
                5, 0, 147, 196, 232, 240, 151, 231, 146, 207, 218, 171, 186, 219, 254, 197, 137,
                153, 215, 251, 2, 1, 1, 0, 2, 2, 3, 0, 1, 0, 0, 2
            ]
        );
        assert_eq!(
            save.colonists[0].1,
            [
                5, 0, 3, 65, 115, 104, 4, 6, 10, 1, 10, 6, 3, 6, 6, 8, 6, 10, 6, 144, 78, 0, 0, 3,
                3, 2, 0, 0, 0, 0
            ]
        );
        // A chunk of soil without plants or items: one run of 1,024 tiles
        // for each layer, no stacks, no marks, and no zone (one run).
        assert_eq!(
            save.chunks[1].1,
            [5, 0, 1, 0, 128, 8, 1, 0, 128, 8, 0, 0, 1, 0, 128, 8]
        );
    }

    #[test]
    fn a_save_from_another_version_or_with_chunks_missing_is_refused() {
        let mut sim = busy_sim();
        let save = sim.take_save();

        let mut missing = save.clone();
        missing.chunks.pop();
        assert_eq!(
            MapSim::load(&missing, Defs::builtin()).err(),
            Some(SaveError::MissingChunk { x: 3, y: 3 })
        );

        let mut newer = save.clone();
        newer.colonists[0].1[0] = SAVE_VERSION + 1;
        assert_eq!(
            MapSim::load(&newer, Defs::builtin()).err(),
            Some(SaveError::UnknownVersion(SAVE_VERSION + 1))
        );

        let mut older = save.clone();
        older.state[0] = SAVE_VERSION - 1;
        assert_eq!(
            MapSim::load(&older, Defs::builtin()).err(),
            Some(SaveError::OldVersion(SAVE_VERSION - 1))
        );

        let mut damaged = save;
        damaged.state.truncate(3);
        assert!(matches!(
            MapSim::load(&damaged, Defs::builtin()),
            Err(SaveError::Damaged(_))
        ));
    }
}
