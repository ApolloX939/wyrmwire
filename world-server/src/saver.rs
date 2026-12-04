//! Turns the map's saves into what the store writes: only the colonists
//! that changed since the last save, and the ones that are gone. Keeps the
//! changes of a save that failed, so the next one writes them too (the
//! map has already counted its chunks as saved).

use std::collections::BTreeMap;

use wyrmwire_sim::save::MapSave;

use crate::store::WorldChanges;

/// What was last written, to compare the next save with.
#[derive(Debug, Default)]
pub struct Saver {
    seed: u64,
    /// Colonists as last written, by id.
    written: BTreeMap<u32, Vec<u8>>,
    /// A failed save's changes, to write with the next.
    unwritten: Option<WorldChanges>,
}

impl Saver {
    /// A saver for a world nothing has been written for yet.
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }

    /// A saver for a world just loaded from `save`.
    pub fn loaded(seed: u64, save: &MapSave) -> Self {
        Self {
            seed,
            written: save.colonists.iter().cloned().collect(),
            unwritten: None,
        }
    }

    /// What to write for the map's latest save.
    pub fn changes(&mut self, save: MapSave) -> WorldChanges {
        let current: BTreeMap<u32, Vec<u8>> = save.colonists.into_iter().collect();
        let mut changed: Vec<u32> = current
            .iter()
            .filter(|(id, bytes)| self.written.get(id) != Some(bytes))
            .map(|(id, _)| *id)
            .collect();
        let mut removed: Vec<u32> = self
            .written
            .keys()
            .filter(|id| !current.contains_key(id))
            .copied()
            .collect();
        let mut chunks: BTreeMap<_, _> = BTreeMap::new();
        if let Some(old) = self.unwritten.take() {
            chunks.extend(old.chunks);
            changed.extend(old.colonists.into_iter().map(|(id, _)| id));
            removed.extend(old.removed);
        }
        chunks.extend(save.chunks);
        changed.sort_unstable();
        changed.dedup();
        changed.retain(|id| current.contains_key(id));
        removed.sort_unstable();
        removed.dedup();
        removed.retain(|id| !current.contains_key(id));
        let colonists = changed
            .into_iter()
            .map(|id| (id, current[&id].clone()))
            .collect();
        self.written = current;
        WorldChanges {
            seed: self.seed,
            width: save.width,
            height: save.height,
            tick: save.tick,
            state: save.state,
            chunks: chunks.into_iter().collect(),
            colonists,
            removed,
        }
    }

    /// Writing `changes` failed: keep them for the next save.
    pub fn failed(&mut self, changes: WorldChanges) {
        self.unwritten = Some(changes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wyrmwire_sim::map::ChunkPos;

    fn save(tick: u64, chunks: &[(u32, u8)], colonists: &[(u32, u8)]) -> MapSave {
        MapSave {
            width: 64,
            height: 32,
            tick,
            state: vec![1, tick as u8],
            chunks: chunks
                .iter()
                .map(|&(x, b)| (ChunkPos { x, y: 0 }, vec![b]))
                .collect(),
            colonists: colonists.iter().map(|&(id, b)| (id, vec![b])).collect(),
        }
    }

    fn ids(list: &[(u32, Vec<u8>)]) -> Vec<u32> {
        list.iter().map(|(id, _)| *id).collect()
    }

    #[test]
    fn the_first_save_writes_everything() {
        let mut saver = Saver::new(9);
        let changes = saver.changes(save(1, &[(0, 1), (1, 1)], &[(0, 1), (1, 1)]));
        assert_eq!(changes.seed, 9);
        assert_eq!((changes.width, changes.height, changes.tick), (64, 32, 1));
        assert_eq!(changes.state, [1, 1]);
        assert_eq!(changes.chunks.len(), 2);
        assert_eq!(ids(&changes.colonists), [0, 1]);
        assert!(changes.removed.is_empty());
    }

    #[test]
    fn later_saves_write_only_changed_and_removed_colonists() {
        let mut saver = Saver::new(9);
        saver.changes(save(1, &[(0, 1)], &[(0, 1), (1, 1), (2, 1)]));
        let changes = saver.changes(save(2, &[], &[(0, 1), (1, 2), (3, 1)]));
        assert_eq!(ids(&changes.colonists), [1, 3]);
        assert_eq!(changes.removed, [2]);
        assert!(changes.chunks.is_empty());
    }

    #[test]
    fn a_loaded_world_counts_as_written() {
        let loaded = save(5, &[(0, 1)], &[(0, 1), (1, 1)]);
        let mut saver = Saver::loaded(9, &loaded);
        let changes = saver.changes(save(6, &[], &[(0, 1), (1, 2)]));
        assert_eq!(ids(&changes.colonists), [1]);
    }

    #[test]
    fn a_failed_save_is_written_with_the_next() {
        let mut saver = Saver::new(9);
        saver.changes(save(1, &[(0, 1), (1, 1)], &[(0, 1), (1, 1), (2, 1)]));
        let failed = saver.changes(save(2, &[(0, 2)], &[(0, 2), (1, 1)]));
        saver.failed(failed);
        let changes = saver.changes(save(3, &[(1, 3)], &[(0, 2), (1, 3)]));
        assert_eq!(changes.tick, 3);
        assert_eq!(changes.state, [1, 3]);
        assert_eq!(
            changes.chunks,
            [
                (ChunkPos { x: 0, y: 0 }, vec![2]),
                (ChunkPos { x: 1, y: 0 }, vec![3])
            ]
        );
        assert_eq!(changes.colonists, [(0, vec![2]), (1, vec![3])]);
        assert_eq!(changes.removed, [2]);
    }
}
