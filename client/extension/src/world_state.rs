//! The client's copy of a world server's map: built from the join
//! snapshot, then kept up to date by each tick update. Remembers which
//! chunks changed, so only those are redrawn.

use thiserror::Error;
use wyrmwire_protocol::{MapSnapshot, TickUpdate};
use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map::{ChunkPos, TileMap};
use wyrmwire_sim::map_sim::{ColonistId, ColonistView};
use wyrmwire_sim::net::NetError;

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
}

/// A world server's map as this client knows it.
#[derive(Debug)]
pub struct WorldState {
    map: TileMap,
    colonists: Vec<ColonistView>,
    numbered_priorities: bool,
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
        Ok(Self {
            map,
            colonists: snapshot
                .colonists
                .iter()
                .cloned()
                .map(ColonistView::try_from)
                .collect::<Result<_, _>>()?,
            numbered_priorities: snapshot.numbered_priorities,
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
            let view = ColonistView::try_from(full.clone())?;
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
