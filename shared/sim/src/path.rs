//! Pathfinding: A* over the tile map, 8 directions, no corner cutting.
//! Deterministic: ties are broken by fixed rules, so the same map and
//! request always give the same path.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use serde::{Deserialize, Serialize};

use crate::data::Defs;
use crate::map::{TileMap, TilePos};
use crate::plant::PlantId;
use crate::terrain::TerrainId;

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

/// No tile: marks the start of a route in `came_from`.
const NONE: u32 = u32::MAX;

/// A search in progress. Every route it reports (best guesses and the
/// final path) follows the same tree of explored tiles from the start, so
/// a colonist walking a guess can always walk back to where a newer route
/// branches off.
#[derive(Debug, Clone)]
pub struct Search {
    start: TilePos,
    target: TilePos,
    width: u32,
    height: u32,
    /// Cheapest known cost from the start, in hundredths.
    cost: Vec<u64>,
    came_from: Vec<u32>,
    /// Explored: the cost is final.
    done: Vec<bool>,
    /// Ordered by estimated total, then distance left, then position, so
    /// ties always resolve the same way.
    open: BinaryHeap<Reverse<(u64, u64, u32)>>,
    /// The explored tile nearest the target: (estimate left, cost, index).
    best: (u64, u64, u32),
}

/// A search as saved: only the tiles it has reached, since most of a big
/// map's are untouched.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRecord {
    start: TilePos,
    target: TilePos,
    width: u32,
    height: u32,
    /// Reached tiles: index, cost, where from ([`NONE`] for the start),
    /// and whether explored.
    reached: Vec<(u32, u64, u32, bool)>,
    /// The open list, smallest first.
    open: Vec<(u64, u64, u32)>,
    best: (u64, u64, u32),
}

impl Search {
    /// The search, to save.
    pub fn record(&self) -> SearchRecord {
        let reached = (0..self.cost.len())
            .filter(|&i| self.cost[i] != u64::MAX || self.came_from[i] != NONE || self.done[i])
            .map(|i| (i as u32, self.cost[i], self.came_from[i], self.done[i]))
            .collect();
        let mut open: Vec<(u64, u64, u32)> = self.open.iter().map(|entry| entry.0).collect();
        open.sort_unstable();
        SearchRecord {
            start: self.start,
            target: self.target,
            width: self.width,
            height: self.height,
            reached,
            open,
            best: self.best,
        }
    }

    /// A saved search, on a map `width` by `height`. `None` if the record
    /// doesn't fit that map.
    pub fn from_record(record: SearchRecord, width: u32, height: u32) -> Option<Self> {
        if (record.width, record.height) != (width, height) {
            return None;
        }
        let count = width as usize * height as usize;
        let fits = |i: u32| (i as usize) < count;
        let on_map =
            |t: TilePos| t.x >= 0 && t.y >= 0 && (t.x as u32) < width && (t.y as u32) < height;
        if !on_map(record.start)
            || !fits(record.best.2)
            || record.open.iter().any(|entry| !fits(entry.2))
            || record
                .reached
                .iter()
                .any(|&(i, _, from, _)| !fits(i) || (from != NONE && !fits(from)))
        {
            return None;
        }
        let mut search = Self {
            start: record.start,
            target: record.target,
            width,
            height,
            cost: vec![u64::MAX; count],
            came_from: vec![NONE; count],
            done: vec![false; count],
            open: record.open.into_iter().map(Reverse).collect(),
            best: record.best,
        };
        for (i, cost, from, done) in record.reached {
            let i = i as usize;
            search.cost[i] = cost;
            search.came_from[i] = from;
            search.done[i] = done;
        }
        Some(search)
    }

    pub fn start(&self) -> TilePos {
        self.start
    }

    pub fn target(&self) -> TilePos {
        self.target
    }

    /// The route to the explored tile nearest the target so far.
    pub fn best_guess(&self) -> Path {
        self.path_to(self.best.2, false)
    }

    fn pos_of(&self, i: u32) -> TilePos {
        TilePos::new((i % self.width) as i32, (i / self.width) as i32)
    }

    fn path_to(&self, end: u32, reaches_target: bool) -> Path {
        let mut tiles = Vec::new();
        let mut i = end;
        while self.came_from[i as usize] != NONE {
            tiles.push(self.pos_of(i));
            i = self.came_from[i as usize];
        }
        tiles.reverse();
        Path {
            tiles,
            reaches_target,
            cost: self.cost[end as usize] / 100,
        }
    }
}

