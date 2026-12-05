//! The tile map: terrain per tile, and a plant, a stack of items, and a
//! work mark on top of some, stored in 32x32 chunks so saves and network
//! updates can send only the chunks that changed. Each keeps its own
//! record of changes.

use std::collections::BTreeMap;

use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::item::Stack;
use crate::plant::PlantId;
use crate::terrain::TerrainId;
use crate::work::Mark;

/// Tiles along each side of a chunk.
pub const CHUNK_SIZE: u32 = 32;
pub(crate) const CHUNK_TILES: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;

/// A tile's position on the map. Signed, so neighbors of edge tiles can be
/// computed and then checked with [`TileMap::contains`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TilePos {
    pub x: i32,
    pub y: i32,
}

impl TilePos {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// The chunk this tile is in. Only meaningful for tiles on the map.
    pub fn chunk(self) -> ChunkPos {
        ChunkPos {
            x: self.x as u32 / CHUNK_SIZE,
            y: self.y as u32 / CHUNK_SIZE,
        }
    }
}

/// A chunk's position, in chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkPos {
    pub x: u32,
    pub y: u32,
}

/// A 32x32 block of tiles. Chunks on the right and bottom edges may stick
/// out past the map; those tiles are unused.
#[derive(Debug, Clone)]
pub struct Chunk {
    terrain: Box<[TerrainId; CHUNK_TILES]>,
    plants: Box<[Option<PlantId>; CHUNK_TILES]>,
    stacks: Box<[Option<Stack>; CHUNK_TILES]>,
    /// Whether each tile is in a stockpile zone.
    zones: Box<[bool; CHUNK_TILES]>,
}

impl Chunk {
    fn filled(terrain: TerrainId) -> Self {
        Self {
            terrain: Box::new([terrain; CHUNK_TILES]),
            plants: Box::new([None; CHUNK_TILES]),
            stacks: Box::new([None; CHUNK_TILES]),
            zones: Box::new([false; CHUNK_TILES]),
        }
    }

    /// All tiles' terrain, row by row, including any past the map's edge.
    pub fn tiles(&self) -> &[TerrainId] {
        &self.terrain[..]
    }

    /// All tiles' plants, row by row, like [`Chunk::tiles`].
    pub fn plants(&self) -> &[Option<PlantId>] {
        &self.plants[..]
    }

    /// All tiles' stacks of items, row by row, like [`Chunk::tiles`].
    pub fn stacks(&self) -> &[Option<Stack>] {
        &self.stacks[..]
    }

    /// Whether each tile is in a stockpile zone, row by row, like
    /// [`Chunk::tiles`].
    pub fn zones(&self) -> &[bool] {
        &self.zones[..]
    }

    /// Terrain at a position inside the chunk (0 to 31 on each side).
    pub fn terrain(&self, x: u32, y: u32) -> TerrainId {
        self.terrain[local_index(x, y)]
    }

    /// The plant at a position inside the chunk, if any.
    pub fn plant(&self, x: u32, y: u32) -> Option<PlantId> {
        self.plants[local_index(x, y)]
    }
}

/// A whole chunk's tiles, for replacing one.
#[derive(Debug, Clone)]
pub(crate) struct ChunkLayers {
    pub terrain: [TerrainId; CHUNK_TILES],
    pub plants: [Option<PlantId>; CHUNK_TILES],
    pub stacks: [Option<Stack>; CHUNK_TILES],
    pub zones: [bool; CHUNK_TILES],
    /// Work marks by tile index, lowest first.
    pub marks: Vec<(u16, Mark)>,
}

fn local_index(x: u32, y: u32) -> usize {
    (y * CHUNK_SIZE + x) as usize
}

/// Why a map couldn't be made.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum MapError {
    #[error("maps need a width and height of at least 1 (got {width}x{height})")]
    BadSize { width: u32, height: u32 },
}

/// The terrain, plants, items, and work marks of one map.
#[derive(Resource, Debug, Clone)]
pub struct TileMap {
    width: u32,
    height: u32,
    chunks_wide: u32,
    chunks_high: u32,
    /// Row by row.
    chunks: Vec<Chunk>,
    /// Changed since the last network update.
    changed: Vec<bool>,
    /// Changed since the last save. A new map is all unsaved.
    unsaved: Vec<bool>,
    /// Work marks, few, by (y, x) so a row's are together.
    marks: BTreeMap<(i32, i32), Mark>,
}

