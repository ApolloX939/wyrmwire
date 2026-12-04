//! Where the world is saved: a world row (seed, size, tick, and the sim's
//! other state), one row per chunk, and one row per colonist. A save
//! writes only what changed, all at once.

mod postgres;

use std::sync::{Arc, Mutex};

use thiserror::Error;
use wyrmwire_sim::map::ChunkPos;
use wyrmwire_sim::save::MapSave;

pub use postgres::PgStore;

/// A saved world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedWorld {
    /// The seed the world was made from.
    pub seed: u64,
    /// Every chunk and colonist.
    pub save: MapSave,
}

/// What one save writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldChanges {
    pub seed: u64,
    pub width: u32,
    pub height: u32,
    pub tick: u64,
    pub state: Vec<u8>,
    /// Chunks changed since the last save.
    pub chunks: Vec<(ChunkPos, Vec<u8>)>,
    /// Colonists new or changed since the last save, by id.
    pub colonists: Vec<(u32, Vec<u8>)>,
    /// Colonists gone since the last save.
    pub removed: Vec<u32>,
}

/// Why the store couldn't do something.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("storage failed: {0}")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Where the world lives.
pub trait WorldStore: Send + Sync {
    /// The saved world, if there is one.
    fn load(&self) -> impl Future<Output = Result<Option<SavedWorld>, StoreError>> + Send;

    /// Writes a save's changes, all or nothing.
    fn save(&self, changes: &WorldChanges) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// A shared store, so a test can look at what a server saved.
impl<S: WorldStore> WorldStore for Arc<S> {
    fn load(&self) -> impl Future<Output = Result<Option<SavedWorld>, StoreError>> + Send {
        (**self).load()
    }

    fn save(&self, changes: &WorldChanges) -> impl Future<Output = Result<(), StoreError>> + Send {
        (**self).save(changes)
    }
}

/// A store in memory, for tests and for running without a database.
#[derive(Debug, Default)]
pub struct InMemoryStore {
    world: Mutex<Option<SavedWorld>>,
}

impl WorldStore for InMemoryStore {
    async fn load(&self) -> Result<Option<SavedWorld>, StoreError> {
        Ok(self.world.lock().expect("store lock").clone())
    }

    async fn save(&self, changes: &WorldChanges) -> Result<(), StoreError> {
        let mut world = self.world.lock().expect("store lock");
        let world = world.get_or_insert_with(|| SavedWorld {
            seed: changes.seed,
            save: MapSave {
                width: changes.width,
                height: changes.height,
                tick: 0,
                state: Vec::new(),
                chunks: Vec::new(),
                colonists: Vec::new(),
            },
        });
        let save = &mut world.save;
        world.seed = changes.seed;
        save.width = changes.width;
        save.height = changes.height;
        save.tick = changes.tick;
        save.state.clone_from(&changes.state);
        upsert(&mut save.chunks, &changes.chunks);
        save.chunks.sort_by_key(|(pos, _)| (pos.y, pos.x));
        upsert(&mut save.colonists, &changes.colonists);
        save.colonists
            .retain(|(id, _)| !changes.removed.contains(id));
        save.colonists.sort_by_key(|(id, _)| *id);
        Ok(())
    }
}

/// Replaces the entries with the same key, adds the rest.
fn upsert<K: PartialEq + Copy>(list: &mut Vec<(K, Vec<u8>)>, new: &[(K, Vec<u8>)]) {
    for (key, bytes) in new {
        match list.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1.clone_from(bytes),
            None => list.push((*key, bytes.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(tick: u64) -> WorldChanges {
        WorldChanges {
            seed: 7,
            width: 40,
            height: 40,
            tick,
            state: vec![1, tick as u8],
            chunks: vec![],
            colonists: vec![],
            removed: vec![],
        }
    }

    fn chunk(x: u32, y: u32) -> ChunkPos {
        ChunkPos { x, y }
    }

    #[tokio::test]
    async fn an_empty_store_has_no_world() {
        assert_eq!(InMemoryStore::default().load().await.unwrap(), None);
    }

    #[tokio::test]
    async fn saves_add_up_to_the_whole_world() {
        let store = InMemoryStore::default();
        let mut first = changes(10);
        first.chunks = vec![(chunk(0, 0), vec![1]), (chunk(1, 0), vec![2])];
        first.colonists = vec![(0, vec![10]), (1, vec![11]), (2, vec![12])];
        store.save(&first).await.unwrap();

        let mut second = changes(20);
        second.chunks = vec![(chunk(1, 0), vec![3])];
        second.colonists = vec![(1, vec![21]), (3, vec![13])];
        second.removed = vec![2];
        store.save(&second).await.unwrap();

        let saved = store.load().await.unwrap().unwrap();
        assert_eq!(saved.seed, 7);
        assert_eq!(
            saved.save,
            MapSave {
                width: 40,
                height: 40,
                tick: 20,
                state: vec![1, 20],
                chunks: vec![(chunk(0, 0), vec![1]), (chunk(1, 0), vec![3])],
                colonists: vec![(0, vec![10]), (1, vec![21]), (3, vec![13])],
            }
        );
    }
}