/// Finds paths using terrain path costs.
#[derive(Debug, Clone)]
pub struct Pathfinder {
    /// Path cost per terrain type; `None` where impassable.
    costs: Vec<Option<u32>>,
    /// Cheapest passable terrain, for the distance estimate.
    min_cost: u32,
    /// Whether each plant type can be walked through.
    plant_passable: Vec<bool>,
}

impl Pathfinder {
    pub fn new(defs: &Defs) -> Self {
        let terrain = &defs.terrain;
        let costs: Vec<Option<u32>> = (0..terrain.len())
            .map(|i| {
                let def = terrain.get(TerrainId(i as u16));
                def.passable.then_some(u32::from(def.path_cost))
            })
            .collect();
        let min_cost = costs.iter().flatten().copied().min().unwrap_or(1);
        let plants = &defs.plants;
        let plant_passable = (0..plants.len())
            .map(|i| plants.get(PlantId(i as u16)).passable)
            .collect();
        Self {
            costs,
            min_cost,
            plant_passable,
        }
    }

    /// The path cost of a tile, or `None` if it's impassable (by its
    /// terrain or its plant) or off the map.
    pub fn tile_cost(&self, map: &TileMap, pos: TilePos) -> Option<u32> {
        let cost = self.costs[usize::from(map.terrain(pos)?.0)];
        match map.plant(pos) {
            Some(plant) if !self.plant_passable[usize::from(plant.0)] => None,
            _ => cost,
        }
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
        let mut search = self.start_search(map, start, target)?;
        let mut unlimited = u32::MAX;
        Some(
            self.advance(&mut search, map, &mut unlimited)
                .expect("an unlimited budget finishes"),
        )
    }

    /// Starts a search that can run a little at a time with
    /// [`Pathfinder::advance`]. `None` if the start is off the map or
    /// impassable.
    pub fn start_search(&self, map: &TileMap, start: TilePos, target: TilePos) -> Option<Search> {
        if !self.passable(map, start) {
            return None;
        }
        let width = map.width();
        let count = width as usize * map.height() as usize;
        let start_i = start.y as u32 * width + start.x as u32;
        let left = self.estimate(start, target);
        let mut search = Search {
            start,
            target,
            width,
            height: map.height(),
            cost: vec![u64::MAX; count],
            came_from: vec![NONE; count],
            done: vec![false; count],
            open: BinaryHeap::new(),
            best: (left, 0, start_i),
        };
        search.cost[start_i as usize] = 0;
        search.open.push(Reverse((left, left, start_i)));
        Some(search)
    }

    /// Runs a search, exploring at most `budget` tiles and taking them off
    /// the budget. Returns the path once the search is done. It reads the
    /// map as it is now, so terrain changes between calls are seen.
    pub fn advance(&self, search: &mut Search, map: &TileMap, budget: &mut u32) -> Option<Path> {
        let width = search.width as i32;
        let height = search.height as i32;
        let index = |p: TilePos| (p.y * width + p.x) as u32;
        let open_at = |x: i32, y: i32| self.passable(map, TilePos::new(x, y));
        while *budget > 0 {
            let Some(Reverse((_, left, i))) = search.open.pop() else {
                // Explored everything reachable: settle for the nearest.
                return Some(search.path_to(search.best.2, false));
            };
            if search.done[i as usize] {
                continue;
            }
            *budget -= 1;
            search.done[i as usize] = true;
            let here = search.pos_of(i);
            if here == search.target {
                return Some(search.path_to(i, true));
            }
            let here_cost = search.cost[i as usize];
            if (left, here_cost, i) < search.best {
                search.best = (left, here_cost, i);
            }
            for (dx, dy) in DIRECTIONS {
                let next = TilePos::new(here.x + dx, here.y + dy);
                if next.x < 0 || next.y < 0 || next.x >= width || next.y >= height {
                    continue;
                }
                let Some(tile) = self.tile_cost(map, next) else {
                    continue;
                };
                let diagonal = dx != 0 && dy != 0;
                // No squeezing diagonally past an impassable corner.
                if diagonal && !(open_at(here.x + dx, here.y) && open_at(here.x, here.y + dy)) {
                    continue;
                }
                let step = tile * if diagonal { DIAGONAL } else { STRAIGHT };
                let next_i = index(next);
                let next_cost = here_cost + u64::from(step);
                if next_cost < search.cost[next_i as usize] {
                    search.cost[next_i as usize] = next_cost;
                    search.came_from[next_i as usize] = i;
                    let next_left = self.estimate(next, search.target);
                    search
                        .open
                        .push(Reverse((next_cost + next_left, next_left, next_i)));
                }
            }
        }
        None
    }

