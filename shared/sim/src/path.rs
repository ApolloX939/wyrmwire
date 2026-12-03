//! Pathfinding: A* over the tile map, 8 directions, no corner cutting.
//! Deterministic: ties are broken by fixed rules, so the same map and
//! request always give the same path.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::map::{TileMap, TilePos};
use crate::terrain::{TerrainDefs, TerrainId};

/// Cost multipliers for a step, in hundredths: straight and diagonal.
pub const STRAIGHT: u32 = 100;
pub const DIAGONAL: u32 = 141;

/// The 8 neighbors, in the fixed order they're tried.
const DIRECTIONS: [(i32, i32); 8] = [
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
    (1, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
];

/// A route from a start tile (not included) to the last tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub tiles: Vec<TilePos>,
    /// False when the target couldn't be reached and the path ends at the
    /// nearest reachable tile instead.
    pub reaches_target: bool,
    /// Total cost: each step's terrain path cost, times 1.41 for diagonals.
    pub cost: u64,
}

/// Finds paths using terrain path costs.
#[derive(Debug, Clone)]
pub struct Pathfinder {
    /// Path cost per terrain type; `None` where impassable.
    costs: Vec<Option<u32>>,
    /// Cheapest passable terrain, for the distance estimate.
    min_cost: u32,
}

impl Pathfinder {
    pub fn new(defs: &TerrainDefs) -> Self {
        let costs: Vec<Option<u32>> = (0..defs.len())
            .map(|i| {
                let def = defs.get(TerrainId(i as u16));
                def.passable.then_some(u32::from(def.path_cost))
            })
            .collect();
        let min_cost = costs.iter().flatten().copied().min().unwrap_or(1);
        Self { costs, min_cost }
    }

    /// The path cost of a tile, or `None` if it's impassable or off the map.
    pub fn tile_cost(&self, map: &TileMap, pos: TilePos) -> Option<u32> {
        self.costs[usize::from(map.terrain(pos)?.0)]
    }

    pub fn passable(&self, map: &TileMap, pos: TilePos) -> bool {
        self.tile_cost(map, pos).is_some()
    }

    /// Whether a step between neighboring tiles is allowed: the
    /// destination is passable and a diagonal doesn't squeeze past an
    /// impassable corner.
    pub fn can_step(&self, map: &TileMap, from: TilePos, to: TilePos) -> bool {
        if !self.passable(map, to) {
            return false;
        }
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        dx == 0
            || dy == 0
            || (self.passable(map, TilePos::new(from.x + dx, from.y))
                && self.passable(map, TilePos::new(from.x, from.y + dy)))
    }

    /// The cost of stepping onto `to` from a neighbor, in hundredths:
    /// its path cost times 100, or times 141 for a diagonal.
    pub fn step_cost(&self, map: &TileMap, from: TilePos, to: TilePos) -> u32 {
        let tile = self.tile_cost(map, to).expect("step checked");
        let factor = if from.x != to.x && from.y != to.y {
            DIAGONAL
        } else {
            STRAIGHT
        };
        tile * factor
    }

    /// A lower bound on the cost between two tiles, in hundredths.
    fn estimate(&self, a: TilePos, b: TilePos) -> u64 {
        let dx = u64::from(a.x.abs_diff(b.x));
        let dy = u64::from(a.y.abs_diff(b.y));
        let (low, high) = (dx.min(dy), dx.max(dy));
        (low * u64::from(DIAGONAL) + (high - low) * u64::from(STRAIGHT)) * u64::from(self.min_cost)
    }

