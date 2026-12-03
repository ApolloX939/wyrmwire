//! Run-length encoding for chunk terrain.

use thiserror::Error;

use crate::messages::{Run, WireChunk};

/// Tiles in a chunk: 32 by 32.
pub const CHUNK_TILES: usize = 32 * 32;

/// Why a chunk's runs couldn't be turned back into tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ChunkError {
    #[error("chunk runs cover {0} tiles, not {CHUNK_TILES}")]
    WrongTileCount(usize),
    #[error("chunk has a run of length 0")]
    EmptyRun,
}

impl WireChunk {
    /// Encodes a chunk's terrain ids, in row order, as runs.
    ///
    /// # Panics
    /// If `tiles` isn't [`CHUNK_TILES`] long.
    pub fn from_tiles(x: u32, y: u32, tiles: &[u16]) -> Self {
        assert_eq!(tiles.len(), CHUNK_TILES, "a chunk has {CHUNK_TILES} tiles");
        let mut runs: Vec<Run> = Vec::new();
        for &terrain in tiles {
            match runs.last_mut() {
                Some(run) if run.terrain == terrain => run.length += 1,
                _ => runs.push(Run { terrain, length: 1 }),
            }
        }
        Self { x, y, runs }
    }

    /// Decodes the runs back to terrain ids, in row order. Refuses runs
    /// that are empty or don't cover exactly one chunk.
    pub fn tiles(&self) -> Result<Vec<u16>, ChunkError> {
        let mut total = 0usize;
        for run in &self.runs {
            if run.length == 0 {
                return Err(ChunkError::EmptyRun);
            }
            total += usize::from(run.length);
        }
        if total != CHUNK_TILES {
            return Err(ChunkError::WrongTileCount(total));
        }
        let mut tiles = Vec::with_capacity(CHUNK_TILES);
        for run in &self.runs {
            tiles.extend(std::iter::repeat_n(run.terrain, usize::from(run.length)));
        }
        Ok(tiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunk_is_32_by_32() {
        assert_eq!(CHUNK_TILES, 1024);
    }

    #[test]
    fn a_uniform_chunk_is_one_run() {
        let chunk = WireChunk::from_tiles(1, 2, &[7; CHUNK_TILES]);
        assert_eq!((chunk.x, chunk.y), (1, 2));
        assert_eq!(
            chunk.runs,
            [Run {
                terrain: 7,
                length: 1024
            }]
        );
    }

    #[test]
    fn runs_round_trip() {
        let mut tiles = [1u16; CHUNK_TILES];
        tiles[..10].fill(3);
        tiles[500] = 5;
        tiles[1023] = 2;
        let chunk = WireChunk::from_tiles(0, 0, &tiles);
        assert_eq!(
            chunk.runs,
            [
                Run {
                    terrain: 3,
                    length: 10
                },
                Run {
                    terrain: 1,
                    length: 490
                },
                Run {
                    terrain: 5,
                    length: 1
                },
                Run {
                    terrain: 1,
                    length: 522
                },
                Run {
                    terrain: 2,
                    length: 1
                },
            ]
        );
        assert_eq!(chunk.tiles().unwrap(), tiles);
    }

    #[test]
    fn alternating_tiles_still_round_trip() {
        let tiles: Vec<u16> = (0..CHUNK_TILES).map(|i| (i % 2) as u16).collect();
        let chunk = WireChunk::from_tiles(0, 0, &tiles);
        assert_eq!(chunk.runs.len(), CHUNK_TILES);
        assert_eq!(chunk.tiles().unwrap(), tiles);
    }

    #[test]
    fn refuses_runs_that_do_not_fill_a_chunk() {
        let short = WireChunk {
            x: 0,
            y: 0,
            runs: vec![Run {
                terrain: 1,
                length: 1000,
            }],
        };
        assert_eq!(short.tiles(), Err(ChunkError::WrongTileCount(1000)));
        let long = WireChunk {
            x: 0,
            y: 0,
            runs: vec![
                Run {
                    terrain: 1,
                    length: 1000,
                },
                Run {
                    terrain: 1,
                    length: 1000,
                },
            ],
        };
        assert_eq!(long.tiles(), Err(ChunkError::WrongTileCount(2000)));
    }

    #[test]
    fn refuses_empty_runs() {
        let chunk = WireChunk {
            x: 0,
            y: 0,
            runs: vec![
                Run {
                    terrain: 1,
                    length: 0,
                },
                Run {
                    terrain: 1,
                    length: 1024,
                },
            ],
        };
        assert_eq!(chunk.tiles(), Err(ChunkError::EmptyRun));
    }
}
