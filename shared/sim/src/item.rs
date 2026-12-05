//! Item types, defined in `shared/data/items.ron`, and dropping items on
//! the ground: each tile holds at most one stack, of one item type, up to
//! the type's stack limit.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::data::{DataError, index_ids};
use crate::map::{TileMap, TilePos};
use crate::path::{DIAGONAL, Pathfinder, STRAIGHT};
use crate::terrain::Rgb;

/// The built-in item file, embedded in every binary.
const BUILTIN: &str = include_str!("../../data/items.ron");

/// How far from where items are dropped they may land, in tiles (diagonal
/// steps count as about 1.4).
pub const DROP_RADIUS: u32 = 10;

/// An item type, as its position in the definitions list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemId(pub u16);

/// Items lying on one tile, or carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack {
    pub item: ItemId,
    /// 1 to the item's stack limit.
    pub count: u16,
}

/// One item type.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemDef {
    pub id: String,
    pub name: String,
    /// The most one tile can hold.
    pub stack_limit: u16,
    pub color: Rgb,
}

/// All item types.
#[derive(Debug, Clone)]
pub struct ItemDefs {
    defs: Vec<ItemDef>,
    by_id: HashMap<String, u16>,
}

impl ItemDefs {
    /// The items built into the game.
    pub fn builtin() -> Self {
        Self::from_ron(BUILTIN).expect("built-in item data is valid")
    }

    /// Reads and checks item definitions.
    pub fn from_ron(text: &str) -> Result<Self, DataError> {
        let defs: Vec<ItemDef> = ron::from_str(text)?;
        let by_id = index_ids(defs.iter().map(|def| def.id.as_str()))?;
        if let Some(def) = defs.iter().find(|def| def.stack_limit == 0) {
            return Err(DataError::Invalid {
                id: def.id.clone(),
                reason: "stack_limit must be at least 1",
            });
        }
        Ok(Self { defs, by_id })
    }

    /// The definition for an item type.
    pub fn get(&self, id: ItemId) -> &ItemDef {
        &self.defs[usize::from(id.0)]
    }

    /// Looks up an item type by its text id, such as `"stone"`.
    pub fn id_of(&self, id: &str) -> Option<ItemId> {
        self.by_id.get(id).copied().map(ItemId)
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }
}

/// There wasn't room within [`DROP_RADIUS`] for everything dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("no room nearby for the items")]
pub struct NoRoom;

/// Drops `count` of `item` at `at`: onto that tile and then the nearest
/// ones with room (empty, or a stack of the same item below its limit),
/// within [`DROP_RADIUS`]. Items land only on tiles colonists can walk on.
/// If they don't all fit, nothing is dropped. Returns the tiles they
/// landed on.
pub fn drop_items(
    map: &mut TileMap,
    pathfinder: &Pathfinder,
    items: &ItemDefs,
    at: TilePos,
    item: ItemId,
    count: u32,
) -> Result<Vec<TilePos>, NoRoom> {
    let limit = items.get(item).stack_limit;
    let mut left = count;
    let mut plan: Vec<(TilePos, u16)> = Vec::new();
    for pos in tiles_near(map, at) {
        if left == 0 {
            break;
        }
        if !pathfinder.passable(map, pos) {
            continue;
        }
        let held = match map.stack(pos) {
            None => 0,
            Some(stack) if stack.item == item => stack.count,
            Some(_) => continue,
        };
        let room = u32::from(limit.saturating_sub(held));
        let put = room.min(left);
        if put > 0 {
            plan.push((pos, held + put as u16));
            left -= put;
        }
    }
    if left > 0 {
        return Err(NoRoom);
    }
    for &(pos, count) in &plan {
        map.set_stack(pos, Some(Stack { item, count }));
    }
    Ok(plan.into_iter().map(|(pos, _)| pos).collect())
}

/// The tiles on the map within [`DROP_RADIUS`] of `at`, nearest first (in
/// row order between tiles as near).
fn tiles_near(map: &TileMap, at: TilePos) -> impl Iterator<Item = TilePos> + '_ {
    drop_offsets()
        .iter()
        .map(move |&(dx, dy)| TilePos::new(at.x + dx, at.y + dy))
        .filter(|&pos| map.contains(pos))
}

