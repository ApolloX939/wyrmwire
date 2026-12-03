//! Errors for game data files in `shared/data/`.

use thiserror::Error;

/// Why game data was refused.
#[derive(Debug, Error)]
pub enum DataError {
    #[error("bad data file: {0}")]
    Parse(#[from] ron::error::SpannedError),
    #[error("no definitions")]
    Empty,
    #[error("too many definitions (at most {max})")]
    TooMany { max: usize },
    #[error("{0:?} is defined twice")]
    DuplicateId(String),
    #[error("{id:?}: {reason}")]
    Invalid { id: String, reason: &'static str },
    #[error("unknown terrain {0:?}")]
    UnknownTerrain(String),
}
