//! Run-length encoding for a chunk's layers: terrain, and plants. Stacks
//! of items are few, so they're listed by tile instead.

use thiserror::Error;

use crate::messages::{Run, WireChunk, WireStack};

/// Tiles in a chunk: 32 by 32.
pub const CHUNK_TILES: usize = 32 * 32;

/// A tile without a plant, in [`WireChunk::plants`]. Other values are the
/// plant id plus 1.
pub const NO_PLANT: u16 = 0;

/// Why a chunk's runs couldn't be turned back into tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ChunkError {
    #[error("chunk runs cover {0} tiles, not {CHUNK_TILES}")]
    WrongTileCount(usize),
    #[error("chunk has a run of length 0")]
    EmptyRun,
}

impl WireChunk {
    /// Encodes a chunk's terrain ids and plant values (see [`NO_PLANT`]),
    /// each in row order, as runs, with its stacks of items.
    ///
    /// # Panics
    /// If `terrain` or `plants` isn't [`CHUNK_TILES`] long.
    pub fn new(x: u32, y: u32, terrain: &[u16], plants: &[u16], items: Vec<WireStack>) -> Self {
        Self {
            x,
            y,
            terrain: to_runs(terrain),
            plants: to_runs(plants),
            items,
            marks: Vec::new(),
            zones: to_runs(&[0; CHUNK_TILES]),
        }
    }

    /// The terrain ids, in row order.
    pub fn terrain(&self) -> Result<Vec<u16>, ChunkError> {
        from_runs(&self.terrain)
    }

    /// The plant values (see [`NO_PLANT`]), in row order.
    pub fn plants(&self) -> Result<Vec<u16>, ChunkError> {
        from_runs(&self.plants)
    }

    /// The zone values (1 zoned, 0 not), in row order.
    pub fn zones(&self) -> Result<Vec<u16>, ChunkError> {
        from_runs(&self.zones)
    }
}

/// One layer's values, in row order, as runs.
///
/// # Panics
/// If `values` isn't [`CHUNK_TILES`] long.
pub fn to_runs(values: &[u16]) -> Vec<Run> {
    assert_eq!(values.len(), CHUNK_TILES, "a chunk has {CHUNK_TILES} tiles");
    let mut runs: Vec<Run> = Vec::new();
    for &value in values {
        match runs.last_mut() {
            Some(run) if run.value == value => run.length += 1,
            _ => runs.push(Run { value, length: 1 }),
        }
    }
    runs
}

/// Decodes runs back to values, in row order. Refuses runs that are empty
/// or don't cover exactly one chunk.
pub fn from_runs(runs: &[Run]) -> Result<Vec<u16>, ChunkError> {
    let mut total = 0usize;
    for run in runs {
        if run.length == 0 {
            return Err(ChunkError::EmptyRun);
        }
        total += usize::from(run.length);
    }
    if total != CHUNK_TILES {
        return Err(ChunkError::WrongTileCount(total));
    }
    let mut values = Vec::with_capacity(CHUNK_TILES);
    for run in runs {
        values.extend(std::iter::repeat_n(run.value, usize::from(run.length)));
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(value: u16, length: u16) -> Run {
        Run { value, length }
    }

    #[test]
    fn a_chunk_is_32_by_32() {
        assert_eq!(CHUNK_TILES, 1024);
    }

    #[test]
    fn a_uniform_layer_is_one_run() {
        assert_eq!(to_runs(&[7; CHUNK_TILES]), [run(7, 1024)]);
    }

    #[test]
    fn runs_round_trip() {
        let mut values = [1u16; CHUNK_TILES];
        values[..10].fill(3);
        values[500] = 5;
        values[1023] = 2;
        let runs = to_runs(&values);
        assert_eq!(
            runs,
            [run(3, 10), run(1, 490), run(5, 1), run(1, 522), run(2, 1)]
        );
        assert_eq!(from_runs(&runs).unwrap(), values);
    }

    #[test]
    fn alternating_values_still_round_trip() {
        let values: Vec<u16> = (0..CHUNK_TILES).map(|i| (i % 2) as u16).collect();
        let runs = to_runs(&values);
        assert_eq!(runs.len(), CHUNK_TILES);
        assert_eq!(from_runs(&runs).unwrap(), values);
    }

    #[test]
    fn a_chunk_keeps_its_terrain_and_plants_apart() {
        let terrain = [4u16; CHUNK_TILES];
        let mut plants = [NO_PLANT; CHUNK_TILES];
        plants[33] = 1;
        let chunk = WireChunk::new(1, 2, &terrain, &plants, Vec::new());
        assert_eq!((chunk.x, chunk.y), (1, 2));
        assert_eq!(chunk.terrain, [run(4, 1024)]);
        assert_eq!(chunk.plants, [run(0, 33), run(1, 1), run(0, 990)]);
        assert_eq!(chunk.terrain().unwrap(), terrain);
        assert_eq!(chunk.plants().unwrap(), plants);
    }

    #[test]
    fn refuses_runs_that_do_not_fill_a_chunk() {
        assert_eq!(
            from_runs(&[run(1, 1000)]),
            Err(ChunkError::WrongTileCount(1000))
        );
        assert_eq!(
            from_runs(&[run(1, 1000), run(1, 1000)]),
            Err(ChunkError::WrongTileCount(2000))
        );
    }

    #[test]
    fn refuses_empty_runs() {
        assert_eq!(
            from_runs(&[run(1, 0), run(1, 1024)]),
            Err(ChunkError::EmptyRun)
        );
    }
}