    /// The passable tile nearest to `pos`, or `None` if nothing on the map
    /// is passable.
    pub fn nearest_passable(&self, map: &TileMap, pos: TilePos) -> Option<TilePos> {
        nearest_tile(map, pos, |tile| self.passable(map, tile))
    }

    /// Labels each tile with its region: passable tiles that can walk to
    /// each other share a number from 1 up; impassable tiles get 0.
    /// Indexed by `y * width + x`.
    pub fn regions(&self, map: &TileMap) -> Vec<u32> {
        // On a grid with a border of impassable tiles, so neighbors never
        // fall off it.
        let (width, height) = (map.width() as usize, map.height() as usize);
        let wide = width + 2;
        let mut passable = vec![false; wide * (height + 2)];
        for y in 0..height {
            for x in 0..width {
                passable[(y + 1) * wide + x + 1] =
                    self.passable(map, TilePos::new(x as i32, y as i32));
            }
        }
        let mut padded = vec![0u32; passable.len()];
        let w = wide as isize;
        // A step and, for a diagonal, the two tiles beside it that must
        // be open too (as `can_step`).
        let steps: [(isize, Option<(isize, isize)>); 8] = DIRECTIONS.map(|(dx, dy)| {
            let (dx, dy) = (dx as isize, dy as isize);
            let corners = (dx != 0 && dy != 0).then_some((dx, dy * w));
            (dy * w + dx, corners)
        });
        let mut next = 0;
        let mut open = Vec::new();
        for y in 1..=height {
            for x in 1..=width {
                let first = y * wide + x;
                if padded[first] != 0 || !passable[first] {
                    continue;
                }
                next += 1;
                padded[first] = next;
                open.push(first);
                while let Some(here) = open.pop() {
                    for (offset, corners) in steps {
                        let to = here.wrapping_add_signed(offset);
                        if passable[to]
                            && padded[to] == 0
                            && corners.is_none_or(|(a, b)| {
                                passable[here.wrapping_add_signed(a)]
                                    && passable[here.wrapping_add_signed(b)]
                            })
                        {
                            padded[to] = next;
                            open.push(to);
                        }
                    }
                }
            }
        }
        let mut regions = Vec::with_capacity(width * height);
        for y in 1..=height {
            regions.extend_from_slice(&padded[y * wide + 1..y * wide + 1 + width]);
        }
        regions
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
    use crate::data::Defs;

    struct World {
        defs: Defs,
        map: TileMap,
    }

    /// A map drawn as text: `.` soil, `~` deep water, `s` sand, `w`
    /// shallow water, `T` a tree on soil.
    fn world(rows: &[&str]) -> World {
        let defs = Defs::builtin();
        let mut map = TileMap::new(
            rows[0].len() as u32,
            rows.len() as u32,
            defs.terrain.id_of("soil").unwrap(),
        )
        .unwrap();
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate() {
                let id = match c {
                    '.' => "soil",
                    '~' => "deep_water",
                    's' => "sand",
                    'w' => "shallow_water",
                    'T' => "soil",
                    other => panic!("unknown tile {other:?}"),
                };
                if c == 'T' {
                    map.set_plant(TilePos::new(x as i32, y as i32), defs.plants.id_of("tree"));
                }
                map.set_terrain(
                    TilePos::new(x as i32, y as i32),
                    defs.terrain.id_of(id).unwrap(),
                );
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
    fn regions_are_the_tiles_that_can_walk_to_each_other() {
        // Water splits the map; the diagonal gap at the bottom is too
        // tight to squeeze through.
        let w = world(&[
            "..~..", //
            "..~..", //
            "...~.", //
            "~~~~.", //
            ".~...", //
        ]);
        let regions = Pathfinder::new(&w.defs).regions(&w.map);
        let at = |x: usize, y: usize| regions[y * 5 + x];
        assert_eq!(at(2, 0), 0);
        let (left, right) = (at(0, 0), at(3, 0));
        assert!(left != 0 && right != 0 && left != right);
        assert_eq!(at(2, 2), left);
        assert_eq!(at(4, 4), right);
        assert_eq!(at(2, 4), right);
        let corner = at(0, 4);
        assert!(corner != 0 && corner != left && corner != right);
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
    fn trees_block_the_way() {
        let w = world(&[
            ".T...", //
            ".T...", //
            ".T...", //
            ".....", //
        ]);
        let finder = Pathfinder::new(&w.defs);
        assert!(!finder.passable(&w.map, TilePos::new(1, 0)));
        assert!(finder.passable(&w.map, TilePos::new(1, 3)));
        let path = find(&w, (0, 0), (2, 0)).unwrap();
        assert!(path.reaches_target);
        assert!(tiles(&path).contains(&(1, 3)), "{:?}", tiles(&path));
    }

    #[test]
    fn long_expensive_paths_do_not_overflow() {
        let defs = Defs {
            terrain: crate::terrain::TerrainDefs::from_ron(
                r#"[(id: "bog", name: "Bog", passable: true, path_cost: 65535, fertility: 0, color: (0, 0, 0))]"#,
            )
            .unwrap(),
            ..Defs::builtin()
        };
        let map = TileMap::new(800, 1, TerrainId(0)).unwrap();
        let path = Pathfinder::new(&defs)
            .find(&map, TilePos::new(0, 0), TilePos::new(799, 0))
            .unwrap();
        assert!(path.reaches_target);
        assert_eq!(path.cost, 799 * 65_535);
    }

    const MAZE: [&str; 7] = [
        "..........",
        ".~~~~~~~~.",
        ".~......~.",
        ".~.~~~~.~.",
        ".~.~..~.~.",
        "...~..~...",
        "~~~~..~~~~",
    ];

    #[test]
    fn searches_can_pause_and_resume() {
        let w = world(&MAZE);
        let finder = Pathfinder::new(&w.defs);
        let (start, target) = (TilePos::new(0, 0), TilePos::new(4, 4));
        let mut search = finder.start_search(&w.map, start, target).unwrap();
        let mut calls = 0;
        let path = loop {
            calls += 1;
            let mut budget = 3;
            if let Some(path) = finder.advance(&mut search, &w.map, &mut budget) {
                break path;
            }
            assert_eq!(budget, 0, "a paused search uses its whole budget");
        };
        assert!(calls > 3, "only {calls} calls");
        assert_eq!(Some(path), finder.find(&w.map, start, target));
    }

    #[test]
    fn a_short_search_finishes_within_budget_and_returns_the_rest() {
        let w = world(&["....."]);
        let finder = Pathfinder::new(&w.defs);
        let mut search = finder
            .start_search(&w.map, TilePos::new(0, 0), TilePos::new(4, 0))
            .unwrap();
        let mut budget = 100;
        let path = finder.advance(&mut search, &w.map, &mut budget).unwrap();
        assert_eq!(path.tiles.len(), 4);
        assert!(budget > 90, "used {}", 100 - budget);
    }

    #[test]
    fn a_zero_budget_does_nothing() {
        let w = world(&["....."]);
        let finder = Pathfinder::new(&w.defs);
        let mut search = finder
            .start_search(&w.map, TilePos::new(0, 0), TilePos::new(4, 0))
            .unwrap();
        assert_eq!(finder.advance(&mut search, &w.map, &mut 0), None);
        assert!(search.best_guess().tiles.is_empty());
    }

    #[test]
    fn the_best_guess_is_a_walkable_route_from_the_start() {
        let w = world(&MAZE);
        let finder = Pathfinder::new(&w.defs);
        let start = TilePos::new(0, 0);
        let mut search = finder
            .start_search(&w.map, start, TilePos::new(4, 4))
            .unwrap();
        for _ in 0..6 {
            finder.advance(&mut search, &w.map, &mut 4);
            let guess = search.best_guess();
            assert!(!guess.reaches_target);
            let mut here = start;
            for &next in &guess.tiles {
                assert!(here.x.abs_diff(next.x) <= 1 && here.y.abs_diff(next.y) <= 1);
                assert!(finder.can_step(&w.map, here, next), "{here:?} -> {next:?}");
                here = next;
            }
        }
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
