//! The client's copy of a world server's map: built from the join
//! snapshot, then kept up to date by each tick update. Remembers which
//! chunks changed, so only those are redrawn.

use std::collections::BTreeMap;

use thiserror::Error;
use wyrmwire_protocol::{MapSnapshot, TickUpdate, WireColonist, WireProgress};
use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map::{ChunkPos, TileMap, TilePos};
use wyrmwire_sim::map_sim::{ColonistId, ColonistView};
use wyrmwire_sim::net::NetError;
use wyrmwire_sim::work::CARRY_LIMIT;

/// Why the server's state couldn't be applied. Each one means the client
/// and server disagree, so the client should leave.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum StateError {
    #[error(transparent)]
    Net(#[from] NetError),
    #[error("got tick {got} after tick {last}")]
    OutOfStep { last: u64, got: u64 },
    #[error("the server moved colonist {0}, which this client doesn't know")]
    UnknownColonist(u32),
    #[error("the server sent work progress for tile {x}, {y}, off the map")]
    ProgressOffMap { x: i32, y: i32 },
}

/// A world server's map as this client knows it.
#[derive(Debug)]
pub struct WorldState {
    map: TileMap,
    colonists: Vec<ColonistView>,
    numbered_priorities: bool,
    /// Work done so far on tiles that have any, in ticks.
    progress: BTreeMap<TilePos, u32>,
    tick: u64,
    changed: Vec<ChunkPos>,
}

impl WorldState {
    /// The state a join snapshot shows. Every chunk counts as changed.
    pub fn from_snapshot(snapshot: &MapSnapshot, defs: &Defs) -> Result<Self, StateError> {
        let map = TileMap::from_snapshot(snapshot, defs)?;
        let changed = (0..map.chunks_high())
            .flat_map(|y| (0..map.chunks_wide()).map(move |x| ChunkPos { x, y }))
            .collect();
        let mut progress = BTreeMap::new();
        apply_progress(&map, &mut progress, &snapshot.work_progress)?;
        Ok(Self {
            map,
            colonists: snapshot
                .colonists
                .iter()
                .map(|colonist| checked_colonist(colonist, defs))
                .collect::<Result<_, _>>()?,
            numbered_priorities: snapshot.numbered_priorities,
            progress,
            tick: snapshot.tick,
            changed,
        })
    }

    /// Applies the next tick's update.
    pub fn apply(&mut self, update: &TickUpdate, defs: &Defs) -> Result<(), StateError> {
        if update.tick != self.tick + 1 {
            return Err(StateError::OutOfStep {
                last: self.tick,
                got: update.tick,
            });
        }
        for chunk in &update.chunks {
            self.map.apply_chunk(chunk, defs)?;
            let pos = ChunkPos {
                x: chunk.x,
                y: chunk.y,
            };
            if !self.changed.contains(&pos) {
                self.changed.push(pos);
            }
        }
        for full in &update.colonists {
            let view = checked_colonist(full, defs)?;
            match self.colonist_mut(full.id) {
                Some(slot) => *slot = view,
                None => self.colonists.push(view),
            }
        }
        for motion in &update.motion {
            self.colonist_mut(motion.id)
                .ok_or(StateError::UnknownColonist(motion.id))?
                .apply_motion(motion)?;
        }
        self.colonists
            .retain(|c| !update.removed_colonists.contains(&c.id.0));
        self.numbered_priorities = update.numbered_priorities;
        apply_progress(&self.map, &mut self.progress, &update.work_progress)?;
        self.tick = update.tick;
        Ok(())
    }

    pub fn map(&self) -> &TileMap {
        &self.map
    }

    pub fn colonists(&self) -> &[ColonistView] {
        &self.colonists
    }

    /// Whether work priorities are numbers rather than checkboxes.
    pub fn numbered_priorities(&self) -> bool {
        self.numbered_priorities
    }

    /// Work done so far on tiles that have any, in ticks.
    pub fn work_progress(&self) -> &BTreeMap<TilePos, u32> {
        &self.progress
    }

    /// The last tick applied.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The chunks changed since the last call, each once.
    pub fn take_changed(&mut self) -> Vec<ChunkPos> {
        std::mem::take(&mut self.changed)
    }

    fn colonist_mut(&mut self, id: u32) -> Option<&mut ColonistView> {
        self.colonists.iter_mut().find(|c| c.id == ColonistId(id))
    }
}