/// The offsets within [`DROP_RADIUS`], nearest first, then by row: the
/// same order for every drop, so it's worked out once.
fn drop_offsets() -> &'static [(i32, i32)] {
    static OFFSETS: OnceLock<Vec<(i32, i32)>> = OnceLock::new();
    OFFSETS.get_or_init(|| {
        let radius = DROP_RADIUS as i32;
        let mut near = Vec::new();
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (ax, ay) = (dx.unsigned_abs(), dy.unsigned_abs());
                let (low, high) = (ax.min(ay), ax.max(ay));
                let distance = low * DIAGONAL + (high - low) * STRAIGHT;
                if distance <= DROP_RADIUS * STRAIGHT {
                    near.push((distance, dy, dx));
                }
            }
        }
        near.sort_unstable();
        near.into_iter().map(|(_, dy, dx)| (dx, dy)).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Defs;
    use crate::map::TileMap;
    use crate::path::Pathfinder;

    fn defs() -> Defs {
        Defs::builtin()
    }

    fn stone() -> ItemId {
        defs().items.id_of("stone").unwrap()
    }

    fn wood() -> ItemId {
        defs().items.id_of("wood").unwrap()
    }

    fn soil_map() -> TileMap {
        TileMap::new(30, 30, defs().terrain.id_of("soil").unwrap()).unwrap()
    }

    fn drop(
        map: &mut TileMap,
        at: (i32, i32),
        item: ItemId,
        count: u32,
    ) -> Result<Vec<TilePos>, NoRoom> {
        let defs = defs();
        drop_items(
            map,
            &Pathfinder::new(&defs),
            &defs.items,
            TilePos::new(at.0, at.1),
            item,
            count,
        )
    }

    fn at(map: &TileMap, x: i32, y: i32) -> Option<(ItemId, u16)> {
        map.stack(TilePos::new(x, y)).map(|s| (s.item, s.count))
    }

    #[test]
    fn built_in_items_load() {
        let items = defs().items;
        for id in ["stone", "wood"] {
            let item = items.id_of(id).unwrap();
            assert_eq!(items.get(item).stack_limit, 75, "{id}");
        }
        assert_eq!(items.get(stone()).name, "Stone");
        assert_eq!(items.id_of("gold"), None);
    }

    #[test]
    fn refuses_a_stack_limit_of_0() {
        let bad = r#"[(id: "dust", name: "Dust", stack_limit: 0, color: (0, 0, 0))]"#;
        assert!(matches!(
            ItemDefs::from_ron(bad),
            Err(DataError::Invalid { id, .. }) if id == "dust"
        ));
    }

    #[test]
    fn a_drop_fills_its_tile_then_the_nearest_ones() {
        let mut map = soil_map();
        drop(&mut map, (5, 5), stone(), 100).unwrap();
        assert_eq!(at(&map, 5, 5), Some((stone(), 75)));
        // Of the four nearest tiles, the first in row order.
        assert_eq!(at(&map, 5, 4), Some((stone(), 25)));
        assert_eq!(at(&map, 4, 5), None);
    }

    #[test]
    fn a_drop_tops_up_a_stack_of_the_same_item_and_skips_others() {
        let mut map = soil_map();
        drop(&mut map, (5, 5), stone(), 70).unwrap();
        drop(&mut map, (5, 4), wood(), 10).unwrap();
        drop(&mut map, (5, 5), stone(), 10).unwrap();
        assert_eq!(at(&map, 5, 5), Some((stone(), 75)));
        assert_eq!(at(&map, 5, 4), Some((wood(), 10)));
        assert_eq!(at(&map, 4, 5), Some((stone(), 5)));
    }

    #[test]
    fn items_land_on_walkable_tiles_shallow_water_included() {
        let d = defs();
        let mut map = soil_map();
        let tile = |name| d.terrain.id_of(name).unwrap();
        map.set_terrain(TilePos::new(5, 5), tile("rock_wall"));
        map.set_terrain(TilePos::new(5, 4), tile("deep_water"));
        map.set_plant(TilePos::new(4, 5), d.plants.id_of("tree"));
        map.set_terrain(TilePos::new(6, 5), tile("shallow_water"));
        drop(&mut map, (5, 5), wood(), 5).unwrap();
        assert_eq!(at(&map, 5, 5), None);
        assert_eq!(at(&map, 5, 4), None);
        assert_eq!(at(&map, 4, 5), None);
        assert_eq!(at(&map, 6, 5), Some((wood(), 5)));
    }

    #[test]
    fn without_room_nearby_nothing_is_dropped() {
        let d = defs();
        let wall = d.terrain.id_of("rock_wall").unwrap();
        let mut map = TileMap::new(40, 40, wall).unwrap();
        // Room for 2 stacks, 11 tiles away: too far.
        map.set_terrain(TilePos::new(16, 5), d.terrain.id_of("soil").unwrap());
        map.set_terrain(TilePos::new(5, 5), d.terrain.id_of("soil").unwrap());
        map.set_terrain(TilePos::new(5, 6), d.terrain.id_of("soil").unwrap());
        assert_eq!(drop(&mut map, (5, 5), stone(), 151), Err(NoRoom));
        assert_eq!(at(&map, 5, 5), None);
        assert_eq!(at(&map, 5, 6), None);
        drop(&mut map, (5, 5), stone(), 150).unwrap();
        assert_eq!(at(&map, 5, 6), Some((stone(), 75)));
        assert_eq!(at(&map, 16, 5), None);
    }
}
