//! Plant types, defined in `shared/data/plants.ron`. Plants grow on top of
//! the ground, one per tile at most, so the terrain under them stays.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::data::{DataError, index_ids};
use crate::terrain::Rgb;

/// The built-in plant file, embedded in every binary.
const BUILTIN: &str = include_str!("../../data/plants.ron");

/// A plant type, as its position in the definitions list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PlantId(pub u16);

/// One plant type.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantDef {
    pub id: String,
    pub name: String,
    /// Whether colonists can walk through it.
    pub passable: bool,
    pub color: Rgb,
    /// What chopping it down takes and gives, if it can be chopped.
    #[serde(default)]
    pub chopping: Option<Chopping>,
}

/// Chopping down a plant: `work` ticks give `count` of `item`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chopping {
    pub work: u32,
    pub item: String,
    pub count: u32,
}

/// All plant types.
#[derive(Debug, Clone)]
pub struct PlantDefs {
    defs: Vec<PlantDef>,
    by_id: HashMap<String, u16>,
}

impl PlantDefs {
    /// The plants built into the game.
    pub fn builtin() -> Self {
        Self::from_ron(BUILTIN).expect("built-in plant data is valid")
    }

    /// Reads and checks plant definitions.
    pub fn from_ron(text: &str) -> Result<Self, DataError> {
        let defs: Vec<PlantDef> = ron::from_str(text)?;
        let by_id = index_ids(defs.iter().map(|def| def.id.as_str()))?;
        Ok(Self { defs, by_id })
    }

    /// The definition for a plant type.
    pub fn get(&self, id: PlantId) -> &PlantDef {
        &self.defs[usize::from(id.0)]
    }

    /// Looks up a plant type by its text id, such as `"tree"`.
    pub fn id_of(&self, id: &str) -> Option<PlantId> {
        self.by_id.get(id).copied().map(PlantId)
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_plants_load_and_trees_block() {
        let defs = PlantDefs::builtin();
        let tree = defs.id_of("tree").unwrap();
        assert_eq!(tree, PlantId(0));
        assert_eq!(defs.get(tree).name, "Tree");
        assert!(!defs.get(tree).passable);
        assert_eq!(defs.id_of("cactus"), None);
    }

    #[test]
    fn refuses_duplicates_empty_lists_and_unknown_fields() {
        let dup = r#"[
            (id: "tree", name: "Tree", passable: false, color: (0, 0, 0)),
            (id: "tree", name: "Tree again", passable: false, color: (0, 0, 0)),
        ]"#;
        assert!(matches!(
            PlantDefs::from_ron(dup),
            Err(DataError::DuplicateId(id)) if id == "tree"
        ));
        assert!(matches!(PlantDefs::from_ron("[]"), Err(DataError::Empty)));
        let typo = r#"[(id: "tree", name: "Tree", passable: false, colors: (0, 0, 0))]"#;
        assert!(matches!(
            PlantDefs::from_ron(typo),
            Err(DataError::Parse(_))
        ));
    }
}