/// A colonist from the server, checked against the definitions too: what
/// it carries must be a known item, no more than a colonist can carry.
fn checked_colonist(wire: &WireColonist, defs: &Defs) -> Result<ColonistView, StateError> {
    let view = ColonistView::try_from(wire.clone())?;
    if let Some(load) = view.carrying {
        if usize::from(load.item.0) >= defs.items.len() {
            return Err(NetError::UnknownItem(load.item.0).into());
        }
        if load.count > CARRY_LIMIT {
            return Err(NetError::BadColonist(wire.id).into());
        }
    }
    Ok(view)
}

/// Applies the server's work progress: 0 means none is left.
fn apply_progress(
    map: &TileMap,
    progress: &mut BTreeMap<TilePos, u32>,
    changes: &[WireProgress],
) -> Result<(), StateError> {
    for change in changes {
        let tile = TilePos::new(change.tile.x, change.tile.y);
        if !map.contains(tile) {
            return Err(StateError::ProgressOffMap {
                x: tile.x,
                y: tile.y,
            });
        }
        if change.done == 0 {
            progress.remove(&tile);
        } else {
            progress.insert(tile, change.done);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wyrmwire_sim::map::TilePos;
    use wyrmwire_sim::map_sim::{Command, MapSim};
    use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
    use wyrmwire_sim::terrain::TerrainId;
    use wyrmwire_sim::work::MarkTool;

    /// A server-side map to take snapshots and updates from.
    fn server() -> MapSim {
        let defs = Defs::builtin();
        let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
            .unwrap()
            .generate(70, 40, 5)
            .unwrap();
        let mut sim = MapSim::new(map, defs, 5, 0);
        sim.spawn_starting_colonists(3);
        sim
    }

    fn joined(server: &mut MapSim) -> WorldState {
        // As the world server does: updates follow the snapshot's tick.
        let snapshot = server.snapshot();
        server.tick_update();
        WorldState::from_snapshot(&snapshot, &Defs::builtin()).unwrap()
    }

    fn step(server: &mut MapSim) -> TickUpdate {
        server.run(1);
        server.tick_update()
    }

    #[test]
    fn a_snapshot_gives_the_whole_map_and_its_colonists() {
        let mut server = server();
        let mut state = joined(&mut server);
        assert_eq!(state.tick(), server.tick());
        assert_eq!((state.map().width(), state.map().height()), (70, 40));
        assert_eq!(state.colonists().len(), 3);
        // 3 by 2 chunks, all new.
        assert_eq!(state.take_changed().len(), 6);
        assert!(state.take_changed().is_empty());
    }

    #[test]
    fn updates_keep_the_copy_equal_to_the_server() {
        let mut server = server();
        let mut state = joined(&mut server);
        let defs = Defs::builtin();
        let target = TilePos::new(60, 30);
        for colonist in server.colonists() {
            server.submit(Command::MoveTo {
                colonist: colonist.id,
                target,
            });
        }
        for _ in 0..100 {
            state.apply(&step(&mut server), &defs).unwrap();
        }
        assert_eq!(state.tick(), server.tick());
        assert_eq!(state.colonists(), &server.colonists()[..]);
    }

    #[test]
    fn marks_jobs_and_the_priority_mode_follow_the_server() {
        let mut server = server();
        let mut state = joined(&mut server);
        let defs = Defs::builtin();
        assert!(!state.numbered_priorities());
        server.submit(Command::SetNumberedPriorities(true));
        for tool in [MarkTool::Mine, MarkTool::Chop] {
            server.submit(Command::Mark {
                from: TilePos::new(0, 0),
                to: TilePos::new(69, 39),
                tool,
            });
        }
        for _ in 0..50 {
            state.apply(&step(&mut server), &defs).unwrap();
        }
        assert!(state.numbered_priorities());
        let marks: Vec<_> = server.map().marks().collect();
        assert!(!marks.is_empty());
        assert_eq!(state.map().marks().collect::<Vec<_>>(), marks);
        assert!(server.colonists().iter().any(|c| c.job.is_some()));
        assert_eq!(state.colonists(), &server.colonists()[..]);
        assert!(!server.work_progress().is_empty());
        assert_eq!(state.work_progress(), server.work_progress());
        // Joining now gives the same progress.
        let late = WorldState::from_snapshot(&server.snapshot(), &defs).unwrap();
        assert_eq!(late.work_progress(), server.work_progress());
        // Until it's all done and none is left.
        for _ in 0..3000 {
            state.apply(&step(&mut server), &defs).unwrap();
        }
        assert_eq!(state.work_progress(), server.work_progress());
    }

    #[test]
    fn stockpiles_and_loads_follow_the_server() {
        let mut server = server();
        let mut state = joined(&mut server);
        let defs = Defs::builtin();
        let wood = defs.items.id_of("wood").unwrap();
        let home = server.colonists()[0].pos;
        let at = |dx: i32, dy: i32| TilePos::new(home.x + dx, home.y + dy);
        server.submit(Command::Zone {
            from: at(-1, -1),
            to: at(1, 1),
            add: true,
        });
        for dx in [-6, 6] {
            let _ = server.drop_items(at(dx, 0), wood, 30);
        }
        server.submit(Command::Mark {
            from: at(-8, -8),
            to: at(8, 8),
            tool: MarkTool::Haul,
        });
        let mut carried = false;
        for _ in 0..300 {
            state.apply(&step(&mut server), &defs).unwrap();
            assert_eq!(state.colonists(), &server.colonists()[..]);
            carried |= state.colonists().iter().any(|c| c.carrying.is_some());
        }
        assert!(carried);
        assert!(state.map().zoned(home));
        for y in 0..40 {
            for x in 0..70 {
                let pos = TilePos::new(x, y);
                assert_eq!(state.map().zoned(pos), server.map().zoned(pos));
                assert_eq!(state.map().stack(pos), server.map().stack(pos));
            }
        }
    }

    #[test]
    fn a_load_of_an_unknown_item_or_too_many_is_an_error() {
        let mut server = server();
        let mut state = joined(&mut server);
        let defs = Defs::builtin();
        let mut update = step(&mut server);
        let mut colonist = wyrmwire_protocol::WireColonist::from(server.colonists()[0].clone());
        colonist.carrying = Some(wyrmwire_protocol::WireCarry {
            item: defs.items.len() as u16,
            count: 5,
        });
        update.colonists = vec![colonist.clone()];
        assert_eq!(
            state.apply(&update, &defs),
            Err(StateError::Net(NetError::UnknownItem(
                defs.items.len() as u16
            )))
        );
        colonist.carrying = Some(wyrmwire_protocol::WireCarry {
            item: 0,
            count: CARRY_LIMIT + 1,
        });
        update.colonists = vec![colonist.clone()];
        assert_eq!(
            state.apply(&update, &defs),
            Err(StateError::Net(NetError::BadColonist(colonist.id)))
        );
    }

    #[test]
    fn progress_off_the_map_is_an_error() {
        let mut server = server();
        let mut state = joined(&mut server);
        let mut update = step(&mut server);
        update.work_progress.push(WireProgress {
            tile: wyrmwire_protocol::Tile { x: 70, y: 3 },
            done: 5,
        });
        assert_eq!(
            state.apply(&update, &Defs::builtin()),
            Err(StateError::ProgressOffMap { x: 70, y: 3 })
        );
    }

    #[test]
    fn changed_terrain_marks_its_chunk_once() {
        let mut server = server();
        let mut state = joined(&mut server);
        state.take_changed();
        let defs = Defs::builtin();
        let tile = TilePos::new(40, 5);
        let other = TerrainId(if server.map().terrain(tile) == Some(TerrainId(0)) {
            1
        } else {
            0
        });
        server.submit(Command::SetTerrain {
            pos: tile,
            terrain: other,
        });
        state.apply(&step(&mut server), &defs).unwrap();
        state.apply(&step(&mut server), &defs).unwrap();
        assert_eq!(state.map().terrain(tile), Some(other));
        assert_eq!(state.take_changed(), [ChunkPos { x: 1, y: 0 }]);
    }

    #[test]
    fn a_missed_tick_is_an_error() {
        let mut server = server();
        let mut state = joined(&mut server);
        step(&mut server);
        let update = step(&mut server);
        assert_eq!(
            state.apply(&update, &Defs::builtin()),
            Err(StateError::OutOfStep {
                last: update.tick - 2,
                got: update.tick
            })
        );
    }

    #[test]
    fn motion_for_an_unknown_colonist_is_an_error() {
        let mut server = server();
        let mut state = joined(&mut server);
        let mut update = step(&mut server);
        update.motion.push(wyrmwire_protocol::WireMotion {
            id: 99,
            tile: wyrmwire_protocol::Tile { x: 0, y: 0 },
            path_left: 0,
            progress: 0,
            step_need: 0,
            searching: false,
        });
        assert_eq!(
            state.apply(&update, &Defs::builtin()),
            Err(StateError::UnknownColonist(99))
        );
    }

    #[test]
    fn removed_colonists_go() {
        let mut server = server();
        let mut state = joined(&mut server);
        let mut update = step(&mut server);
        let gone = state.colonists()[1].id;
        update.removed_colonists.push(gone.0);
        state.apply(&update, &Defs::builtin()).unwrap();
        assert_eq!(state.colonists().len(), 2);
        assert!(state.colonists().iter().all(|c| c.id != gone));
    }
}