impl TileMap {
    /// A map of the given size, filled with one terrain.
    pub fn new(width: u32, height: u32, fill: TerrainId) -> Result<Self, MapError> {
        let (chunks_wide, chunks_high) = Self::chunks_for(width, height)?;
        let count = chunks_wide as usize * chunks_high as usize;
        Ok(Self {
            width,
            height,
            chunks_wide,
            chunks_high,
            chunks: vec![Chunk::filled(fill); count],
            changed: vec![false; count],
            unsaved: vec![true; count],
            marks: BTreeMap::new(),
        })
    }

    /// Chunks across and down for a map size, or why the size is bad.
    pub fn chunks_for(width: u32, height: u32) -> Result<(u32, u32), MapError> {
        if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(MapError::BadSize { width, height });
        }
        Ok((width.div_ceil(CHUNK_SIZE), height.div_ceil(CHUNK_SIZE)))
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn chunks_wide(&self) -> u32 {
        self.chunks_wide
    }

    pub fn chunks_high(&self) -> u32 {
        self.chunks_high
    }

    /// Whether the tile is on the map.
    pub fn contains(&self, pos: TilePos) -> bool {
        pos.x >= 0 && pos.y >= 0 && (pos.x as u32) < self.width && (pos.y as u32) < self.height
    }

    /// The terrain at a tile, or `None` off the map.
    pub fn terrain(&self, pos: TilePos) -> Option<TerrainId> {
        let (chunk, local) = self.locate(pos)?;
        Some(self.chunks[chunk].terrain[local])
    }

    /// Changes a tile's terrain. Returns `false` off the map.
    pub fn set_terrain(&mut self, pos: TilePos, terrain: TerrainId) -> bool {
        let Some((chunk, local)) = self.locate(pos) else {
            return false;
        };
        let tile = &mut self.chunks[chunk].terrain[local];
        if *tile != terrain {
            *tile = terrain;
            self.changed[chunk] = true;
            self.unsaved[chunk] = true;
        }
        true
    }

    /// The plant on a tile, or `None` if there isn't one or it's off the
    /// map.
    pub fn plant(&self, pos: TilePos) -> Option<PlantId> {
        let (chunk, local) = self.locate(pos)?;
        self.chunks[chunk].plants[local]
    }

    /// Puts a plant on a tile, or clears it with `None`. Returns `false`
    /// off the map.
    pub fn set_plant(&mut self, pos: TilePos, plant: Option<PlantId>) -> bool {
        let Some((chunk, local)) = self.locate(pos) else {
            return false;
        };
        let tile = &mut self.chunks[chunk].plants[local];
        if *tile != plant {
            *tile = plant;
            self.changed[chunk] = true;
            self.unsaved[chunk] = true;
        }
        true
    }

    /// The items on a tile, or `None` if there are none or it's off the
    /// map.
    pub fn stack(&self, pos: TilePos) -> Option<Stack> {
        let (chunk, local) = self.locate(pos)?;
        self.chunks[chunk].stacks[local]
    }

    /// Puts a stack of items on a tile, replacing what was there, or clears
    /// it with `None` (and its Haul mark with it). Returns `false` off the
    /// map.
    pub fn set_stack(&mut self, pos: TilePos, stack: Option<Stack>) -> bool {
        let Some((chunk, local)) = self.locate(pos) else {
            return false;
        };
        let tile = &mut self.chunks[chunk].stacks[local];
        if *tile != stack {
            *tile = stack;
            self.changed[chunk] = true;
            self.unsaved[chunk] = true;
        }
        if stack.is_none() && self.mark(pos) == Some(Mark::Haul) {
            self.set_mark(pos, None);
        }
        true
    }

    /// Whether a tile is in a stockpile zone. `false` off the map.
    pub fn zoned(&self, pos: TilePos) -> bool {
        self.locate(pos)
            .is_some_and(|(chunk, local)| self.chunks[chunk].zones[local])
    }

    /// Puts a tile in a stockpile zone or takes it out. Returns `false`
    /// off the map.
    pub fn set_zoned(&mut self, pos: TilePos, zoned: bool) -> bool {
        let Some((chunk, local)) = self.locate(pos) else {
            return false;
        };
        let tile = &mut self.chunks[chunk].zones[local];
        if *tile != zoned {
            *tile = zoned;
            self.changed[chunk] = true;
            self.unsaved[chunk] = true;
        }
        true
    }

    /// The work mark on a tile, if any.
    pub fn mark(&self, pos: TilePos) -> Option<Mark> {
        self.marks.get(&(pos.y, pos.x)).copied()
    }