    /// Finds the cheapest path. If the target can't be reached (or is
    /// impassable or off the map), the path goes to the reachable tile
    /// nearest the target. `None` if the start is off the map or
    /// impassable.
    pub fn find(&self, map: &TileMap, start: TilePos, target: TilePos) -> Option<Path> {
        if !self.passable(map, start) {
            return None;
        }
        let width = map.width() as usize;
        let count = width * map.height() as usize;
        let index = |p: TilePos| p.y as usize * width + p.x as usize;
        let pos_of = |i: usize| TilePos::new((i % width) as i32, (i / width) as i32);

        // Each tile's path cost (0 = impassable), copied out of the chunks
        // once so the search below only does array lookups.
        let height = map.height() as i32;
        let mut grid = vec![0u32; count];
        for y in 0..height {
            for x in 0..width as i32 {
                let pos = TilePos::new(x, y);
                grid[index(pos)] = self.tile_cost(map, pos).unwrap_or(0);
            }
        }
        let open_at = |x: i32, y: i32| grid[y as usize * width + x as usize] != 0;

        let mut cost = vec![u64::MAX; count];
        let mut came_from = vec![usize::MAX; count];
        let mut done = vec![false; count];
        // Ordered by estimated total, then distance left, then position,
        // so ties always resolve the same way.
        let mut open = BinaryHeap::new();

        let start_i = index(start);
        cost[start_i] = 0;
        let start_left = self.estimate(start, target);
        open.push(Reverse((start_left, start_left, start_i)));
        let mut best = (start_left, 0, start_i);

        while let Some(Reverse((_, left, i))) = open.pop() {
            if done[i] {
                continue;
            }
            done[i] = true;
            let here = pos_of(i);
            if here == target {
                return Some(self.path(&came_from, &cost, i, true, pos_of));
            }
            if (left, cost[i], i) < best {
                best = (left, cost[i], i);
            }
            for (dx, dy) in DIRECTIONS {
                let next = TilePos::new(here.x + dx, here.y + dy);
                if next.x < 0 || next.y < 0 || next.x >= width as i32 || next.y >= height {
                    continue;
                }
                let next_i = index(next);
                let tile = grid[next_i];
                if tile == 0 {
                    continue;
                }
                let diagonal = dx != 0 && dy != 0;
                // No squeezing diagonally past an impassable corner.
                if diagonal && !(open_at(here.x + dx, here.y) && open_at(here.x, here.y + dy)) {
                    continue;
                }
                let step = tile * if diagonal { DIAGONAL } else { STRAIGHT };
                let next_cost = cost[i] + u64::from(step);
                if next_cost < cost[next_i] {
                    cost[next_i] = next_cost;
                    came_from[next_i] = i;
                    let next_left = self.estimate(next, target);
                    open.push(Reverse((next_cost + next_left, next_left, next_i)));
                }
            }
        }
        Some(self.path(&came_from, &cost, best.2, false, pos_of))
    }

    fn path(
        &self,
        came_from: &[usize],
        cost: &[u64],
        end: usize,
        reaches_target: bool,
        pos_of: impl Fn(usize) -> TilePos,
    ) -> Path {
        let mut tiles = Vec::new();
        let mut i = end;
        while came_from[i] != usize::MAX {
            tiles.push(pos_of(i));
            i = came_from[i];
        }
        tiles.reverse();
        Path {
            tiles,
            reaches_target,
            cost: cost[end] / 100,
        }
    }

    /// The passable tile nearest to `pos`, or `None` if nothing on the map
    /// is passable.
    pub fn nearest_passable(&self, map: &TileMap, pos: TilePos) -> Option<TilePos> {
        nearest_tile(map, pos, |tile| self.passable(map, tile))
    }
}

