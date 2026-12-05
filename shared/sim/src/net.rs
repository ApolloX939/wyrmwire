//! Conversions between the sim and the network messages: snapshots and
//! tick updates from a map, commands from players, and a client's copy of
//! the map rebuilt from what the server sent.

use bevy_ecs::prelude::*;
use thiserror::Error;
use wyrmwire_protocol::{
    ChunkError, MapSnapshot, NO_PLANT, TickUpdate, Tile, WireCarry, WireChunk, WireColonist,
    WireCommand, WireJob, WireMark, WireMotion, WireProgress, WireStack, WireTool, to_runs,
};

use crate::colonist::{Name, Position, Walker};
use crate::data::Defs;
use crate::item::{ItemId, Stack};
use crate::map::{CHUNK_TILES, ChunkLayers, ChunkPos, MapError, TileMap, TilePos};
use crate::map_sim::{ColonistId, ColonistView, Command, MapSim};
use crate::plant::PlantId;
use crate::terrain::TerrainId;
use crate::work::{Job, MAX_PRIORITY, Mark, MarkTool, WORK_TYPES, WorkState, WorkType, Worker};

/// Why a message from the network was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NetError {
    #[error("bad map: {0}")]
    Map(#[from] MapError),
    #[error("bad chunk: {0}")]
    Chunk(#[from] ChunkError),
    #[error("expected {expected} chunks, got {got}")]
    WrongChunkCount { expected: u64, got: u64 },
    #[error("chunk ({x}, {y}) sent twice")]
    DuplicateChunk { x: u32, y: u32 },
    #[error("chunk ({x}, {y}) is past the map's edge")]
    ChunkOffMap { x: u32, y: u32 },
    #[error("unknown terrain {0}")]
    UnknownTerrain(u16),
    #[error("unknown plant {0}")]
    UnknownPlant(u16),
    #[error("unknown item {0}")]
    UnknownItem(u16),
    #[error("bad stack of items at tile {0} of a chunk")]
    BadStack(u16),
    #[error("bad work mark at tile {0} of a chunk")]
    BadMark(u16),
    #[error("bad stockpile zone value {0} in a chunk")]
    BadZone(u16),
    #[error("colonist {0} has bad work priorities or job")]
    BadColonist(u32),
    #[error("unknown work type {0}")]
    UnknownWork(u8),
    #[error("priority {0} is above {MAX_PRIORITY}")]
    BadPriority(u8),
    #[error("unknown colonist {0}")]
    UnknownColonist(u32),
    #[error("colonist {0} given twice")]
    RepeatedColonist(u32),
    #[error("colonist {0} moved further along its path than it has")]
    PathOutOfStep(u32),
}

impl From<TilePos> for Tile {
    fn from(pos: TilePos) -> Self {
        Self { x: pos.x, y: pos.y }
    }
}

impl From<Tile> for TilePos {
    fn from(tile: Tile) -> Self {
        Self::new(tile.x, tile.y)
    }
}

impl From<ColonistView> for WireColonist {
    fn from(view: ColonistView) -> Self {
        Self {
            id: view.id.0,
            name: view.name,
            tile: view.pos.into(),
            path: view.path.into_iter().map(Tile::from).collect(),
            progress: view.progress,
            step_need: view.step_need,
            searching: view.searching,
            priorities: view.priorities.to_vec(),
            job: view.job.map(|job| WireJob {
                work: job.work as u8,
                target: job.target.into(),
            }),
            carrying: view.carrying.map(|stack| WireCarry {
                item: stack.item.0,
                count: stack.count,
            }),
        }
    }
}

impl From<&ColonistView> for WireMotion {
    fn from(view: &ColonistView) -> Self {
        Self {
            id: view.id.0,
            tile: view.pos.into(),
            path_left: view.path.len() as u32,
            progress: view.progress,
            step_need: view.step_need,
            searching: view.searching,
        }
    }
}

impl ColonistView {
    /// Moves this copy of a colonist along its path. Changes nothing if
    /// the motion is for another colonist or doesn't fit the path.
    pub fn apply_motion(&mut self, motion: &WireMotion) -> Result<(), NetError> {
        if motion.id != self.id.0 {
            return Err(NetError::UnknownColonist(motion.id));
        }
        let left = motion.path_left as usize;
        let Some(walked) = self.path.len().checked_sub(left) else {
            return Err(NetError::PathOutOfStep(motion.id));
        };
        self.path.drain(..walked);
        self.pos = motion.tile.into();
        self.progress = motion.progress;
        self.step_need = motion.step_need;
        self.searching = motion.searching;
        Ok(())
    }
}

impl TryFrom<WireColonist> for ColonistView {
    type Error = NetError;

    /// Refuses priorities that aren't one per work type and 0 to
    /// [`MAX_PRIORITY`], jobs of unknown work, and carrying nothing. (The
    /// carried item isn't checked here: that needs the definitions.)
    fn try_from(wire: WireColonist) -> Result<Self, NetError> {
        let bad = NetError::BadColonist(wire.id);
        let priorities: [u8; WORK_TYPES] = wire.priorities.try_into().map_err(|_| bad.clone())?;
        if priorities.iter().any(|&p| p > MAX_PRIORITY) {
            return Err(bad);
        }
        let job = match wire.job {
            Some(job) => Some(Job {
                work: WorkType::from_index(usize::from(job.work)).ok_or(bad)?,
                target: job.target.into(),
            }),
            None => None,
        };
        let carrying = match wire.carrying {
            Some(carry) if carry.count == 0 => return Err(NetError::BadColonist(wire.id)),
            Some(carry) => Some(Stack {
                item: ItemId(carry.item),
                count: carry.count,
            }),
            None => None,
        };
        Ok(Self {
            id: ColonistId(wire.id),
            name: wire.name,
            pos: wire.tile.into(),
            path: wire.path.into_iter().map(TilePos::from).collect(),
            searching: wire.searching,
            progress: wire.progress,
            step_need: wire.step_need,
            priorities,
            job,
            carrying,
        })
    }
}

/// Colonists that are new or have a new name, route, job, or priorities
/// since the last update. They're sent in full.
type NewOrRerouted = Or<(
    Added<ColonistId>,
    Changed<Name>,
    Changed<Walker>,
    Changed<Worker>,
)>;

impl MapSim {
    /// The whole map and every colonist, for a player joining.
    pub fn snapshot(&self) -> MapSnapshot {
        let map = self.map();
        MapSnapshot {
            tick: self.tick(),
            width: map.width(),
            height: map.height(),
            chunks: (0..map.chunks_high())
                .flat_map(|y| (0..map.chunks_wide()).map(move |x| ChunkPos { x, y }))
                .map(|pos| wire_chunk(map, pos))
                .collect(),
            colonists: self
                .colonists()
                .into_iter()
                .map(WireColonist::from)
                .collect(),
            numbered_priorities: self.numbered_priorities(),
            work_progress: self
                .world
                .resource::<WorkState>()
                .progress
                .iter()
                .map(|(&tile, &done)| WireProgress {
                    tile: tile.into(),
                    done,
                })
                .collect(),
        }
    }

    /// What changed since the last update (or since the sim was made): the
    /// chunks with changed terrain and the colonists that changed, in full.
    pub fn tick_update(&mut self) -> TickUpdate {
        let changed_chunks = self.world.resource_mut::<TileMap>().take_changed_chunks();
        let map = self.map();
        let chunks = changed_chunks
            .into_iter()
            .map(|pos| wire_chunk(map, pos))
            .collect();
        let mut full: Vec<ColonistId> = self
            .world
            .query_filtered::<&ColonistId, NewOrRerouted>()
            .iter(&self.world)
            .copied()
            .collect();
        full.sort();
        let mut moved: Vec<ColonistId> = self
            .world
            .query_filtered::<&ColonistId, Changed<Position>>()
            .iter(&self.world)
            .copied()
            .collect();
        moved.sort();
        let mut colonists = Vec::new();
        let mut motion = Vec::new();
        for view in self.colonists() {
            if full.binary_search(&view.id).is_ok() {
                colonists.push(WireColonist::from(view));
            } else if !view.path.is_empty() || moved.binary_search(&view.id).is_ok() {
                motion.push(WireMotion::from(&view));
            }
        }
        self.world.clear_trackers();
        let mut work = self.world.resource_mut::<WorkState>();
        let changed = std::mem::take(&mut work.progress_changed);
        let work_progress = changed
            .into_iter()
            .map(|tile| WireProgress {
                tile: tile.into(),
                done: work.progress.get(&tile).copied().unwrap_or(0),
            })
            .collect();
        TickUpdate {
            tick: self.tick(),
            chunks,
            colonists,
            motion,
            // Colonists can't be removed yet.
            removed_colonists: Vec::new(),
            numbered_priorities: self.numbered_priorities(),
            work_progress,
        }
    }

    /// Checks a player's command and queues it for the next tick.
    pub fn submit_wire(&mut self, command: WireCommand) -> Result<(), NetError> {
        let command = match command {
            WireCommand::SetTerrain { tile, terrain } => {
                if usize::from(terrain) >= self.terrain_defs().len() {
                    return Err(NetError::UnknownTerrain(terrain));
                }
                Command::SetTerrain {
                    pos: tile.into(),
                    terrain: TerrainId(terrain),
                }
            }
            WireCommand::MoveTo { colonist, target } => Command::MoveTo {
                colonist: self.known_colonist(colonist)?,
                target: target.into(),
            },
            WireCommand::Mark { from, to, tool } => Command::Mark {
                from: from.into(),
                to: to.into(),
                tool: match tool {
                    WireTool::Mine => MarkTool::Mine,
                    WireTool::Chop => MarkTool::Chop,
                    WireTool::Cancel => MarkTool::Cancel,
                    WireTool::Haul => MarkTool::Haul,
                },
            },
            WireCommand::SetPriority {
                colonist,
                work,
                priority,
            } => {
                let work =
                    WorkType::from_index(usize::from(work)).ok_or(NetError::UnknownWork(work))?;
                if priority > MAX_PRIORITY {
                    return Err(NetError::BadPriority(priority));
                }
                Command::SetPriority {
                    colonist: self.known_colonist(colonist)?,
                    work,
                    priority,
                }
            }
            WireCommand::SetNumberedPriorities { numbered } => {
                Command::SetNumberedPriorities(numbered)
            }
            WireCommand::Zone { from, to, add } => Command::Zone {
                from: from.into(),
                to: to.into(),
                add,
            },
            WireCommand::MoveLine {
                colonists,
                from,
                to,
            } => {
                let mut ids = Vec::with_capacity(colonists.len());
                for colonist in colonists {
                    let id = self.known_colonist(colonist)?;
                    if ids.contains(&id) {
                        return Err(NetError::RepeatedColonist(colonist));
                    }
                    ids.push(id);
                }
                Command::MoveLine {
                    colonists: ids,
                    from: from.into(),
                    to: to.into(),
                }
            }
        };
        self.submit(command);
        Ok(())
    }

    /// The colonist with this wire id, if there is one.
    fn known_colonist(&mut self, colonist: u32) -> Result<ColonistId, NetError> {
        let id = ColonistId(colonist);
        let known = self
            .world
            .query::<&ColonistId>()
            .iter(&self.world)
            .any(|&c| c == id);
        if known {
            Ok(id)
        } else {
            Err(NetError::UnknownColonist(colonist))
        }
    }
}

pub(crate) fn wire_chunk(map: &TileMap, pos: ChunkPos) -> WireChunk {
    let chunk = map.chunk(pos).expect("chunk is on the map");
    let terrain: Vec<u16> = chunk.tiles().iter().map(|t| t.0).collect();
    let plants: Vec<u16> = chunk
        .plants()
        .iter()
        .map(|plant| plant.map_or(NO_PLANT, |p| p.0 + 1))
        .collect();
    let items = chunk
        .stacks()
        .iter()
        .enumerate()
        .filter_map(|(index, stack)| {
            stack.map(|stack| WireStack {
                index: index as u16,
                item: stack.item.0,
                count: stack.count,
            })
        })
        .collect();
    let zones: Vec<u16> = map
        .chunk(pos)
        .expect("chunk is on the map")
        .zones()
        .iter()
        .map(|&zoned| u16::from(zoned))
        .collect();
    let mut chunk = WireChunk::new(pos.x, pos.y, &terrain, &plants, items);
    chunk.zones = to_runs(&zones);
    chunk.marks = map
        .chunk_marks(pos)
        .into_iter()
        .map(|(index, mark)| WireMark {
            index,
            mark: mark as u8,
        })
        .collect();
    chunk
}

impl TileMap {
    /// A client's copy of the map from a snapshot. Every chunk must be sent
    /// exactly once.
    pub fn from_snapshot(snapshot: &MapSnapshot, defs: &Defs) -> Result<Self, NetError> {
        let (wide, high) = Self::chunks_for(snapshot.width, snapshot.height)?;
        let expected = u64::from(wide) * u64::from(high);
        let got = snapshot.chunks.len() as u64;
        if got != expected {
            return Err(NetError::WrongChunkCount { expected, got });
        }
        let mut seen = vec![false; expected as usize];
        let mut decoded = Vec::with_capacity(snapshot.chunks.len());
        for chunk in &snapshot.chunks {
            let (pos, tiles) = decode_chunk(wide, high, chunk, defs)?;
            let index = (pos.y * wide + pos.x) as usize;
            if std::mem::replace(&mut seen[index], true) {
                return Err(NetError::DuplicateChunk { x: pos.x, y: pos.y });
            }
            decoded.push((pos, tiles));
        }
        let mut map = Self::new(snapshot.width, snapshot.height, TerrainId(0))?;
        for (pos, tiles) in decoded {
            map.replace_chunk(pos, tiles);
        }
        map.take_changed_chunks();
        Ok(map)
    }

    /// Replaces a chunk with one from a tick update. Changes nothing if the
    /// chunk is refused.
    pub fn apply_chunk(&mut self, chunk: &WireChunk, defs: &Defs) -> Result<(), NetError> {
        let (pos, tiles) = decode_chunk(self.chunks_wide(), self.chunks_high(), chunk, defs)?;
        self.replace_chunk(pos, tiles);
        Ok(())
    }
}

/// Checks and unpacks a chunk for a map `wide` by `high` chunks.
pub(crate) fn decode_chunk(
    wide: u32,
    high: u32,
    chunk: &WireChunk,
    defs: &Defs,
) -> Result<(ChunkPos, ChunkLayers), NetError> {
    if chunk.x >= wide || chunk.y >= high {
        return Err(NetError::ChunkOffMap {
            x: chunk.x,
            y: chunk.y,
        });
    }
    let mut layers = ChunkLayers {
        terrain: [TerrainId(0); CHUNK_TILES],
        plants: [None; CHUNK_TILES],
        stacks: [None; CHUNK_TILES],
        zones: [false; CHUNK_TILES],
        marks: Vec::with_capacity(chunk.marks.len()),
    };
    for (tile, id) in layers.terrain.iter_mut().zip(chunk.terrain()?) {
        if usize::from(id) >= defs.terrain.len() {
            return Err(NetError::UnknownTerrain(id));
        }
        *tile = TerrainId(id);
    }
    for (tile, value) in layers.plants.iter_mut().zip(chunk.plants()?) {
        if value != NO_PLANT {
            if usize::from(value) > defs.plants.len() {
                return Err(NetError::UnknownPlant(value));
            }
            *tile = Some(PlantId(value - 1));
        }
    }
    for (tile, value) in layers.zones.iter_mut().zip(chunk.zones()?) {
        *tile = match value {
            0 => false,
            1 => true,
            _ => return Err(NetError::BadZone(value)),
        };
    }
    let mut next_index = 0;
    for stack in &chunk.items {
        let index = usize::from(stack.index);
        if index < next_index || index >= CHUNK_TILES {
            return Err(NetError::BadStack(stack.index));
        }
        next_index = index + 1;
        if usize::from(stack.item) >= defs.items.len() {
            return Err(NetError::UnknownItem(stack.item));
        }
        let item = ItemId(stack.item);
        if stack.count == 0 || stack.count > defs.items.get(item).stack_limit {
            return Err(NetError::BadStack(stack.index));
        }
        layers.stacks[index] = Some(Stack {
            item,
            count: stack.count,
        });
    }
    let mut next_index = 0;
    for mark in &chunk.marks {
        let index = usize::from(mark.index);
        let kind = match mark.mark {
            0 => Mark::Mine,
            1 => Mark::Chop,
            2 => Mark::Haul,
            _ => return Err(NetError::BadMark(mark.index)),
        };
        if index < next_index || index >= CHUNK_TILES {
            return Err(NetError::BadMark(mark.index));
        }
        next_index = index + 1;
        layers.marks.push((mark.index, kind));
    }
    Ok((
        ChunkPos {
            x: chunk.x,
            y: chunk.y,
        },
        layers,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Defs;
    use crate::item::Stack;
    use crate::map::{CHUNK_SIZE, ChunkPos, TileMap, TilePos};
    use crate::map_sim::{ColonistId, ColonistView, Command, MapSim};
    use crate::terrain::TerrainId;
    use crate::work::{Mark, MarkTool, WorkType};
    use wyrmwire_protocol::{
        MapSnapshot, Run, TickUpdate, Tile, WireCarry, WireChunk, WireColonist, WireCommand,
        WireJob, WireMark, WireStack, WireTool,
    };

    /// A 70x40 grass map (3x2 chunks) with 3 colonists.
    fn sim() -> MapSim {
        let defs = Defs::builtin();
        let grass = defs.terrain.id_of("grass").unwrap();
        let mut sim = MapSim::new(TileMap::new(70, 40, grass).unwrap(), defs, 42, 7);
        sim.spawn_starting_colonists(3);
        sim
    }

    fn rock() -> TerrainId {
        Defs::builtin().terrain.id_of("rock").unwrap()
    }

    /// Every chunk's tiles, row by row.
    fn terrain(map: &TileMap) -> Vec<Vec<TerrainId>> {
        map.chunks().map(|chunk| chunk.tiles().to_vec()).collect()
    }

    #[test]
    fn the_protocol_and_the_sim_agree_on_chunk_size() {
        assert_eq!(
            (CHUNK_SIZE * CHUNK_SIZE) as usize,
            wyrmwire_protocol::CHUNK_TILES
        );
    }

    #[test]
    fn tiles_convert_both_ways() {
        let pos = TilePos::new(-3, 17);
        let tile = Tile::from(pos);
        assert_eq!(tile, Tile { x: -3, y: 17 });
        assert_eq!(TilePos::from(tile), pos);
    }

    #[test]
    fn colonists_convert_both_ways() {
        let mut sim = sim();
        sim.submit(Command::MoveTo {
            colonist: ColonistId(0),
            target: TilePos::new(60, 30),
        });
        sim.run(15);
        let view = sim.colonist(ColonistId(0)).unwrap();
        assert!(!view.path.is_empty());
        let wire = WireColonist::from(view.clone());
        assert_eq!(wire.id, 0);
        assert_eq!(wire.path.len(), view.path.len());
        assert_eq!(ColonistView::try_from(wire).unwrap(), view);
    }

    #[test]
    fn a_snapshot_has_every_chunk_and_colonist() {
        let mut sim = sim();
        sim.run(5);
        let snapshot = sim.snapshot();
        assert_eq!(snapshot.tick, 5);
        assert_eq!((snapshot.width, snapshot.height), (70, 40));
        let places: Vec<_> = snapshot.chunks.iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(places, [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)]);
        let colonists: Vec<WireColonist> = sim
            .colonists()
            .into_iter()
            .map(WireColonist::from)
            .collect();
        assert_eq!(snapshot.colonists, colonists);
    }

    #[test]
    fn snapshots_and_updates_carry_plants() {
        let defs = Defs::builtin();
        let tree = defs.plants.id_of("tree");
        let mut map = TileMap::new(70, 40, rock()).unwrap();
        map.set_plant(TilePos::new(65, 35), tree);
        let mut sim = MapSim::new(map, defs.clone(), 42, 7);
        let copy = TileMap::from_snapshot(&sim.snapshot(), &defs).unwrap();
        assert_eq!(copy.plant(TilePos::new(65, 35)), tree);
        assert_eq!(copy.plant(TilePos::new(64, 35)), None);
        // A changed chunk is sent with its plants.
        sim.submit(Command::SetTerrain {
            pos: TilePos::new(66, 35),
            terrain: TerrainId(0),
        });
        sim.step();
        let update = sim.tick_update();
        let mut other = TileMap::new(70, 40, rock()).unwrap();
        for chunk in &update.chunks {
            other.apply_chunk(chunk, &defs).unwrap();
        }
        assert_eq!(other.plant(TilePos::new(65, 35)), tree);
    }

    #[test]
    fn snapshots_carry_stacks_of_items() {
        let defs = Defs::builtin();
        let stack = Stack {
            item: defs.items.id_of("wood").unwrap(),
            count: 40,
        };
        let mut map = TileMap::new(70, 40, rock()).unwrap();
        map.set_stack(TilePos::new(33, 1), Some(stack));
        let sim = MapSim::new(map, defs.clone(), 42, 7);
        let snapshot = sim.snapshot();
        assert_eq!(
            snapshot.chunks[1].items,
            [WireStack {
                index: 33,
                item: stack.item.0,
                count: 40
            }]
        );
        let copy = TileMap::from_snapshot(&snapshot, &defs).unwrap();
        assert_eq!(copy.stack(TilePos::new(33, 1)), Some(stack));
        assert_eq!(copy.stack(TilePos::new(32, 1)), None);
    }

    #[test]
    fn a_snapshot_rebuilds_the_same_map() {
        let mut sim = sim();
        sim.submit(Command::SetTerrain {
            pos: TilePos::new(65, 35),
            terrain: rock(),
        });
        sim.step();
        let defs = Defs::builtin();
        let mut copy = TileMap::from_snapshot(&sim.snapshot(), &defs).unwrap();
        assert_eq!((copy.width(), copy.height()), (70, 40));
        assert_eq!(terrain(&copy), terrain(sim.map()));
        assert!(copy.take_changed_chunks().is_empty());
    }

    #[test]
    fn the_first_update_sends_new_colonists_and_then_nothing_while_idle() {
        let mut sim = sim();
        sim.step();
        let first = sim.tick_update();
        assert_eq!(first.tick, 1);
        assert_eq!(first.colonists.len(), 3);
        assert!(first.chunks.is_empty());
        assert!(first.removed_colonists.is_empty());
        sim.step();
        let second = sim.tick_update();
        assert_eq!(second.tick, 2);
        assert!(second.colonists.is_empty());
        assert!(second.chunks.is_empty());
    }

    #[test]
    fn updates_send_only_changed_chunks() {
        let mut sim = sim();
        sim.tick_update();
        sim.submit(Command::SetTerrain {
            pos: TilePos::new(40, 5),
            terrain: rock(),
        });
        sim.step();
        let update = sim.tick_update();
        assert_eq!(update.chunks.len(), 1);
        let chunk = &update.chunks[0];
        assert_eq!((chunk.x, chunk.y), (1, 0));
        let tiles = chunk.terrain().unwrap();
        assert_eq!(tiles[5 * 32 + 8], rock().0);
        sim.step();
        assert!(sim.tick_update().chunks.is_empty());
    }

    /// Orders colonist 1 to walk, runs `ticks` ticks, and returns each
    /// tick's update.
    fn walk_colonist_1(sim: &mut MapSim, ticks: usize) -> Vec<TickUpdate> {
        sim.tick_update();
        sim.submit(Command::MoveTo {
            colonist: ColonistId(1),
            target: TilePos::new(50, 30),
        });
        (0..ticks)
            .map(|_| {
                sim.step();
                sim.tick_update()
            })
            .collect()
    }

    #[test]
    fn a_new_route_sends_the_colonist_in_full() {
        let mut sim = sim();
        let updates = walk_colonist_1(&mut sim, 1);
        let ids: Vec<u32> = updates[0].colonists.iter().map(|c| c.id).collect();
        assert_eq!(ids, [1]);
        assert_eq!(
            updates[0].colonists[0],
            WireColonist::from(sim.colonist(ColonistId(1)).unwrap())
        );
        assert!(updates[0].motion.is_empty());
    }

    #[test]
    fn walking_along_the_route_sends_only_motion() {
        let mut sim = sim();
        let updates = walk_colonist_1(&mut sim, 40);
        for update in &updates[1..] {
            assert!(update.colonists.is_empty(), "tick {}", update.tick);
            let ids: Vec<u32> = update.motion.iter().map(|m| m.id).collect();
            assert_eq!(ids, [1], "tick {}", update.tick);
        }
        let view = sim.colonist(ColonistId(1)).unwrap();
        let last = updates.last().unwrap().motion[0];
        assert_eq!(Tile::from(view.pos), last.tile);
        assert_eq!(view.path.len(), last.path_left as usize);
        assert_eq!(view.progress, last.progress);
        assert_eq!(view.step_need, last.step_need);
    }

    #[test]
    fn a_colonist_that_arrived_is_not_sent() {
        let mut sim = sim();
        let updates = walk_colonist_1(&mut sim, 400);
        assert!(sim.colonist(ColonistId(1)).unwrap().path.is_empty());
        let last = updates.last().unwrap();
        assert!(last.colonists.is_empty() && last.motion.is_empty());
    }

    #[test]
    fn motion_shortens_a_copy_of_the_path() {
        let mut sim = sim();
        let updates = walk_colonist_1(&mut sim, 40);
        let mut copy = ColonistView::try_from(updates[0].colonists[0].clone()).unwrap();
        for update in &updates[1..] {
            copy.apply_motion(&update.motion[0]).unwrap();
        }
        assert_eq!(copy, sim.colonist(ColonistId(1)).unwrap());
    }

    #[test]
    fn motion_that_does_not_fit_the_path_is_refused() {
        let mut sim = sim();
        let updates = walk_colonist_1(&mut sim, 2);
        let mut copy = ColonistView::try_from(updates[0].colonists[0].clone()).unwrap();
        let mut motion = updates[1].motion[0];
        motion.path_left = copy.path.len() as u32 + 1;
        let before = copy.clone();
        assert_eq!(copy.apply_motion(&motion), Err(NetError::PathOutOfStep(1)));
        assert_eq!(copy, before);
        motion.id = 2;
        assert_eq!(
            copy.apply_motion(&motion),
            Err(NetError::UnknownColonist(2))
        );
    }

    /// Runs many random orders with a small search budget (so routes
    /// change while colonists walk them) and keeps a client's copy of the
    /// colonists from the updates alone.
    #[test]
    fn a_client_kept_up_with_updates_sees_the_same_colonists() {
        let mut sim = sim();
        sim.set_path_budget(20);
        let mut copy: Vec<ColonistView> = sim
            .snapshot()
            .colonists
            .into_iter()
            .map(|c| ColonistView::try_from(c).unwrap())
            .collect();
        sim.tick_update();
        let mut rng = crate::rng::SimRng::new(9);
        for tick in 0..1_000 {
            if tick % 60 == 0 {
                for id in 0..3 {
                    sim.submit(Command::MoveTo {
                        colonist: ColonistId(id),
                        target: TilePos::new(rng.below(70) as i32, rng.below(40) as i32),
                    });
                }
            }
            sim.step();
            let update = sim.tick_update();
            for full in update.colonists {
                let view = ColonistView::try_from(full).unwrap();
                let slot = copy.iter_mut().find(|c| c.id == view.id).unwrap();
                *slot = view;
            }
            for motion in &update.motion {
                let slot = copy.iter_mut().find(|c| c.id.0 == motion.id).unwrap();
                slot.apply_motion(motion).unwrap();
            }
            assert_eq!(copy, sim.colonists(), "tick {tick}");
        }
    }

    #[test]
    fn a_client_map_kept_up_with_updates_matches_the_server() {
        let defs = Defs::builtin();
        let mut sim = sim();
        let mut copy = TileMap::from_snapshot(&sim.snapshot(), &defs).unwrap();
        for (i, (x, y)) in [(3, 4), (69, 39), (40, 10), (3, 5), (64, 0)]
            .into_iter()
            .enumerate()
        {
            sim.submit(Command::SetTerrain {
                pos: TilePos::new(x, y),
                terrain: TerrainId(i as u16 % defs.terrain.len() as u16),
            });
            sim.step();
            for chunk in &sim.tick_update().chunks {
                copy.apply_chunk(chunk, &defs).unwrap();
            }
        }
        assert_eq!(terrain(&copy), terrain(sim.map()));
    }

    #[test]
    fn wire_commands_become_sim_commands() {
        let mut sim = sim();
        sim.submit_wire(WireCommand::SetTerrain {
            tile: Tile { x: 2, y: 3 },
            terrain: rock().0,
        })
        .unwrap();
        sim.submit_wire(WireCommand::MoveTo {
            colonist: 2,
            target: Tile { x: 10, y: 10 },
        })
        .unwrap();
        sim.step();
        assert_eq!(sim.map().terrain(TilePos::new(2, 3)), Some(rock()));
        let colonist = sim.colonist(ColonistId(2)).unwrap();
        assert!(colonist.searching || !colonist.path.is_empty());
    }

    #[test]
    fn a_wire_line_order_spreads_colonists_along_it() {
        let mut sim = sim();
        sim.submit_wire(WireCommand::MoveLine {
            colonists: vec![0, 1, 2],
            from: Tile { x: 10, y: 30 },
            to: Tile { x: 18, y: 30 },
        })
        .unwrap();
        sim.run(400);
        let mut tiles: Vec<TilePos> = sim.colonists().iter().map(|c| c.pos).collect();
        tiles.sort_by_key(|t| (t.x, t.y));
        assert_eq!(
            tiles,
            [
                TilePos::new(10, 30),
                TilePos::new(14, 30),
                TilePos::new(18, 30)
            ]
        );
    }

    #[test]
    fn wire_line_orders_with_unknown_or_repeated_colonists_are_refused() {
        let mut sim = sim();
        let line = |colonists: Vec<u32>| WireCommand::MoveLine {
            colonists,
            from: Tile { x: 10, y: 30 },
            to: Tile { x: 18, y: 30 },
        };
        assert_eq!(
            sim.submit_wire(line(vec![0, 3])),
            Err(NetError::UnknownColonist(3))
        );
        assert_eq!(
            sim.submit_wire(line(vec![1, 0, 1])),
            Err(NetError::RepeatedColonist(1))
        );
    }

    #[test]
    fn wire_commands_with_unknown_ids_are_refused() {
        let mut sim = sim();
        let defs = Defs::builtin();
        let bad_terrain = defs.terrain.len() as u16;
        assert_eq!(
            sim.submit_wire(WireCommand::SetTerrain {
                tile: Tile { x: 2, y: 3 },
                terrain: bad_terrain,
            }),
            Err(NetError::UnknownTerrain(bad_terrain))
        );
        assert_eq!(
            sim.submit_wire(WireCommand::MoveTo {
                colonist: 3,
                target: Tile { x: 10, y: 10 },
            }),
            Err(NetError::UnknownColonist(3))
        );
    }

    fn uniform(x: u32, y: u32, terrain: u16) -> WireChunk {
        WireChunk {
            x,
            y,
            terrain: vec![Run {
                value: terrain,
                length: 1024,
            }],
            plants: vec![Run {
                value: wyrmwire_protocol::NO_PLANT,
                length: 1024,
            }],
            items: Vec::new(),
            marks: Vec::new(),
            zones: vec![Run {
                value: 0,
                length: 1024,
            }],
        }
    }

    fn snapshot(width: u32, height: u32, chunks: Vec<WireChunk>) -> MapSnapshot {
        MapSnapshot {
            tick: 0,
            width,
            height,
            chunks,
            colonists: Vec::new(),
            numbered_priorities: false,
            work_progress: Vec::new(),
        }
    }

    #[test]
    fn wire_work_commands_become_sim_commands() {
        let mut sim = sim();
        let wall = Defs::builtin().terrain.id_of("rock_wall").unwrap();
        sim.submit(Command::SetTerrain {
            pos: TilePos::new(60, 30),
            terrain: wall,
        });
        sim.submit_wire(WireCommand::Mark {
            from: Tile { x: 59, y: 29 },
            to: Tile { x: 61, y: 31 },
            tool: WireTool::Mine,
        })
        .unwrap();
        sim.submit_wire(WireCommand::SetPriority {
            colonist: 1,
            work: WorkType::Chopping as u8,
            priority: 2,
        })
        .unwrap();
        sim.submit_wire(WireCommand::SetNumberedPriorities { numbered: true })
            .unwrap();
        sim.step();
        assert_eq!(sim.map().mark(TilePos::new(60, 30)), Some(Mark::Mine));
        assert_eq!(sim.map().marks().count(), 1);
        assert_eq!(sim.colonist(ColonistId(1)).unwrap().priorities, [3, 2, 3]);
        assert!(sim.numbered_priorities());
    }

    #[test]
    fn wire_zones_and_haul_marks_become_sim_commands() {
        let mut sim = sim();
        let wood = Defs::builtin().items.id_of("wood").unwrap();
        sim.drop_items(TilePos::new(60, 30), wood, 10).unwrap();
        sim.submit_wire(WireCommand::Zone {
            from: Tile { x: 1, y: 2 },
            to: Tile { x: 2, y: 2 },
            add: true,
        })
        .unwrap();
        sim.submit_wire(WireCommand::Mark {
            from: Tile { x: 59, y: 29 },
            to: Tile { x: 61, y: 31 },
            tool: WireTool::Haul,
        })
        .unwrap();
        // Turned off for everyone, so the wood stays where it is.
        for colonist in 0..3 {
            sim.submit_wire(WireCommand::SetPriority {
                colonist,
                work: WorkType::Hauling as u8,
                priority: 0,
            })
            .unwrap();
        }
        sim.step();
        assert!(sim.map().zoned(TilePos::new(1, 2)));
        assert!(sim.map().zoned(TilePos::new(2, 2)));
        assert!(!sim.map().zoned(TilePos::new(3, 2)));
        assert_eq!(sim.map().mark(TilePos::new(60, 30)), Some(Mark::Haul));
        // Both reach a client.
        let snapshot = sim.snapshot();
        assert_eq!(
            snapshot.chunks[0].zones,
            [
                Run {
                    value: 0,
                    length: 2 * 32 + 1
                },
                Run {
                    value: 1,
                    length: 2
                },
                Run {
                    value: 0,
                    length: 1024 - 2 * 32 - 3
                },
            ]
        );
        let copy = TileMap::from_snapshot(&snapshot, &Defs::builtin()).unwrap();
        assert!(copy.zoned(TilePos::new(2, 2)));
        assert_eq!(copy.mark(TilePos::new(60, 30)), Some(Mark::Haul));
    }

    #[test]
    fn a_carried_load_converts_both_ways() {
        let defs = Defs::builtin();
        let map = TileMap::new(40, 10, TerrainId(0)).unwrap();
        let wood = defs.items.id_of("wood").unwrap();
        let mut sim = MapSim::new(map, defs, 42, 7);
        let ash = sim.spawn_colonist("Ash", TilePos::new(20, 5)).unwrap();
        sim.drop_items(TilePos::new(21, 5), wood, 30).unwrap();
        sim.submit(Command::Zone {
            from: TilePos::new(0, 0),
            to: TilePos::new(0, 0),
            add: true,
        });
        sim.submit(Command::Mark {
            from: TilePos::new(21, 5),
            to: TilePos::new(21, 5),
            tool: MarkTool::Haul,
        });
        sim.run(5);
        let view = sim.colonist(ash).unwrap();
        assert_eq!(
            view.carrying,
            Some(Stack {
                item: wood,
                count: 30
            })
        );
        let wire = WireColonist::from(view.clone());
        assert_eq!(
            wire.carrying,
            Some(WireCarry {
                item: wood.0,
                count: 30
            })
        );
        assert_eq!(ColonistView::try_from(wire.clone()), Ok(view));
        // A load of nothing is refused.
        let mut empty = wire;
        empty.carrying = Some(WireCarry { item: 0, count: 0 });
        assert_eq!(
            ColonistView::try_from(empty),
            Err(NetError::BadColonist(ash.0))
        );
    }

    #[test]
    fn bad_wire_work_commands_are_refused() {
        let mut sim = sim();
        let set = |colonist, work, priority| WireCommand::SetPriority {
            colonist,
            work,
            priority,
        };
        assert_eq!(sim.submit_wire(set(0, 3, 1)), Err(NetError::UnknownWork(3)));
        assert_eq!(sim.submit_wire(set(0, 0, 5)), Err(NetError::BadPriority(5)));
        assert_eq!(
            sim.submit_wire(set(9, 0, 1)),
            Err(NetError::UnknownColonist(9))
        );
    }

    #[test]
    fn snapshots_carry_marks_jobs_priorities_and_the_mode() {
        let defs = Defs::builtin();
        let mut map = TileMap::new(70, 40, TerrainId(0)).unwrap();
        map.set_terrain(
            TilePos::new(40, 3),
            defs.terrain.id_of("rock_wall").unwrap(),
        );
        let mut sim = MapSim::new(map, defs.clone(), 42, 7);
        let ash = sim.spawn_colonist("Ash", TilePos::new(38, 3)).unwrap();
        sim.submit(Command::Mark {
            from: TilePos::new(40, 3),
            to: TilePos::new(40, 3),
            tool: MarkTool::Mine,
        });
        sim.submit(Command::SetNumberedPriorities(true));
        sim.step();
        let snapshot = sim.snapshot();
        assert!(snapshot.numbered_priorities);
        assert_eq!(
            snapshot.chunks[1].marks,
            [WireMark {
                index: 3 * 32 + 8,
                mark: 0
            }]
        );
        let copy = TileMap::from_snapshot(&snapshot, &defs).unwrap();
        assert_eq!(copy.mark(TilePos::new(40, 3)), Some(Mark::Mine));
        let view = ColonistView::try_from(snapshot.colonists[0].clone()).unwrap();
        assert_eq!(view, sim.colonist(ash).unwrap());
        assert_eq!(view.job.unwrap().target, TilePos::new(40, 3));
        // A new job sends the colonist in full.
        assert!(sim.tick_update().colonists.iter().any(|c| c.id == ash.0));
    }

    #[test]
    fn work_progress_is_sent_as_it_changes() {
        let defs = Defs::builtin();
        let mut map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        let wall = TilePos::new(5, 3);
        map.set_terrain(wall, defs.terrain.id_of("rock_wall").unwrap());
        let mut sim = MapSim::new(map, defs, 42, 7);
        sim.spawn_colonist("Ash", TilePos::new(4, 3)).unwrap();
        sim.submit(Command::Mark {
            from: wall,
            to: wall,
            tool: MarkTool::Mine,
        });
        sim.run(3);
        let first = sim.tick_update();
        assert_eq!(first.work_progress.len(), 1);
        assert_eq!(first.work_progress[0].tile, wall.into());
        let done = first.work_progress[0].done;
        assert!(done > 0);
        sim.step();
        assert_eq!(
            sim.tick_update().work_progress,
            [WireProgress {
                tile: wall.into(),
                done: done + 1
            }]
        );
        assert_eq!(sim.snapshot().work_progress[0].done, done + 1);
        // Finished: the tile has no work left on it.
        sim.run(300);
        let last = sim.tick_update();
        assert_eq!(
            last.work_progress,
            [WireProgress {
                tile: wall.into(),
                done: 0
            }]
        );
        assert!(sim.snapshot().work_progress.is_empty());
        assert!(sim.tick_update().work_progress.is_empty());
    }

    #[test]
    fn bad_marks_zones_and_colonists_from_the_server_are_refused() {
        let defs = Defs::builtin();
        let check = |s: MapSnapshot| TileMap::from_snapshot(&s, &defs).unwrap_err();
        let mark = |index, mark| WireMark { index, mark };
        for (marks, why) in [
            (vec![mark(3, 3)], NetError::BadMark(3)),
            (vec![mark(1024, 0)], NetError::BadMark(1024)),
            (vec![mark(5, 0), mark(5, 1)], NetError::BadMark(5)),
        ] {
            let mut marked = uniform(1, 0, 0);
            marked.marks = marks;
            assert_eq!(check(snapshot(40, 10, vec![uniform(0, 0, 0), marked])), why);
        }
        let mut zoned = uniform(1, 0, 0);
        zoned.zones = vec![Run {
            value: 2,
            length: 1024,
        }];
        assert_eq!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0), zoned])),
            NetError::BadZone(2)
        );
        let mut wire = WireColonist::from(sim().colonist(ColonistId(0)).unwrap());
        wire.priorities = vec![3, 3];
        assert_eq!(
            ColonistView::try_from(wire.clone()),
            Err(NetError::BadColonist(0))
        );
        wire.priorities = vec![3, 3, 5];
        assert!(ColonistView::try_from(wire.clone()).is_err());
        wire.priorities = vec![3, 3, 3];
        wire.job = Some(WireJob {
            work: 7,
            target: Tile { x: 1, y: 1 },
        });
        assert!(ColonistView::try_from(wire).is_err());
    }

    #[test]
    fn bad_snapshots_are_refused() {
        let defs = Defs::builtin();
        let check = |s: MapSnapshot| TileMap::from_snapshot(&s, &defs).unwrap_err();
        assert!(matches!(check(snapshot(0, 10, vec![])), NetError::Map(_)));
        assert_eq!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0)])),
            NetError::WrongChunkCount {
                expected: 2,
                got: 1
            }
        );
        assert_eq!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0), uniform(0, 0, 0)])),
            NetError::DuplicateChunk { x: 0, y: 0 }
        );
        assert_eq!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0), uniform(2, 0, 0)])),
            NetError::ChunkOffMap { x: 2, y: 0 }
        );
        let bad = defs.terrain.len() as u16;
        assert_eq!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0), uniform(1, 0, bad)])),
            NetError::UnknownTerrain(bad)
        );
        let mut weeds = uniform(1, 0, 0);
        let bad_plant = defs.plants.len() as u16 + 1;
        weeds.plants[0].value = bad_plant;
        assert_eq!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0), weeds])),
            NetError::UnknownPlant(bad_plant)
        );
        let stone = defs.items.id_of("stone").unwrap().0;
        let stack = |index, item, count| WireStack { index, item, count };
        for (stacks, why) in [
            (
                vec![stack(3, defs.items.len() as u16, 1)],
                NetError::UnknownItem(defs.items.len() as u16),
            ),
            (vec![stack(3, stone, 0)], NetError::BadStack(3)),
            (vec![stack(3, stone, 76)], NetError::BadStack(3)),
            (vec![stack(1024, stone, 1)], NetError::BadStack(1024)),
            (
                vec![stack(5, stone, 1), stack(5, stone, 1)],
                NetError::BadStack(5),
            ),
            (
                vec![stack(5, stone, 1), stack(4, stone, 1)],
                NetError::BadStack(4),
            ),
        ] {
            let mut piled = uniform(1, 0, 0);
            piled.items = stacks;
            assert_eq!(check(snapshot(40, 10, vec![uniform(0, 0, 0), piled])), why);
        }
        let mut short_plants = uniform(1, 0, 0);
        short_plants.plants[0].length = 5;
        assert!(matches!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0), short_plants])),
            NetError::Chunk(_)
        ));
        let mut short = uniform(1, 0, 0);
        short.terrain[0].length = 5;
        assert!(matches!(
            check(snapshot(40, 10, vec![uniform(0, 0, 0), short])),
            NetError::Chunk(_)
        ));
        // A huge size with few chunks is refused before anything big is made.
        assert!(matches!(
            check(snapshot(i32::MAX as u32, i32::MAX as u32, vec![])),
            NetError::WrongChunkCount { .. }
        ));
    }

    #[test]
    fn a_bad_chunk_update_changes_nothing() {
        let defs = Defs::builtin();
        let mut map = TileMap::new(40, 10, TerrainId(0)).unwrap();
        let mut bad = uniform(0, 0, 1);
        bad.terrain = vec![
            Run {
                value: 1,
                length: 1000,
            },
            Run {
                value: defs.terrain.len() as u16,
                length: 24,
            },
        ];
        assert!(map.apply_chunk(&bad, &defs).is_err());
        assert!(map.apply_chunk(&uniform(5, 0, 1), &defs).is_err());
        assert!(
            map.chunks()
                .all(|c| c.tiles().iter().all(|&t| t == TerrainId(0)))
        );
        assert!(map.take_changed_chunks().is_empty());
    }

    #[test]
    fn chunk_position_in_wire_chunks_matches_the_map() {
        let sim = sim();
        let snapshot = sim.snapshot();
        let chunk = &snapshot.chunks[4];
        assert_eq!((chunk.x, chunk.y), (1, 1));
        let tiles = chunk.terrain().unwrap();
        let from_map: Vec<u16> = sim
            .map()
            .chunk(ChunkPos { x: 1, y: 1 })
            .unwrap()
            .tiles()
            .iter()
            .map(|t| t.0)
            .collect();
        assert_eq!(tiles, from_map);
    }
}