    /// Marks a tile for work, or clears its mark with `None`. Returns
    /// `false` off the map.
    pub fn set_mark(&mut self, pos: TilePos, mark: Option<Mark>) -> bool {
        let Some((chunk, _)) = self.locate(pos) else {
            return false;
        };
        let old = match mark {
            Some(mark) => self.marks.insert((pos.y, pos.x), mark),
            None => self.marks.remove(&(pos.y, pos.x)),
        };
        if old != mark {
            self.changed[chunk] = true;
            self.unsaved[chunk] = true;
        }
        true
    }

    /// All work marks, row by row.
    pub fn marks(&self) -> impl Iterator<Item = (TilePos, Mark)> + '_ {
        self.marks
            .iter()
            .map(|(&(y, x), &mark)| (TilePos::new(x, y), mark))
    }

    /// The marks on the tiles from `from` to `to` (both included), row by
    /// row.
    pub fn marks_in(
        &self,
        from: TilePos,
        to: TilePos,
    ) -> impl Iterator<Item = (TilePos, Mark)> + '_ {
        let (x0, x1) = (from.x.min(to.x), from.x.max(to.x));
        let (y0, y1) = (from.y.min(to.y), from.y.max(to.y));
        self.marks
            .range((y0, x0)..=(y1, x1))
            .filter(move |((_, x), _)| (x0..=x1).contains(x))
            .map(|(&(y, x), &mark)| (TilePos::new(x, y), mark))
    }

    /// A chunk's work marks, by tile index in row order (`y * 32 + x`
    /// inside the chunk), lowest first.
    pub fn chunk_marks(&self, pos: ChunkPos) -> Vec<(u16, Mark)> {
        let (x0, y0) = ((pos.x * CHUNK_SIZE) as i32, (pos.y * CHUNK_SIZE) as i32);
        let size = CHUNK_SIZE as i32;
        let mut found = Vec::new();
        for y in y0..y0 + size {
            for (&(_, x), &mark) in self.marks.range((y, x0)..(y, x0 + size)) {
                found.push((((y - y0) * size + (x - x0)) as u16, mark));
            }
        }
        found
    }

    /// A chunk, or `None` past the edge.
    pub fn chunk(&self, pos: ChunkPos) -> Option<&Chunk> {
        (pos.x < self.chunks_wide && pos.y < self.chunks_high)
            .then(|| &self.chunks[self.chunk_index(pos)])
    }

    /// All chunks, row by row.
    pub fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.chunks.iter()
    }

    /// Replaces all of a chunk's tiles. Marks it changed if any differ.
    ///
    /// # Panics
    /// If the chunk is past the edge.
    pub(crate) fn replace_chunk(&mut self, pos: ChunkPos, layers: ChunkLayers) {
        let index = self.chunk_index(pos);
        let marks_differ = self.chunk_marks(pos) != layers.marks;
        let chunk = &mut self.chunks[index];
        if *chunk.terrain != layers.terrain
            || *chunk.plants != layers.plants
            || *chunk.stacks != layers.stacks
            || *chunk.zones != layers.zones
            || marks_differ
        {
            *chunk.terrain = layers.terrain;
            *chunk.plants = layers.plants;
            *chunk.stacks = layers.stacks;
            *chunk.zones = layers.zones;
            self.changed[index] = true;
            self.unsaved[index] = true;
        }
        if marks_differ {
            let size = CHUNK_SIZE as i32;
            let (x0, y0) = (pos.x as i32 * size, pos.y as i32 * size);
            for y in y0..y0 + size {
                let row: Vec<(i32, i32)> = self
                    .marks
                    .range((y, x0)..(y, x0 + size))
                    .map(|(&key, _)| key)
                    .collect();
                for key in row {
                    self.marks.remove(&key);
                }
            }
            for (index, mark) in layers.marks {
                let (dx, dy) = (i32::from(index) % size, i32::from(index) / size);
                self.marks.insert((y0 + dy, x0 + dx), mark);
            }
        }
    }

    /// The chunks changed since the last call, row by row, for network
    /// updates.
    pub fn take_changed_chunks(&mut self) -> Vec<ChunkPos> {
        take_flagged(&mut self.changed, self.chunks_wide)
    }

    /// The chunks changed since the last call (every chunk the first
    /// time), row by row, for saves.
    pub fn take_unsaved_chunks(&mut self) -> Vec<ChunkPos> {
        take_flagged(&mut self.unsaved, self.chunks_wide)
    }

    /// Clears both records of changes, as for a map just loaded.
    pub(crate) fn forget_changes(&mut self) {
        self.changed.fill(false);
        self.unsaved.fill(false);
    }

    fn chunk_index(&self, pos: ChunkPos) -> usize {
        (pos.y * self.chunks_wide + pos.x) as usize
    }

    /// The chunk index and the index inside the chunk, or `None` off the map.
    fn locate(&self, pos: TilePos) -> Option<(usize, usize)> {
        if !self.contains(pos) {
            return None;
        }
        let (x, y) = (pos.x as u32, pos.y as u32);
        let chunk = self.chunk_index(pos.chunk());
        Some((chunk, local_index(x % CHUNK_SIZE, y % CHUNK_SIZE)))
    }
}

