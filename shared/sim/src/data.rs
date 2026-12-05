//! Game data from the files in `shared/data/`, and why it can be refused.

use std::collections::HashMap;

use thiserror::Error;

use crate::item::ItemDefs;
use crate::plant::PlantDefs;
use crate::terrain::TerrainDefs;

/// All the definitions a map needs.
#[derive(Debug, Clone)]
pub struct Defs {
    pub terrain: TerrainDefs,
    pub plants: PlantDefs,
    pub items: ItemDefs,
}

impl Defs {
    /// The definitions built into the game.
    pub fn builtin() -> Self {
        Self {
            terrain: TerrainDefs::builtin(),
            plants: PlantDefs::builtin(),
            items: ItemDefs::builtin(),
        }
    }
}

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
    #[error("unknown plant {0:?}")]
    UnknownPlant(String),
    #[error("unknown item {0:?}")]
    UnknownItem(String),
}

/// Each text id's position in a definitions list, which is its numeric id.
/// Refuses an empty list, one too long for 16-bit ids, and repeated ids.
pub(crate) fn index_ids<'a>(
    ids: impl ExactSizeIterator<Item = &'a str>,
) -> Result<HashMap<String, u16>, DataError> {
    if ids.len() == 0 {
        return Err(DataError::Empty);
    }
    let max = usize::from(u16::MAX) + 1;
    if ids.len() > max {
        return Err(DataError::TooMany { max });
    }
    let mut by_id = HashMap::with_capacity(ids.len());
    for (index, id) in ids.enumerate() {
        if by_id.insert(id.to_owned(), index as u16).is_some() {
            return Err(DataError::DuplicateId(id.to_owned()));
        }
    }
    Ok(by_id)
}
