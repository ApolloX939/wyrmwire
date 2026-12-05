//! Game data from the files in `shared/data/`, and why it can be refused.

use std::collections::HashMap;

use thiserror::Error;

use crate::item::{ItemDefs, ItemId};
use crate::plant::{PlantDefs, PlantId};
use crate::terrain::{TerrainDefs, TerrainId};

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
        let defs = Self {
            terrain: TerrainDefs::builtin(),
            plants: PlantDefs::builtin(),
            items: ItemDefs::builtin(),
        };
        defs.check()
            .expect("built-in definitions refer to each other correctly");
        defs
    }

    /// Checks that what the definitions name in each other exists, and
    /// that work takes at least a tick.
    pub fn check(&self) -> Result<(), DataError> {
        for i in 0..self.terrain.len() {
            let def = self.terrain.get(TerrainId(i as u16));
            if let Some(mining) = &def.mining {
                self.item(&mining.item)?;
                self.terrain
                    .id_of(&mining.leaves)
                    .ok_or_else(|| DataError::UnknownTerrain(mining.leaves.clone()))?;
                if mining.work == 0 {
                    return Err(work_needed(&def.id));
                }
            }
        }
        for i in 0..self.plants.len() {
            let def = self.plants.get(PlantId(i as u16));
            if let Some(chopping) = &def.chopping {
                self.item(&chopping.item)?;
                if chopping.work == 0 {
                    return Err(work_needed(&def.id));
                }
            }
        }
        Ok(())
    }

    fn item(&self, id: &str) -> Result<ItemId, DataError> {
        self.items
            .id_of(id)
            .ok_or_else(|| DataError::UnknownItem(id.to_owned()))
    }
}

fn work_needed(id: &str) -> DataError {
    DataError::Invalid {
        id: id.to_owned(),
        reason: "work must take at least 1 tick",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walls_are_mined_for_stone_and_trees_chopped_for_wood() {
        let defs = Defs::builtin();
        let wall = defs.terrain.get(defs.terrain.id_of("rock_wall").unwrap());
        let mining = wall.mining.as_ref().unwrap();
        assert_eq!(
            (mining.work, mining.item.as_str(), mining.count),
            (200, "stone", 20)
        );
        assert_eq!(mining.leaves, "rock");
        let tree = defs.plants.get(defs.plants.id_of("tree").unwrap());
        let chopping = tree.chopping.as_ref().unwrap();
        assert_eq!(
            (chopping.work, chopping.item.as_str(), chopping.count),
            (160, "wood", 25)
        );
    }

    #[test]
    fn refuses_work_that_names_unknown_things() {
        let mut defs = Defs::builtin();
        defs.items =
            ItemDefs::from_ron(r#"[(id: "gold", name: "Gold", stack_limit: 5, color: (0, 0, 0))]"#)
                .unwrap();
        assert!(matches!(defs.check(), Err(DataError::UnknownItem(id)) if id == "stone"));
    }
}