/// The tile nearest to `pos` (by walking distance on open ground) that
/// `keep` accepts, or `None`. Ties go to the lowest row, then column.
pub fn nearest_tile(
    map: &TileMap,
    pos: TilePos,
    keep: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    let mut best: Option<(u64, i32, i32)> = None;
    for y in 0..map.height() as i32 {
        for x in 0..map.width() as i32 {
            let tile = TilePos::new(x, y);
            if keep(tile) {
                let dx = u64::from(x.abs_diff(pos.x));
                let dy = u64::from(y.abs_diff(pos.y));
                let (low, high) = (dx.min(dy), dx.max(dy));
                let distance = low * u64::from(DIAGONAL) + (high - low) * u64::from(STRAIGHT);
                let key = (distance, y, x);
                if best.is_none_or(|b| key < b) {
                    best = Some(key);
                }
            }
        }
    }
    best.map(|(_, y, x)| TilePos::new(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct World {
        defs: TerrainDefs,
        map: TileMap,
    }

    /// A map drawn as text: `.` soil, `~` deep water, `s` sand, `w`
    /// shallow water.
    fn world(rows: &[&str]) -> World {
        let defs = TerrainDefs::builtin();
        let mut map = TileMap::new(
            rows[0].len() as u32,
            rows.len() as u32,
            defs.id_of("soil").unwrap(),
        )
        .unwrap();
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate() {
                let id = match c {
                    '.' => "soil",
                    '~' => "deep_water",
                    's' => "sand",
                    'w' => "shallow_water",
                    other => panic!("unknown tile {other:?}"),
                };
                map.set_terrain(TilePos::new(x as i32, y as i32), defs.id_of(id).unwrap());
            }
        }
        World { defs, map }
    }

    fn find(world: &World, from: (i32, i32), to: (i32, i32)) -> Option<Path> {
        Pathfinder::new(&world.defs).find(
            &world.map,
            TilePos::new(from.0, from.1),
            TilePos::new(to.0, to.1),
        )
    }

    fn tiles(path: &Path) -> Vec<(i32, i32)> {
        path.tiles.iter().map(|p| (p.x, p.y)).collect()
    }

    #[test]
    fn walks_straight_on_open_ground() {
        let w = world(&["....."]);
        let path = find(&w, (0, 0), (4, 0)).unwrap();
        assert_eq!(tiles(&path), [(1, 0), (2, 0), (3, 0), (4, 0)]);
        assert!(path.reaches_target);
    }

    #[test]
    fn takes_diagonals() {
        let w = world(&["....", "....", "...."]);
        let path = find(&w, (0, 0), (2, 2)).unwrap();
        assert_eq!(tiles(&path), [(1, 1), (2, 2)]);
    }

    #[test]
    fn a_path_to_where_you_are_is_empty() {
        let w = world(&["..."]);
        let path = find(&w, (1, 0), (1, 0)).unwrap();
        assert!(path.tiles.is_empty());
        assert!(path.reaches_target);
    }

    #[test]
    fn goes_around_water() {
        let w = world(&[".....", ".~~~.", "....."]);
        let path = find(&w, (2, 0), (2, 2)).unwrap();
        assert!(path.reaches_target);
        // Around the end of the water; no diagonal squeezes past it.
        assert_eq!(path.tiles.len(), 6, "{:?}", tiles(&path));
    }

    #[test]
    fn does_not_cut_corners() {
        // Going from (0,1) to (1,0) diagonally would squeeze past water.
        let w = world(&["~.", ".."]);
        let path = find(&w, (0, 1), (1, 0)).unwrap();
        assert_eq!(tiles(&path), [(1, 1), (1, 0)]);
    }

    #[test]
    fn prefers_cheaper_ground() {
        // Straight through shallow water costs 3x; going around is cheaper.
        let w = world(&[".....", ".www.", "....."]);
        let path = find(&w, (0, 1), (4, 1)).unwrap();
        assert!(
            path.tiles.iter().all(|t| t.y != 1 || t.x == 4),
            "{:?}",
            tiles(&path)
        );
    }

    #[test]
    fn reports_the_cost() {
        let w = world(&["..s"]);
        // Two straight steps: soil (100) then sand (130).
        assert_eq!(find(&w, (0, 0), (2, 0)).unwrap().cost, 230);
        let d = world(&["..", ".."]);
        // One diagonal step onto soil: 100 * 1.41.
        assert_eq!(find(&d, (0, 0), (1, 1)).unwrap().cost, 141);
    }

    #[test]
    fn unreachable_targets_get_as_close_as_possible() {
        let w = world(&["...~.", "...~.", "...~."]);
        let path = find(&w, (0, 1), (4, 1)).unwrap();
        assert!(!path.reaches_target);
        assert_eq!(path.tiles.last(), Some(&TilePos::new(2, 1)));
    }

    #[test]
    fn impassable_targets_get_as_close_as_possible() {
        let w = world(&["..~~"]);
        let path = find(&w, (0, 0), (3, 0)).unwrap();
        assert!(!path.reaches_target);
        assert_eq!(tiles(&path), [(1, 0)]);
    }

    #[test]
    fn targets_off_the_map_get_as_close_as_possible() {
        let w = world(&["..."]);
        let path = find(&w, (0, 0), (10, 0)).unwrap();
        assert!(!path.reaches_target);
        assert_eq!(path.tiles.last(), Some(&TilePos::new(2, 0)));
    }

    #[test]
    fn no_path_from_off_the_map_or_from_water() {
        let w = world(&["~.."]);
        assert!(find(&w, (-1, 0), (2, 0)).is_none());
        assert!(find(&w, (0, 0), (2, 0)).is_none());
    }

    #[test]
    fn the_same_request_gives_the_same_path() {
        let w = world(&["........", "..~~~...", "........", "...~~~..", "........"]);
        let first = tiles(&find(&w, (0, 0), (7, 4)).unwrap());
        for _ in 0..10 {
            assert_eq!(tiles(&find(&w, (0, 0), (7, 4)).unwrap()), first);
        }
    }

    #[test]
    fn long_expensive_paths_do_not_overflow() {
        let defs = TerrainDefs::from_ron(
            r#"[(id: "bog", name: "Bog", passable: true, path_cost: 65535, fertility: 0, color: (0, 0, 0))]"#,
        )
        .unwrap();
        let map = TileMap::new(800, 1, TerrainId(0)).unwrap();
        let path = Pathfinder::new(&defs)
            .find(&map, TilePos::new(0, 0), TilePos::new(799, 0))
            .unwrap();
        assert!(path.reaches_target);
        assert_eq!(path.cost, 799 * 65_535);
    }

    #[test]
    fn finds_the_nearest_passable_tile() {
        let w = world(&["~~~~~", "~~~~~", "~~~.."]);
        let finder = Pathfinder::new(&w.defs);
        assert_eq!(
            finder.nearest_passable(&w.map, TilePos::new(1, 1)),
            Some(TilePos::new(3, 2))
        );
        assert_eq!(
            finder.nearest_passable(&w.map, TilePos::new(4, 2)),
            Some(TilePos::new(4, 2))
        );
    }
}
