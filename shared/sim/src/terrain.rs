//! Terrain types, defined in `shared/data/terrain.ron`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub use crate::data::DataError;
use crate::data::index_ids;

/// The built-in terrain file, embedded in every binary.
const BUILTIN: &str = include_str!("../../data/terrain.ron");

/// A terrain type, as its position in the definitions list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TerrainId(pub u16);

/// A color, for drawing until there's art.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// One terrain type.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainDef {
    pub id: String,
    pub name: String,
    pub passable: bool,
    /// Movement cost, 100 = normal. Ignored when not passable.
    pub path_cost: u16,
    /// Percent, 100 = normal soil.
    pub fertility: u16,
    pub color: Rgb,
    /// Water: colonists don't start in it.
    #[serde(default)]
    pub water: bool,
    /// What mining it takes and gives, if it can be mined.
    #[serde(default)]
    pub mining: Option<Mining>,
}

/// Mining a terrain type: `work` ticks give `count` of `item` and leave
/// the terrain `leaves`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mining {
    pub work: u32,
    pub item: String,
    pub count: u32,
    pub leaves: String,
}

/// All terrain types.
#[derive(Debug, Clone)]
pub struct TerrainDefs {
    defs: Vec<TerrainDef>,
    by_id: HashMap<String, u16>,
}

impl TerrainDefs {
    /// The terrain built into the game.
    pub fn builtin() -> Self {
        Self::from_ron(BUILTIN).expect("built-in terrain data is valid")
    }

    /// Reads and checks terrain definitions.
    pub fn from_ron(text: &str) -> Result<Self, DataError> {
        let defs: Vec<TerrainDef> = ron::from_str(text)?;
        let by_id = index_ids(defs.iter().map(|def| def.id.as_str()))?;
        if let Some(def) = defs.iter().find(|def| def.passable && def.path_cost == 0) {
            return Err(DataError::Invalid {
                id: def.id.clone(),
                reason: "passable terrain needs a path_cost above 0",
            });
        }
        Ok(Self { defs, by_id })
    }

    /// The definition for a terrain type.
    pub fn get(&self, id: TerrainId) -> &TerrainDef {
        &self.defs[usize::from(id.0)]
    }

    /// Looks up a terrain type by its text id, such as `"soil"`.
    pub fn id_of(&self, id: &str) -> Option<TerrainId> {
        self.by_id.get(id).copied().map(TerrainId)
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

    const TWO: &str = r#"[
        (id: "soil", name: "Soil", passable: true, path_cost: 100, fertility: 100, color: (120, 85, 60)),
        (id: "deep_water", name: "Deep water", passable: false, path_cost: 0, fertility: 0, color: (30, 60, 140)),
    ]"#;

    #[test]
    fn reads_definitions() {
        let defs = TerrainDefs::from_ron(TWO).unwrap();
        assert_eq!(defs.len(), 2);
        let soil = defs.id_of("soil").unwrap();
        let def = defs.get(soil);
        assert_eq!(def.name, "Soil");
        assert!(def.passable);
        assert_eq!(def.path_cost, 100);
        assert_eq!(def.fertility, 100);
        assert_eq!(def.color, Rgb(120, 85, 60));
        assert!(!defs.get(defs.id_of("deep_water").unwrap()).passable);
        assert_eq!(defs.id_of("lava"), None);
    }

    #[test]
    fn ids_follow_file_order() {
        let defs = TerrainDefs::from_ron(TWO).unwrap();
        assert_eq!(defs.id_of("soil"), Some(TerrainId(0)));
        assert_eq!(defs.id_of("deep_water"), Some(TerrainId(1)));
    }

    #[test]
    fn refuses_duplicate_ids() {
        let dup = r#"[
            (id: "soil", name: "Soil", passable: true, path_cost: 100, fertility: 100, color: (0, 0, 0)),
            (id: "soil", name: "Soil again", passable: true, path_cost: 100, fertility: 100, color: (0, 0, 0)),
        ]"#;
        assert!(matches!(
            TerrainDefs::from_ron(dup),
            Err(DataError::DuplicateId(id)) if id == "soil"
        ));
    }

    #[test]
    fn refuses_an_empty_list() {
        assert!(matches!(TerrainDefs::from_ron("[]"), Err(DataError::Empty)));
    }

    #[test]
    fn passable_terrain_needs_a_path_cost() {
        let free = r#"[(id: "mud", name: "Mud", passable: true, path_cost: 0, fertility: 0, color: (0, 0, 0))]"#;
        assert!(matches!(
            TerrainDefs::from_ron(free),
            Err(DataError::Invalid { id, .. }) if id == "mud"
        ));
    }

    #[test]
    fn refuses_unknown_fields_and_bad_syntax() {
        let typo = r#"[(id: "a", name: "A", passable: true, path_cost: 1, fertility: 0, colors: (0, 0, 0))]"#;
        assert!(matches!(
            TerrainDefs::from_ron(typo),
            Err(DataError::Parse(_))
        ));
        assert!(matches!(
            TerrainDefs::from_ron("[("),
            Err(DataError::Parse(_))
        ));
    }

    #[test]
    fn water_is_flagged_and_defaults_to_false() {
        let defs = TerrainDefs::from_ron(TWO).unwrap();
        assert!(!defs.get(defs.id_of("soil").unwrap()).water);
        let wet = r#"[(id: "lake", name: "Lake", passable: false, path_cost: 0, fertility: 0, color: (0, 0, 0), water: true)]"#;
        let defs = TerrainDefs::from_ron(wet).unwrap();
        assert!(defs.get(TerrainId(0)).water);
        let builtin = TerrainDefs::builtin();
        for (id, water) in [
            ("shallow_water", true),
            ("deep_water", true),
            ("sand", false),
            ("rock", false),
        ] {
            assert_eq!(builtin.get(builtin.id_of(id).unwrap()).water, water, "{id}");
        }
    }

    #[test]
    fn built_in_terrain_loads() {
        let defs = TerrainDefs::builtin();
        for id in [
            "soil",
            "grass",
            "sand",
            "rock",
            "shallow_water",
            "deep_water",
            "rock_wall",
        ] {
            assert!(defs.id_of(id).is_some(), "{id}");
        }
        assert!(defs.get(defs.id_of("rock").unwrap()).passable);
        assert!(!defs.get(defs.id_of("rock_wall").unwrap()).passable);
    }
}