/// The flagged chunks, row by row, clearing the flags.
fn take_flagged(flags: &mut [bool], chunks_wide: u32) -> Vec<ChunkPos> {
    let mut found = Vec::new();
    for (index, flag) in flags.iter_mut().enumerate() {
        if std::mem::take(flag) {
            let index = index as u32;
            found.push(ChunkPos {
                x: index % chunks_wide,
                y: index / chunks_wide,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{ItemId, Stack};
    use crate::plant::PlantId;
    use crate::terrain::TerrainId;
    use crate::work::Mark;

    const SOIL: TerrainId = TerrainId(0);
    const ROCK: TerrainId = TerrainId(3);

    #[test]
    fn a_new_map_is_filled_with_one_terrain() {
        let map = TileMap::new(5, 3, SOIL).unwrap();
        assert_eq!((map.width(), map.height()), (5, 3));
        for y in 0..3 {
            for x in 0..5 {
                assert_eq!(map.terrain(TilePos::new(x, y)), Some(SOIL));
            }
        }
    }

    #[test]
    fn maps_need_a_size() {
        assert!(TileMap::new(0, 10, SOIL).is_err());
        assert!(TileMap::new(10, 0, SOIL).is_err());
    }

    #[test]
    fn tiles_outside_the_map_have_no_terrain() {
        let map = TileMap::new(5, 3, SOIL).unwrap();
        for pos in [
            TilePos::new(-1, 0),
            TilePos::new(0, -1),
            TilePos::new(5, 0),
            TilePos::new(0, 3),
        ] {
            assert!(!map.contains(pos), "{pos:?}");
            assert_eq!(map.terrain(pos), None, "{pos:?}");
        }
    }

    #[test]
    fn sets_terrain() {
        let mut map = TileMap::new(70, 40, SOIL).unwrap();
        assert!(map.set_terrain(TilePos::new(69, 39), ROCK));
        assert_eq!(map.terrain(TilePos::new(69, 39)), Some(ROCK));
        assert_eq!(map.terrain(TilePos::new(68, 39)), Some(SOIL));
        assert!(!map.set_terrain(TilePos::new(70, 0), ROCK));
    }

    #[test]
    fn chunks_cover_the_map() {
        assert_eq!(CHUNK_SIZE, 32);
        let map = TileMap::new(70, 40, SOIL).unwrap();
        assert_eq!((map.chunks_wide(), map.chunks_high()), (3, 2));
        assert_eq!(TileMap::new(64, 32, SOIL).unwrap().chunks_wide(), 2);
        assert_eq!(TilePos::new(33, 65).chunk(), ChunkPos { x: 1, y: 2 });
    }

    #[test]
    fn tracks_changed_chunks() {
        let mut map = TileMap::new(100, 100, SOIL).unwrap();
        assert!(map.take_changed_chunks().is_empty());
        map.set_terrain(TilePos::new(70, 5), ROCK);
        map.set_terrain(TilePos::new(1, 40), ROCK);
        map.set_terrain(TilePos::new(2, 41), ROCK);
        assert_eq!(
            map.take_changed_chunks(),
            vec![ChunkPos { x: 2, y: 0 }, ChunkPos { x: 0, y: 1 }]
        );
        assert!(map.take_changed_chunks().is_empty());
    }

    #[test]
    fn setting_the_same_terrain_is_not_a_change() {
        let mut map = TileMap::new(10, 10, SOIL).unwrap();
        map.set_terrain(TilePos::new(1, 1), SOIL);
        assert!(map.take_changed_chunks().is_empty());
    }

    #[test]
    fn plants_sit_on_top_of_the_terrain() {
        let tree = PlantId(0);
        let mut map = TileMap::new(40, 40, SOIL).unwrap();
        let pos = TilePos::new(33, 2);
        assert_eq!(map.plant(pos), None);
        assert!(map.set_plant(pos, Some(tree)));
        assert_eq!(map.plant(pos), Some(tree));
        assert_eq!(map.terrain(pos), Some(SOIL));
        assert_eq!(map.take_changed_chunks(), [ChunkPos { x: 1, y: 0 }]);
        let chunk = map.chunk(ChunkPos { x: 1, y: 0 }).unwrap();
        assert_eq!(chunk.plant(1, 2), Some(tree));
        assert_eq!(chunk.plants().iter().flatten().count(), 1);
        assert!(map.set_plant(pos, None));
        assert_eq!(map.plant(pos), None);
        assert!(!map.set_plant(TilePos::new(40, 0), Some(tree)));
    }

    #[test]
    fn setting_the_same_plant_is_not_a_change() {
        let mut map = TileMap::new(10, 10, SOIL).unwrap();
        map.set_plant(TilePos::new(1, 1), None);
        assert!(map.take_changed_chunks().is_empty());
    }

    #[test]
    fn stacks_lie_on_tiles() {
        let stack = Stack {
            item: ItemId(1),
            count: 30,
        };
        let mut map = TileMap::new(40, 40, SOIL).unwrap();
        let pos = TilePos::new(2, 33);
        assert_eq!(map.stack(pos), None);
        assert!(map.set_stack(pos, Some(stack)));
        assert_eq!(map.stack(pos), Some(stack));
        assert_eq!(map.take_changed_chunks(), [ChunkPos { x: 0, y: 1 }]);
        let chunk = map.chunk(ChunkPos { x: 0, y: 1 }).unwrap();
        assert_eq!(chunk.stacks().iter().flatten().count(), 1);
        map.set_stack(pos, Some(stack));
        assert!(map.take_changed_chunks().is_empty());
        assert!(map.set_stack(pos, None));
        assert_eq!(map.stack(pos), None);
        assert!(!map.set_stack(TilePos::new(0, 40), Some(stack)));
    }

    #[test]
    fn marks_are_listed_by_rectangle() {
        let mut map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        for (x, y) in [(1, 1), (5, 1), (3, 2), (9, 2), (3, 7)] {
            map.set_mark(TilePos::new(x, y), Some(Mark::Chop));
        }
        let found: Vec<TilePos> = map
            .marks_in(TilePos::new(6, 1), TilePos::new(2, 3))
            .map(|(pos, _)| pos)
            .collect();
        assert_eq!(found, [TilePos::new(5, 1), TilePos::new(3, 2)]);
    }

    #[test]
    fn marks_lie_on_tiles_and_are_listed_by_chunk() {
        let mut map = TileMap::new(70, 40, SOIL).unwrap();
        assert!(map.set_mark(TilePos::new(33, 2), Some(Mark::Mine)));
        assert!(map.set_mark(TilePos::new(32, 1), Some(Mark::Chop)));
        assert!(map.set_mark(TilePos::new(64, 1), Some(Mark::Chop)));
        assert_eq!(map.mark(TilePos::new(33, 2)), Some(Mark::Mine));
        assert_eq!(
            map.take_changed_chunks(),
            [ChunkPos { x: 1, y: 0 }, ChunkPos { x: 2, y: 0 }]
        );
        assert_eq!(
            map.chunk_marks(ChunkPos { x: 1, y: 0 }),
            [(32, Mark::Chop), (65, Mark::Mine)]
        );
        map.set_mark(TilePos::new(33, 2), Some(Mark::Mine));
        assert!(map.take_changed_chunks().is_empty());
        assert!(map.set_mark(TilePos::new(33, 2), None));
        assert_eq!(map.marks().count(), 2);
        assert!(!map.set_mark(TilePos::new(70, 0), Some(Mark::Mine)));
    }

    #[test]
    fn reads_a_chunk() {
        let mut map = TileMap::new(40, 40, SOIL).unwrap();
        map.set_terrain(TilePos::new(33, 34), ROCK);
        let chunk = map.chunk(ChunkPos { x: 1, y: 1 }).unwrap();
        assert_eq!(chunk.terrain(1, 2), ROCK);
        assert_eq!(chunk.terrain(0, 0), SOIL);
        assert!(map.chunk(ChunkPos { x: 2, y: 0 }).is_none());
    }
}
