//! Colonists working on their own: marks on the map say what to mine or
//! chop, and idle colonists take the nearest job they can reach (by
//! walking distance) of their most urgent work type.
//!
//! A job is reserved by the colonist doing it. Work done on a target is
//! kept on the map, not the colonist, so if the job is dropped (by a move
//! order, or because its items had no room nearby) whoever takes it next
//! carries on. A colonist that finds nothing doesn't look again until
//! something that could make a job appear changes (the map's work
//! version).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::colonist::{MapPathfinder, PathQueue, Position, Walker, order_walk};
use crate::data::Defs;
use crate::item::{ItemDefs, ItemId, Stack, drop_items};
use crate::map::{CHUNK_SIZE, ChunkPos, TileMap, TilePos};
use crate::map_sim::{ColonistId, MapDefs, Tick};
use crate::path::Pathfinder;
use crate::terrain::TerrainId;

/// How many work types there are.
pub const WORK_TYPES: usize = 3;

/// The highest (least urgent) numbered priority; 0 means off.
pub const MAX_PRIORITY: u8 = 4;

/// The priority of checked work, and of work checked in numbered mode.
pub const DEFAULT_PRIORITY: u8 = 3;

/// Ticks before a job whose items had no room nearby is tried again.
pub const RETRY_TICKS: u64 = 100;

/// Most items a colonist carries at once.
pub const CARRY_LIMIT: u16 = 75;

/// How far (in steps) from a haul's first stack a colonist looks for more
/// of the same item to fill up its load.
pub const TOP_UP_STEPS: u32 = 5;

/// The kinds of work, in their fixed order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum WorkType {
    Mining = 0,
    Chopping = 1,
    Hauling = 2,
}

impl WorkType {
    pub const ALL: [WorkType; WORK_TYPES] = [Self::Mining, Self::Chopping, Self::Hauling];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The work type at a position in the fixed order.
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// What a tile is marked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Mark {
    Mine,
    Chop,
    /// A stack to carry to a stockpile.
    Haul,
}

impl Mark {
    pub fn work(self) -> WorkType {
        match self {
            Self::Mine => WorkType::Mining,
            Self::Chop => WorkType::Chopping,
            Self::Haul => WorkType::Hauling,
        }
    }
}

/// What a mark command does to the tiles in its rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkTool {
    /// Marks the tiles that can be mined.
    Mine,
    /// Marks the tiles with a plant that can be chopped.
    Chop,
    /// Clears marks.
    Cancel,
    /// Marks the stacks outside stockpiles to be hauled.
    Haul,
}

/// A colonist's job: what work, on which tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub work: WorkType,
    pub target: TilePos,
}

/// A colonist's work: priorities, its job, and when it last looked for
/// one without luck.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Worker {
    /// By work type: 0 off, otherwise 1 (first) to [`MAX_PRIORITY`].
    pub priorities: [u8; WORK_TYPES],
    pub job: Option<Job>,
    /// The map's work version when this colonist last found no job.
    pub searched: Option<u64>,
    /// Items being hauled.
    pub carrying: Option<Stack>,
    /// Where the current haul's first stack lay: more of the same item is
    /// picked up within [`TOP_UP_STEPS`] of it.
    pub haul_from: Option<TilePos>,
}

impl Default for Worker {
    /// Everything checked, no job.
    fn default() -> Self {
        Self {
            priorities: [DEFAULT_PRIORITY; WORK_TYPES],
            job: None,
            searched: None,
            carrying: None,
            haul_from: None,
        }
    }
}

/// The map's work state besides the marks and the colonists' jobs.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkState {
    /// Numbered priorities instead of checkboxes.
    pub numbered: bool,
    /// Work done on targets so far, in ticks.
    pub progress: BTreeMap<TilePos, u32>,
    /// Targets whose items had no room, and the tick to try again.
    pub blocked: BTreeMap<TilePos, u64>,
    /// Goes up whenever a job might have appeared, so colonists that found
    /// none look again.
    pub version: u64,
    /// Targets whose progress changed since the last tick update. Only for
    /// sending: not saved or hashed.
    pub progress_changed: BTreeSet<TilePos>,
}

/// The order a colonist looks for work in: checked work types in the
/// fixed order, or by number and then the fixed order.
pub fn work_order(priorities: &[u8; WORK_TYPES], numbered: bool) -> Vec<WorkType> {
    let mut order: Vec<WorkType> = WorkType::ALL
        .into_iter()
        .filter(|work| priorities[work.index()] > 0)
        .collect();
    if numbered {
        order.sort_by_key(|work| priorities[work.index()]);
    }
    order
}

/// What finishing the work on a target takes and gives.
struct Yield {
    work: u32,
    item: ItemId,
    count: u32,
    /// The terrain left after mining; `None` for chopping (the plant goes).
    leaves: Option<TerrainId>,
}

/// How many ticks of work a mark on a tile takes, if the tile still fits
/// the mark.
pub fn work_needed(map: &TileMap, defs: &Defs, mark: Mark, pos: TilePos) -> Option<u32> {
    yield_of(map, defs, mark, pos).map(|found| found.work)
}

/// What a mark's work on a tile takes and gives, if the tile still fits
/// the mark.
fn yield_of(map: &TileMap, defs: &Defs, mark: Mark, pos: TilePos) -> Option<Yield> {
    match mark {
        Mark::Haul => None,
        Mark::Mine => {
            let mining = defs.terrain.get(map.terrain(pos)?).mining.as_ref()?;
            Some(Yield {
                work: mining.work,
                item: defs.items.id_of(&mining.item)?,
                count: mining.count,
                leaves: Some(defs.terrain.id_of(&mining.leaves)?),
            })
        }
        Mark::Chop => {
            let chopping = defs.plants.get(map.plant(pos)?).chopping.as_ref()?;
            Some(Yield {
                work: chopping.work,
                item: defs.items.id_of(&chopping.item)?,
                count: chopping.count,
                leaves: None,
            })
        }
    }
}

/// Applies a mark command to the tiles from `from` to `to` (both
/// included, clipped to the map). Returns whether any mark changed.
pub fn apply_marks(
    map: &mut TileMap,
    defs: &Defs,
    from: TilePos,
    to: TilePos,
    tool: MarkTool,
) -> bool {
    let (x0, x1) = (
        from.x.min(to.x).max(0),
        from.x.max(to.x).min(map.width() as i32 - 1),
    );
    let (y0, y1) = (
        from.y.min(to.y).max(0),
        from.y.max(to.y).min(map.height() as i32 - 1),
    );
    let mut changed = false;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let pos = TilePos::new(x, y);
            let mark = match tool {
                MarkTool::Cancel => None,
                MarkTool::Mine => Some(Mark::Mine),
                MarkTool::Chop => Some(Mark::Chop),
                MarkTool::Haul => Some(Mark::Haul),
            };
            let fits = match mark {
                None => true,
                Some(Mark::Haul) => map.stack(pos).is_some() && !map.zoned(pos),
                Some(mark) => yield_of(map, defs, mark, pos).is_some(),
            };
            if !fits {
                continue;
            }
            if map.mark(pos) != mark {
                map.set_mark(pos, mark);
                changed = true;
            }
        }
    }
    changed
}

/// Adds the tiles from `from` to `to` (both included) to the stockpile
/// zones, or takes them out. Only dry tiles colonists can walk on are
/// added; stacks on them no longer need hauling. Returns whether anything
/// changed.
pub fn apply_zones(
    map: &mut TileMap,
    pathfinder: &Pathfinder,
    defs: &Defs,
    from: TilePos,
    to: TilePos,
    add: bool,
) -> bool {
    let (x0, x1) = (
        from.x.min(to.x).max(0),
        from.x.max(to.x).min(map.width() as i32 - 1),
    );
    let (y0, y1) = (
        from.y.min(to.y).max(0),
        from.y.max(to.y).min(map.height() as i32 - 1),
    );
    let mut changed = false;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let pos = TilePos::new(x, y);
            let dry = map
                .terrain(pos)
                .is_some_and(|terrain| !defs.terrain.get(terrain).water);
            if add && !(dry && pathfinder.passable(map, pos)) {
                continue;
            }
            if map.zoned(pos) != add {
                map.set_zoned(pos, add);
                changed = true;
            }
            if add && map.mark(pos) == Some(Mark::Haul) {
                map.set_mark(pos, None);
            }
        }
    }
    changed
}

/// Marks the tiles items were dropped on for hauling, unless they're in a
/// stockpile.
fn mark_for_hauling(map: &mut TileMap, tiles: &[TilePos]) {
    for &pos in tiles {
        if !map.zoned(pos) && map.mark(pos).is_none() {
            map.set_mark(pos, Some(Mark::Haul));
        }
    }
}

/// Puts down what a colonist carries, on its tile and the nearest ones with
/// room, marked for hauling. If there's no room nearby, it keeps carrying.
pub(crate) fn put_down(
    map: &mut TileMap,
    pathfinder: &Pathfinder,
    items: &ItemDefs,
    at: TilePos,
    worker: &mut Worker,
) {
    worker.haul_from = None;
    let Some(load) = worker.carrying else {
        return;
    };
    if let Ok(tiles) = drop_items(map, pathfinder, items, at, load.item, u32::from(load.count)) {
        mark_for_hauling(map, &tiles);
        worker.carrying = None;
    }
}

/// Whether a colonist is idle: no job, and not walking or about to.
fn idle(worker: &Worker, walker: &Walker) -> bool {
    worker.job.is_none() && walker.target.is_none() && walker.path.is_empty() && !walker.searching()
}

/// Gives idle colonists the nearest job they can reach of their most
/// urgent work type, and starts them walking there.
#[allow(clippy::too_many_arguments)]
pub(crate) fn find_work(
    tick: Res<Tick>,
    map: Res<TileMap>,
    pathfinder: Res<MapPathfinder>,
    defs: Res<MapDefs>,
    mut state: ResMut<WorkState>,
    mut queue: ResMut<PathQueue>,
    mut colonists: Query<(&ColonistId, &Position, &mut Walker, &mut Worker)>,
) {
    let now = tick.0;
    let before = state.blocked.len();
    state.blocked.retain(|_, until| *until > now);
    if state.blocked.len() != before {
        state.version += 1;
    }
    let mut reserved: BTreeSet<TilePos> = colonists
        .iter()
        .filter_map(|(_, _, _, worker)| worker.job.map(|job| job.target))
        .collect();
    let mut ids: Vec<ColonistId> = colonists.iter().map(|(id, ..)| *id).collect();
    ids.sort();
    // Built once, when the first colonist needs it.
    let mut reach: Option<Reach> = None;
    for id in ids {
        let Some((&id, position, mut walker, mut worker)) =
            colonists.iter_mut().find(|(c, ..)| **c == id)
        else {
            continue;
        };
        if !idle(&worker, &walker) || worker.searched == Some(state.version) {
            continue;
        }
        if let Some(load) = worker.carrying {
            // Left holding items (put down where there was no room): take
            // them to a stockpile if there's room in one.
            match nearest_room(
                &map,
                &pathfinder.0,
                &defs.0.items,
                &reserved,
                position.0,
                load.item,
            ) {
                Some(dest) => {
                    reserved.insert(dest);
                    worker.job = Some(Job {
                        work: WorkType::Hauling,
                        target: dest,
                    });
                    walk_to(
                        &pathfinder.0,
                        &map,
                        &mut queue,
                        id,
                        position.0,
                        &mut walker,
                        dest,
                    );
                }
                None => worker.bypass_change_detection().searched = Some(state.version),
            }
            continue;
        }
        let reach = reach
            .get_or_insert_with(|| Reach::new(&map, &pathfinder.0, &defs.0, &state, &reserved));
        let starts = reach.start_regions(&map, &pathfinder.0, position.0);
        // Only work types with a job it can reach, so the search below
        // stops at the nearest one instead of covering the whole map.
        let order: Vec<WorkType> = work_order(&worker.priorities, state.numbered)
            .into_iter()
            .filter(|&work| reach.reachable(&map, &pathfinder.0, position.0, work))
            .collect();
        let available = |pos: TilePos| {
            let mark = map.mark(pos)?;
            let open = match mark {
                Mark::Haul => to_haul(&map, pos)
                    .is_some_and(|stack| starts.iter().any(|&r| reach.has_room(r, stack.item))),
                _ => yield_of(&map, &defs.0, mark, pos).is_some(),
            };
            (open && !reserved.contains(&pos) && !state.blocked.contains_key(&pos))
                .then_some(mark.work())
        };
        match nearest_job(&map, &pathfinder.0, position.0, &order, available) {
            Some((job, spot)) => {
                reach.take(job.target);
                reserved.insert(job.target);
                worker.job = Some(job);
                worker.bypass_change_detection().searched = None;
                if spot != position.0 {
                    order_walk(
                        &pathfinder.0,
                        &map,
                        &mut queue,
                        id,
                        position.0,
                        &mut walker,
                        spot,
                    );
                }
            }
            // Only the sim reads `searched`: don't send the colonist again.
            None => worker.bypass_change_detection().searched = Some(state.version),
        }
    }
}

/// Which free jobs can be reached from where: the map's regions, and
/// for each region the number of free jobs of each work type that can be
/// worked from it.
struct Reach {
    width: i32,
    regions: Vec<u32>,
    /// Each free job's work type and the regions it can be worked from.
    jobs: BTreeMap<TilePos, (WorkType, Vec<u32>)>,
    counts: BTreeMap<(u32, WorkType), u32>,
    /// Regions with a free, empty stockpile tile.
    empty_room: BTreeSet<u32>,
    /// Regions with a free stockpile tile holding some of an item, with
    /// room for more.
    item_room: BTreeSet<(u32, ItemId)>,
}

impl Reach {
    fn new(
        map: &TileMap,
        pathfinder: &Pathfinder,
        defs: &Defs,
        state: &WorkState,
        reserved: &BTreeSet<TilePos>,
    ) -> Self {
        let mut reach = Self {
            width: map.width() as i32,
            regions: pathfinder.regions(map),
            jobs: BTreeMap::new(),
            counts: BTreeMap::new(),
            empty_room: BTreeSet::new(),
            item_room: BTreeSet::new(),
        };
        for cy in 0..map.chunks_high() {
            for cx in 0..map.chunks_wide() {
                let chunk = map.chunk(ChunkPos { x: cx, y: cy }).expect("on the map");
                for (index, _) in chunk.zones().iter().enumerate().filter(|(_, z)| **z) {
                    let pos = TilePos::new(
                        (cx * CHUNK_SIZE) as i32 + (index as u32 % CHUNK_SIZE) as i32,
                        (cy * CHUNK_SIZE) as i32 + (index as u32 / CHUNK_SIZE) as i32,
                    );
                    let Some(region) = reach.region(map, pos) else {
                        continue;
                    };
                    if reserved.contains(&pos) {
                        continue;
                    }
                    match map.stack(pos) {
                        None => {
                            reach.empty_room.insert(region);
                        }
                        Some(stack) if stack.count < defs.items.get(stack.item).stack_limit => {
                            reach.item_room.insert((region, stack.item));
                        }
                        Some(_) => {}
                    }
                }
            }
        }
        for (pos, mark) in map.marks() {
            if reserved.contains(&pos) || state.blocked.contains_key(&pos) {
                continue;
            }
            let haul_item = match mark {
                Mark::Haul => match to_haul(map, pos) {
                    Some(stack) => Some(stack.item),
                    None => continue,
                },
                _ if yield_of(map, defs, mark, pos).is_none() => continue,
                _ => None,
            };
            let mut from: Vec<u32> = NEIGHBORS
                .iter()
                .map(|(dx, dy)| TilePos::new(pos.x + dx, pos.y + dy))
                .chain([pos])
                .filter_map(|spot| reach.region(map, spot))
                .filter(|&region| haul_item.is_none_or(|item| reach.has_room(region, item)))
                .collect();
            from.sort();
            from.dedup();
            for &region in &from {
                *reach.counts.entry((region, mark.work())).or_insert(0) += 1;
            }
            reach.jobs.insert(pos, (mark.work(), from));
        }
        reach
    }

    /// Whether a region has a free stockpile tile with room for an item.
    fn has_room(&self, region: u32, item: ItemId) -> bool {
        self.empty_room.contains(&region) || self.item_room.contains(&(region, item))
    }

    /// The regions a colonist at `start` can walk in: its own, or if it
    /// stands somewhere impassable, those of the neighbors it can step to.
    fn start_regions(&self, map: &TileMap, pathfinder: &Pathfinder, start: TilePos) -> Vec<u32> {
        match self.region(map, start) {
            Some(region) => vec![region],
            None => NEIGHBORS
                .iter()
                .map(|(dx, dy)| TilePos::new(start.x + dx, start.y + dy))
                .filter(|&next| map.contains(next) && pathfinder.can_step(map, start, next))
                .filter_map(|next| self.region(map, next))
                .collect(),
        }
    }

    /// The region of a passable tile on the map.
    fn region(&self, map: &TileMap, pos: TilePos) -> Option<u32> {
        if !map.contains(pos) {
            return None;
        }
        let region = self.regions[(pos.y * self.width + pos.x) as usize];
        (region != 0).then_some(region)
    }

    /// Whether a colonist at `start` can reach a free job of `work`. One
    /// standing somewhere impassable can step out to any passable
    /// neighbor, or work a job right next to it.
    fn reachable(
        &self,
        map: &TileMap,
        pathfinder: &Pathfinder,
        start: TilePos,
        work: WorkType,
    ) -> bool {
        let has = |region| self.counts.get(&(region, work)).is_some_and(|&n| n > 0);
        match self.region(map, start) {
            Some(region) => has(region),
            None => NEIGHBORS.iter().any(|(dx, dy)| {
                let next = TilePos::new(start.x + dx, start.y + dy);
                self.jobs.get(&next).is_some_and(|(w, _)| *w == work)
                    || (map.contains(next)
                        && pathfinder.can_step(map, start, next)
                        && self.region(map, next).is_some_and(has))
            }),
        }
    }

    /// Marks a job as taken.
    fn take(&mut self, target: TilePos) {
        if let Some((work, from)) = self.jobs.remove(&target) {
            for region in from {
                if let Some(n) = self.counts.get_mut(&(region, work)) {
                    *n -= 1;
                }
            }
        }
    }
}

/// A stack waiting to be hauled: marked, and not in a stockpile.
fn to_haul(map: &TileMap, pos: TilePos) -> Option<Stack> {
    (map.mark(pos) == Some(Mark::Haul) && !map.zoned(pos))
        .then(|| map.stack(pos))
        .flatten()
}

/// How many of an item a stockpile tile has room for: 0 if it isn't one,
/// can't be walked on, or holds another item.
fn room_for(
    map: &TileMap,
    pathfinder: &Pathfinder,
    items: &ItemDefs,
    pos: TilePos,
    item: ItemId,
) -> u16 {
    if !map.zoned(pos) || !pathfinder.passable(map, pos) {
        return 0;
    }
    let limit = items.get(item).stack_limit;
    match map.stack(pos) {
        None => limit,
        Some(stack) if stack.item == item => limit.saturating_sub(stack.count),
        Some(_) => 0,
    }
}

/// The nearest tile by walking from `start` (itself included) that
/// `accept` takes, within `max_steps` steps if given.
fn nearest_walk(
    map: &TileMap,
    pathfinder: &Pathfinder,
    start: TilePos,
    max_steps: Option<u32>,
    accept: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    if !map.contains(start) {
        return None;
    }
    let width = map.width() as usize;
    let index = |pos: TilePos| pos.y as usize * width + pos.x as usize;
    let mut cost = vec![u32::MAX; width * map.height() as usize];
    let mut steps = vec![0u32; cost.len()];
    let mut open = BinaryHeap::new();
    cost[index(start)] = 0;
    open.push(Reverse((0u32, start.y, start.x)));
    while let Some(Reverse((here_cost, y, x))) = open.pop() {
        let here = TilePos::new(x, y);
        if here_cost > cost[index(here)] {
            continue;
        }
        if accept(here) {
            return Some(here);
        }
        let here_steps = steps[index(here)];
        if max_steps.is_some_and(|max| here_steps >= max) {
            continue;
        }
        for (dx, dy) in NEIGHBORS {
            let next = TilePos::new(x + dx, y + dy);
            if map.contains(next) && pathfinder.can_step(map, here, next) {
                let next_cost = here_cost + pathfinder.step_cost(map, here, next);
                if next_cost < cost[index(next)] {
                    cost[index(next)] = next_cost;
                    steps[index(next)] = here_steps + 1;
                    open.push(Reverse((next_cost, next.y, next.x)));
                }
            }
        }
    }
    None
}

/// The nearest free stockpile tile with room for an item, by walking.
fn nearest_room(
    map: &TileMap,
    pathfinder: &Pathfinder,
    items: &ItemDefs,
    reserved: &BTreeSet<TilePos>,
    start: TilePos,
    item: ItemId,
) -> Option<TilePos> {
    nearest_walk(map, pathfinder, start, None, |pos| {
        !reserved.contains(&pos) && room_for(map, pathfinder, items, pos, item) > 0
    })
}

/// Walks a colonist onto `target`, unless it's there already.
fn walk_to(
    pathfinder: &Pathfinder,
    map: &TileMap,
    queue: &mut PathQueue,
    id: ColonistId,
    here: TilePos,
    walker: &mut Walker,
    target: TilePos,
) {
    if target != here {
        order_walk(pathfinder, map, queue, id, here, walker, target);
    }
}

/// One colonist's hauling, for a tick: what it needs to change things.
struct Haul<'a> {
    map: &'a mut TileMap,
    pathfinder: &'a Pathfinder,
    items: &'a ItemDefs,
    state: &'a mut WorkState,
    queue: &'a mut PathQueue,
    reserved: &'a mut BTreeSet<TilePos>,
    id: ColonistId,
    here: TilePos,
}

impl Haul<'_> {
    /// The colonist has stopped walking toward `target`: a stack to pick
    /// up, or a stockpile tile to fill. Picking up tops up from stacks of
    /// the same item near the first, then goes to fill stockpile tiles,
    /// nearest first, until the load is gone.
    fn step(&mut self, target: TilePos, walker: &mut Walker, worker: &mut Worker) {
        self.reserved.remove(&target);
        let (dx, dy) = (target.x - self.here.x, target.y - self.here.y);
        if dx.abs().max(dy.abs()) > 1 {
            // Couldn't get there.
            self.next_stockpile(walker, worker);
            return;
        }
        if self.map.zoned(target) {
            self.fill(target, worker);
            self.next_stockpile(walker, worker);
            return;
        }
        if let Some(stack) = to_haul(self.map, target)
            && worker.carrying.is_none_or(|load| load.item == stack.item)
        {
            let held = worker.carrying.map_or(0, |load| load.count);
            let take = stack.count.min(CARRY_LIMIT - held);
            let left = stack.count - take;
            self.map.set_stack(
                target,
                (left > 0).then_some(Stack {
                    item: stack.item,
                    count: left,
                }),
            );
            worker.carrying = Some(Stack {
                item: stack.item,
                count: held + take,
            });
            worker.haul_from.get_or_insert(target);
        }
        let Some(load) = worker.carrying else {
            self.finish(worker, false);
            return;
        };
        if load.count < CARRY_LIMIT
            && let Some(origin) = worker.haul_from
            && let Some(more) = nearest_walk(
                self.map,
                self.pathfinder,
                origin,
                Some(TOP_UP_STEPS),
                |pos| {
                    !self.reserved.contains(&pos)
                        && to_haul(self.map, pos).is_some_and(|s| s.item == load.item)
                },
            )
        {
            self.go(more, walker, worker);
            return;
        }
        self.next_stockpile(walker, worker);
    }

    /// Puts as much of the load as fits on a stockpile tile.
    fn fill(&mut self, target: TilePos, worker: &mut Worker) {
        let Some(load) = worker.carrying else {
            return;
        };
        let room = room_for(self.map, self.pathfinder, self.items, target, load.item);
        let put = room.min(load.count);
        if put == 0 {
            return;
        }
        let held = self.map.stack(target).map_or(0, |stack| stack.count);
        self.map.set_stack(
            target,
            Some(Stack {
                item: load.item,
                count: held + put,
            }),
        );
        worker.carrying = (load.count > put).then_some(Stack {
            item: load.item,
            count: load.count - put,
        });
    }

    /// Heads for the nearest stockpile tile with room for the load. With no
    /// load, or no room anywhere, the haul ends (putting the load down).
    fn next_stockpile(&mut self, walker: &mut Walker, worker: &mut Worker) {
        let Some(load) = worker.carrying else {
            self.finish(worker, false);
            return;
        };
        match nearest_room(
            self.map,
            self.pathfinder,
            self.items,
            self.reserved,
            self.here,
            load.item,
        ) {
            Some(dest) => self.go(dest, walker, worker),
            None => {
                put_down(self.map, self.pathfinder, self.items, self.here, worker);
                self.finish(worker, true);
            }
        }
    }

    fn go(&mut self, target: TilePos, walker: &mut Walker, worker: &mut Worker) {
        self.reserved.insert(target);
        worker.job = Some(Job {
            work: WorkType::Hauling,
            target,
        });
        walk_to(
            self.pathfinder,
            self.map,
            self.queue,
            self.id,
            self.here,
            walker,
            target,
        );
    }

    /// Ends the haul. A `stuck` colonist (no room anywhere) doesn't look
    /// for work again until something changes; others look next tick.
    fn finish(&mut self, worker: &mut Worker, stuck: bool) {
        worker.job = None;
        if worker.carrying.is_none() {
            worker.haul_from = None;
        }
        // The map changed: others may find work they couldn't before.
        self.state.version += 1;
        if stuck {
            worker.searched = Some(self.state.version);
        }
    }
}

/// The 8 neighbors, in a fixed order.
const NEIGHBORS: [(i32, i32); 8] = [
    (0, -1),
    (-1, 0),
    (1, 0),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

/// The nearest job by walking distance from `start`, of the first work
/// type in `order` that has one, and the tile to work it from (next to the
/// target). `available` says what work a tile offers, if any.
fn nearest_job(
    map: &TileMap,
    pathfinder: &Pathfinder,
    start: TilePos,
    order: &[WorkType],
    available: impl Fn(TilePos) -> Option<WorkType>,
) -> Option<(Job, TilePos)> {
    let first = *order.first()?;
    let width = map.width() as usize;
    let index = |pos: TilePos| pos.y as usize * width + pos.x as usize;
    let mut cost = vec![u32::MAX; width * map.height() as usize];
    let mut open = BinaryHeap::new();
    if !map.contains(start) {
        return None;
    }
    cost[index(start)] = 0;
    open.push(Reverse((0u32, start.y, start.x)));
    let mut found: [Option<(TilePos, TilePos)>; WORK_TYPES] = [None; WORK_TYPES];
    // A job on the colonist's own tile (a stack to haul) is nearest of all.
    if let Some(work) = available(start)
        && order.contains(&work)
    {
        found[work.index()] = Some((start, start));
        if work == first {
            return Some((
                Job {
                    work,
                    target: start,
                },
                start,
            ));
        }
    }
    'search: while let Some(Reverse((here_cost, y, x))) = open.pop() {
        let here = TilePos::new(x, y);
        if here_cost > cost[index(here)] {
            continue;
        }
        for (dx, dy) in NEIGHBORS {
            let next = TilePos::new(x + dx, y + dy);
            if !map.contains(next) {
                continue;
            }
            if let Some(work) = available(next)
                && order.contains(&work)
                && found[work.index()].is_none()
            {
                found[work.index()] = Some((next, here));
                if work == first {
                    break 'search;
                }
            }
            if pathfinder.can_step(map, here, next) {
                let next_cost = here_cost + pathfinder.step_cost(map, here, next);
                if next_cost < cost[index(next)] {
                    cost[index(next)] = next_cost;
                    open.push(Reverse((next_cost, next.y, next.x)));
                }
            }
        }
    }
    order
        .iter()
        .find_map(|&work| found[work.index()].map(|(target, spot)| (Job { work, target }, spot)))
}

/// Works the jobs of colonists standing next to their target; finished
/// work changes the tile, drops its items, and clears the mark. Drops jobs
/// whose mark is gone or that couldn't be reached.
#[allow(clippy::too_many_arguments)]
pub(crate) fn do_work(
    tick: Res<Tick>,
    mut map: ResMut<TileMap>,
    pathfinder: Res<MapPathfinder>,
    defs: Res<MapDefs>,
    mut state: ResMut<WorkState>,
    mut queue: ResMut<PathQueue>,
    mut colonists: Query<(&ColonistId, &Position, &mut Walker, &mut Worker)>,
) {
    let defs = &defs.0;
    let pathfinder = &pathfinder.0;
    let mut reserved: BTreeSet<TilePos> = colonists
        .iter()
        .filter_map(|(_, _, _, worker)| worker.job.map(|job| job.target))
        .collect();
    let mut ids: Vec<ColonistId> = colonists.iter().map(|(id, ..)| *id).collect();
    ids.sort();
    for id in ids {
        let Some((&id, position, mut walker, mut worker)) =
            colonists.iter_mut().find(|(c, ..)| **c == id)
        else {
            continue;
        };
        let Some(job) = worker.job else {
            continue;
        };
        if job.work == WorkType::Hauling {
            if walker.target.is_none() && walker.path.is_empty() && !walker.searching() {
                let mut haul = Haul {
                    map: &mut map,
                    pathfinder,
                    items: &defs.items,
                    state: &mut state,
                    queue: &mut queue,
                    reserved: &mut reserved,
                    id,
                    here: position.0,
                };
                haul.step(job.target, &mut walker, &mut worker);
            }
            continue;
        }
        let mark = map.mark(job.target);
        let Some(found) = mark
            .filter(|mark| mark.work() == job.work)
            .and_then(|mark| yield_of(&map, defs, mark, job.target))
        else {
            worker.job = None;
            continue;
        };
        if walker.target.is_some() || !walker.path.is_empty() || walker.searching() {
            continue;
        }
        let (dx, dy) = (job.target.x - position.0.x, job.target.y - position.0.y);
        if dx.abs().max(dy.abs()) != 1 {
            // Couldn't get there. Free the job for others, and don't look
            // again until something changes.
            worker.job = None;
            state.version += 1;
            worker.searched = Some(state.version);
            continue;
        }
        state.progress_changed.insert(job.target);
        let done = state.progress.entry(job.target).or_insert(0);
        *done = (*done + 1).min(found.work);
        if *done < found.work {
            continue;
        }
        let old_terrain = map.terrain(job.target);
        let old_plant = map.plant(job.target);
        match found.leaves {
            Some(terrain) => map.set_terrain(job.target, terrain),
            None => map.set_plant(job.target, None),
        };
        match drop_items(
            &mut map,
            pathfinder,
            &defs.items,
            job.target,
            found.item,
            found.count,
        ) {
            Ok(tiles) => {
                map.set_mark(job.target, None);
                mark_for_hauling(&mut map, &tiles);
                state.progress.remove(&job.target);
                state.progress_changed.insert(job.target);
            }
            Err(_) => {
                if let Some(terrain) = old_terrain {
                    map.set_terrain(job.target, terrain);
                }
                map.set_plant(job.target, old_plant);
                state.blocked.insert(job.target, tick.0 + RETRY_TICKS);
            }
        }
        worker.job = None;
        state.version += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Defs;
    use crate::item::ItemDefs;
    use crate::map::{TileMap, TilePos};
    use crate::map_sim::{ColonistId, Command, MapSim};

    const MINING: usize = WorkType::Mining as usize;
    const CHOPPING: usize = WorkType::Chopping as usize;

    fn p(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    /// A soil map drawn as text: `.` soil, `#` rock wall, `T` a tree, `~`
    /// deep water, `w` shallow water. Colonists are added with
    /// [`MapSim::spawn_colonist`].
    fn sim_from(rows: &[&str], defs: Defs) -> MapSim {
        let terrain = |name| defs.terrain.id_of(name).unwrap();
        let mut map =
            TileMap::new(rows[0].len() as u32, rows.len() as u32, terrain("soil")).unwrap();
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate() {
                let pos = p(x as i32, y as i32);
                match c {
                    '.' => {}
                    '#' => {
                        map.set_terrain(pos, terrain("rock_wall"));
                    }
                    '~' => {
                        map.set_terrain(pos, terrain("deep_water"));
                    }
                    'w' => {
                        map.set_terrain(pos, terrain("shallow_water"));
                    }
                    'T' => {
                        map.set_plant(pos, defs.plants.id_of("tree"));
                    }
                    other => panic!("unknown tile {other:?}"),
                }
            }
        }
        MapSim::new(map, defs, 1, 1)
    }

    fn sim(rows: &[&str]) -> MapSim {
        sim_from(rows, Defs::builtin())
    }

    fn mark(sim: &mut MapSim, from: TilePos, to: TilePos, tool: MarkTool) {
        sim.submit(Command::Mark { from, to, tool });
    }

    fn job(sim: &MapSim, id: ColonistId) -> Option<Job> {
        sim.colonist(id).unwrap().job
    }

    fn is_wall(sim: &MapSim, pos: TilePos) -> bool {
        sim.map().terrain(pos) == sim.defs().terrain.id_of("rock_wall")
    }

    fn count_of(sim: &MapSim, item: &str) -> u32 {
        let item = sim.defs().items.id_of(item).unwrap();
        let map = sim.map();
        let mut total = 0;
        for y in 0..map.height() as i32 {
            for x in 0..map.width() as i32 {
                if let Some(stack) = map.stack(p(x, y)).filter(|s| s.item == item) {
                    total += u32::from(stack.count);
                }
            }
        }
        total
    }

    fn zone(sim: &mut MapSim, from: TilePos, to: TilePos) {
        sim.submit(Command::Zone {
            from,
            to,
            add: true,
        });
    }

    /// Puts `count` of an item on a tile, marked for hauling.
    fn haul_stack(sim: &mut MapSim, pos: TilePos, item: &str, count: u16) {
        let item = sim.defs().items.id_of(item).unwrap();
        sim.drop_items(pos, item, u32::from(count)).unwrap();
        mark(sim, pos, pos, MarkTool::Haul);
    }

    /// The count of an item in stockpile zones.
    fn stored(sim: &MapSim, item: &str) -> u32 {
        let item = sim.defs().items.id_of(item).unwrap();
        let map = sim.map();
        let mut total = 0;
        for y in 0..map.height() as i32 {
            for x in 0..map.width() as i32 {
                if map.zoned(p(x, y))
                    && let Some(stack) = map.stack(p(x, y)).filter(|s| s.item == item)
                {
                    total += u32::from(stack.count);
                }
            }
        }
        total
    }

    fn carrying(sim: &MapSim, id: ColonistId) -> u16 {
        sim.colonist(id)
            .unwrap()
            .carrying
            .map_or(0, |load| load.count)
    }

    #[test]
    fn stockpiles_go_only_on_dry_ground_colonists_can_walk_on() {
        let mut sim = sim(&[".#~wT."]);
        zone(&mut sim, p(0, 0), p(5, 0));
        sim.step();
        let zoned: Vec<bool> = (0..6).map(|x| sim.map().zoned(p(x, 0))).collect();
        assert_eq!(zoned, [true, false, false, false, false, true]);
        sim.submit(Command::Zone {
            from: p(5, 0),
            to: p(5, 0),
            add: false,
        });
        sim.step();
        assert!(!sim.map().zoned(p(5, 0)));
    }

    #[test]
    fn haul_marks_go_on_stacks_outside_stockpiles() {
        let mut sim = sim(&["......"]);
        let stone = sim.defs().items.id_of("stone").unwrap();
        for x in [0, 2, 4] {
            sim.drop_items(p(x, 0), stone, 10).unwrap();
        }
        zone(&mut sim, p(4, 0), p(5, 0));
        mark(&mut sim, p(0, 0), p(5, 0), MarkTool::Haul);
        sim.step();
        let marked: Vec<Option<Mark>> = (0..6).map(|x| sim.map().mark(p(x, 0))).collect();
        assert_eq!(
            marked,
            [Some(Mark::Haul), None, Some(Mark::Haul), None, None, None]
        );
        // Zoning a marked stack stores it where it lies.
        zone(&mut sim, p(2, 0), p(2, 0));
        sim.step();
        assert_eq!(sim.map().mark(p(2, 0)), None);
        // A stack taken away takes its mark with it.
        let mut map = sim.map().clone();
        map.set_stack(p(0, 0), None);
        assert_eq!(map.mark(p(0, 0)), None);
    }

    #[test]
    fn mined_stone_is_marked_and_hauled_to_a_stockpile() {
        let mut sim = sim(&[
            "........#", //
            ".........", //
        ]);
        sim.spawn_colonist("Ash", p(0, 0)).unwrap();
        zone(&mut sim, p(0, 1), p(1, 1));
        mark(&mut sim, p(8, 0), p(8, 0), MarkTool::Mine);
        sim.run(600);
        assert_eq!(count_of(&sim, "stone"), 20);
        assert_eq!(stored(&sim, "stone"), 20);
        assert_eq!(sim.map().marks().count(), 0);
    }

    #[test]
    fn a_haul_fills_up_from_stacks_near_the_first() {
        let mut sim = sim(&[
            "....................", //
            "....................", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(19, 1)).unwrap();
        zone(&mut sim, p(0, 0), p(0, 1));
        haul_stack(&mut sim, p(10, 0), "wood", 30);
        haul_stack(&mut sim, p(14, 0), "wood", 30);
        // More than 5 steps from the first stack: a trip of its own.
        haul_stack(&mut sim, p(3, 1), "wood", 10);
        let mut most = 0;
        for _ in 0..400 {
            sim.step();
            most = most.max(carrying(&sim, ash));
        }
        assert_eq!(most, 60);
        assert_eq!(stored(&sim, "wood"), 70);
        assert_eq!(carrying(&sim, ash), 0);
    }

    #[test]
    fn a_load_fills_one_stockpile_tile_then_the_next() {
        let mut sim = sim(&[
            "..........", //
            "..........", //
        ]);
        sim.spawn_colonist("Ash", p(9, 0)).unwrap();
        let stone = sim.defs().items.id_of("stone").unwrap();
        sim.drop_items(p(1, 0), stone, 70).unwrap();
        zone(&mut sim, p(0, 0), p(1, 0));
        haul_stack(&mut sim, p(6, 1), "stone", 30);
        sim.run(300);
        // The nearest tile first, then the next.
        assert_eq!(sim.map().stack(p(1, 0)).unwrap().count, 75);
        assert_eq!(sim.map().stack(p(0, 0)).unwrap().count, 25);
    }

    #[test]
    fn a_move_order_puts_the_load_down_marked_for_hauling() {
        let mut sim = sim(&[
            "....................", //
            "....................", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(10, 0)).unwrap();
        zone(&mut sim, p(0, 0), p(0, 0));
        haul_stack(&mut sim, p(10, 1), "wood", 40);
        // Picked up, then on the way.
        let mut picked = false;
        for _ in 0..30 {
            sim.step();
            if carrying(&sim, ash) == 40 {
                picked = true;
                break;
            }
        }
        assert!(picked);
        sim.run(10);
        // Hauling off, so it won't pick the wood up again.
        sim.submit(Command::SetPriority {
            colonist: ash,
            work: WorkType::Hauling,
            priority: 0,
        });
        sim.submit(Command::MoveTo {
            colonist: ash,
            target: p(19, 1),
        });
        sim.step();
        assert_eq!(carrying(&sim, ash), 0);
        let here = sim.colonist(ash).unwrap().pos;
        assert_eq!(sim.map().stack(here).unwrap().count, 40);
        assert_eq!(sim.map().mark(here), Some(Mark::Haul));
    }

    #[test]
    fn unmarked_stacks_and_stacks_with_no_room_stay_put() {
        let mut sim = sim(&["........"]);
        let ash = sim.spawn_colonist("Ash", p(4, 0)).unwrap();
        let wood = sim.defs().items.id_of("wood").unwrap();
        sim.drop_items(p(6, 0), wood, 20).unwrap();
        // No stockpile yet: the marked stack waits.
        haul_stack(&mut sim, p(2, 0), "stone", 20);
        sim.run(50);
        assert_eq!(job(&sim, ash), None);
        // A stockpile full of wood has no room for stone.
        sim.drop_items(p(0, 0), wood, 75).unwrap();
        zone(&mut sim, p(0, 0), p(0, 0));
        sim.run(50);
        assert_eq!(job(&sim, ash), None);
        // An empty tile: the stone goes, and the unmarked wood stays.
        zone(&mut sim, p(1, 0), p(1, 0));
        sim.run(100);
        assert_eq!(stored(&sim, "stone"), 20);
        assert_eq!(sim.map().stack(p(6, 0)).unwrap().count, 20);
    }

    #[test]
    fn marks_go_only_on_what_they_fit() {
        let mut sim = sim(&[
            "..#T..", //
            "..#T..", //
            "......", //
        ]);
        // Corners in any order, and past the edge.
        mark(&mut sim, p(5, 5), p(-1, 0), MarkTool::Mine);
        mark(&mut sim, p(0, 0), p(9, 1), MarkTool::Chop);
        sim.step();
        let map = sim.map();
        assert_eq!(map.mark(p(2, 0)), Some(Mark::Mine));
        assert_eq!(map.mark(p(2, 1)), Some(Mark::Mine));
        assert_eq!(map.mark(p(3, 0)), Some(Mark::Chop));
        assert_eq!(map.mark(p(0, 0)), None);
        assert_eq!(map.marks().count(), 4);
        mark(&mut sim, p(2, 1), p(3, 1), MarkTool::Cancel);
        sim.step();
        assert_eq!(sim.map().marks().count(), 2);
        assert_eq!(sim.map().mark(p(2, 1)), None);
    }

    #[test]
    fn a_colonist_mines_a_marked_wall_for_stone() {
        let mut sim = sim(&[
            "..........", //
            "........#.", //
            "..........", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(1, 1)).unwrap();
        mark(&mut sim, p(8, 1), p(8, 1), MarkTool::Mine);
        sim.run(2);
        assert_eq!(
            job(&sim, ash),
            Some(Job {
                work: WorkType::Mining,
                target: p(8, 1)
            })
        );
        // About 6 tiles of walking, then 200 ticks of work.
        sim.run(220);
        assert!(is_wall(&sim, p(8, 1)), "done too soon");
        sim.run(60);
        assert!(!is_wall(&sim, p(8, 1)));
        assert_eq!(sim.map().terrain(p(8, 1)), sim.defs().terrain.id_of("rock"));
        assert_eq!(count_of(&sim, "stone"), 20);
        // The stone that landed there waits to be hauled.
        assert_eq!(sim.map().mark(p(8, 1)), Some(Mark::Haul));
        assert_eq!(job(&sim, ash), None);
    }

    #[test]
    fn a_colonist_chops_a_marked_tree_for_wood() {
        let mut sim = sim(&[
            "......", //
            "....T.", //
        ]);
        sim.spawn_colonist("Ash", p(0, 0)).unwrap();
        mark(&mut sim, p(0, 0), p(5, 1), MarkTool::Chop);
        sim.run(250);
        assert_eq!(sim.map().plant(p(4, 1)), None);
        assert_eq!(count_of(&sim, "wood"), 25);
    }

    #[test]
    fn checked_work_goes_in_the_fixed_order() {
        let mut sim = sim(&[
            ".T......#.", //
            "..........", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(0, 0)).unwrap();
        mark(&mut sim, p(0, 0), p(9, 0), MarkTool::Mine);
        mark(&mut sim, p(0, 0), p(9, 0), MarkTool::Chop);
        sim.run(2);
        // Mining comes before chopping, though the tree is nearer.
        assert_eq!(job(&sim, ash).unwrap().work, WorkType::Mining);
    }

    #[test]
    fn numbered_priorities_go_first_by_number() {
        let mut sim = sim(&[
            ".#......T.", //
            "..........", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(0, 0)).unwrap();
        sim.submit(Command::SetNumberedPriorities(true));
        sim.submit(Command::SetPriority {
            colonist: ash,
            work: WorkType::Chopping,
            priority: 1,
        });
        mark(&mut sim, p(0, 0), p(9, 0), MarkTool::Mine);
        mark(&mut sim, p(0, 0), p(9, 0), MarkTool::Chop);
        sim.run(2);
        assert!(sim.numbered_priorities());
        assert_eq!(job(&sim, ash).unwrap().work, WorkType::Chopping);
        // Back to checkboxes: the numbers are kept, and the fixed order
        // applies again once the colonist looks for work.
        sim.submit(Command::SetNumberedPriorities(false));
        sim.submit(Command::MoveTo {
            colonist: ash,
            target: p(0, 0),
        });
        sim.run(30);
        let ash_now = sim.colonist(ash).unwrap();
        assert_eq!(ash_now.priorities[CHOPPING], 1);
        assert_eq!(ash_now.job.unwrap().work, WorkType::Mining);
    }

    #[test]
    fn new_colonists_have_every_work_type_checked() {
        let mut sim = sim(&["...."]);
        let ash = sim.spawn_colonist("Ash", p(0, 0)).unwrap();
        assert_eq!(
            sim.colonist(ash).unwrap().priorities,
            [DEFAULT_PRIORITY; WORK_TYPES]
        );
        assert!(!sim.numbered_priorities());
    }

    #[test]
    fn unchecked_work_is_not_done() {
        let mut sim = sim(&["...#"]);
        let ash = sim.spawn_colonist("Ash", p(0, 0)).unwrap();
        sim.submit(Command::SetPriority {
            colonist: ash,
            work: WorkType::Mining,
            priority: 0,
        });
        mark(&mut sim, p(3, 0), p(3, 0), MarkTool::Mine);
        sim.run(300);
        assert_eq!(job(&sim, ash), None);
        assert!(is_wall(&sim, p(3, 0)));
        // Checked again (as 3), the wall gets mined.
        sim.submit(Command::SetPriority {
            colonist: ash,
            work: WorkType::Mining,
            priority: DEFAULT_PRIORITY,
        });
        sim.run(2);
        assert_eq!(job(&sim, ash).unwrap().target, p(3, 0));
    }

    #[test]
    fn a_colonist_stuck_on_impassable_ground_works_a_job_beside_it() {
        let mut sim = sim(&[
            ".#...", //
            "~~~..", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(0, 0)).unwrap();
        let deep = sim.defs().terrain.id_of("deep_water").unwrap();
        sim.submit(Command::SetTerrain {
            pos: p(0, 0),
            terrain: deep,
        });
        mark(&mut sim, p(1, 0), p(1, 0), MarkTool::Mine);
        sim.run(2);
        assert_eq!(job(&sim, ash).unwrap().target, p(1, 0));
        sim.run(250);
        assert!(!is_wall(&sim, p(1, 0)));
    }

    #[test]
    fn the_nearest_job_is_by_walking_distance() {
        // The wall below is nearer in a straight line, but the water makes
        // it a long walk; the one to the right is reached sooner.
        let mut sim = sim(&[
            "..............", //
            "............#.", //
            "~~~~~~~~~~~~~.", //
            "..............", //
            ".....#........", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(5, 1)).unwrap();
        mark(&mut sim, p(0, 0), p(13, 4), MarkTool::Mine);
        sim.run(2);
        assert_eq!(job(&sim, ash).unwrap().target, p(12, 1));
    }

    #[test]
    fn a_job_is_taken_by_one_colonist_at_a_time() {
        let mut sim = sim(&[
            "......", //
            "....#.", //
            "....#.", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(0, 1)).unwrap();
        let wren = sim.spawn_colonist("Wren", p(0, 2)).unwrap();
        mark(&mut sim, p(0, 0), p(5, 2), MarkTool::Mine);
        sim.run(2);
        let (a, b) = (job(&sim, ash).unwrap(), job(&sim, wren).unwrap());
        assert_ne!(a.target, b.target);
        sim.run(300);
        assert_eq!(count_of(&sim, "stone"), 40);
    }

    #[test]
    fn jobs_that_cannot_be_reached_are_left_alone() {
        let mut sim = sim(&[
            "...~~~", //
            "...~#~", //
            "...~~~", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(0, 1)).unwrap();
        mark(&mut sim, p(4, 1), p(4, 1), MarkTool::Mine);
        sim.run(50);
        assert_eq!(job(&sim, ash), None);
        assert!(is_wall(&sim, p(4, 1)));
    }

    #[test]
    fn a_move_order_interrupts_work_until_the_colonist_arrives() {
        let mut sim = sim(&[
            "...#..........", //
            "..............", //
        ]);
        let ash = sim.spawn_colonist("Ash", p(2, 0)).unwrap();
        mark(&mut sim, p(3, 0), p(3, 0), MarkTool::Mine);
        sim.run(50);
        assert!(job(&sim, ash).is_some());
        sim.submit(Command::MoveTo {
            colonist: ash,
            target: p(13, 0),
        });
        sim.step();
        assert_eq!(job(&sim, ash), None);
        // About 11 tiles away; working again once there.
        sim.run(100);
        assert_eq!(job(&sim, ash), None);
        sim.run(60);
        assert_eq!(job(&sim, ash).unwrap().target, p(3, 0));
        // The work done before the order isn't lost.
        sim.run(250);
        assert!(!is_wall(&sim, p(3, 0)));
    }

    #[test]
    fn work_without_room_for_its_items_waits_and_keeps_its_progress() {
        // Stone stacks to 5, so a wall's 20 needs 4 tiles; this pocket has
        // the mined tile and two more.
        let mut defs = Defs::builtin();
        defs.items = ItemDefs::from_ron(
            r#"[
                (id: "stone", name: "Stone", stack_limit: 5, color: (0, 0, 0)),
                (id: "wood", name: "Wood", stack_limit: 5, color: (0, 0, 0)),
            ]"#,
        )
        .unwrap();
        let mut sim = sim_from(
            &[
                "#####", //
                "#..##", //
                "#####", //
            ],
            defs,
        );
        let ash = sim.spawn_colonist("Ash", p(1, 1)).unwrap();
        mark(&mut sim, p(3, 1), p(3, 1), MarkTool::Mine);
        sim.run(230);
        assert!(is_wall(&sim, p(3, 1)));
        assert_eq!(sim.map().mark(p(3, 1)), Some(Mark::Mine));
        assert_eq!(job(&sim, ash), None);
        assert_eq!(count_of(&sim, "stone"), 0);
        // Room appears; once the wait is over, the finished work drops its
        // stone at once.
        let soil = sim.defs().terrain.id_of("soil").unwrap();
        for x in 1..4 {
            sim.submit(Command::SetTerrain {
                pos: p(x, 2),
                terrain: soil,
            });
        }
        sim.run(RETRY_TICKS + 5);
        assert!(!is_wall(&sim, p(3, 1)));
        assert_eq!(count_of(&sim, "stone"), 20);
    }

    #[test]
    fn work_order_follows_the_mode() {
        let priorities = [3, 1, 0];
        assert_eq!(
            work_order(&priorities, false),
            [WorkType::Mining, WorkType::Chopping]
        );
        assert_eq!(
            work_order(&priorities, true),
            [WorkType::Chopping, WorkType::Mining]
        );
        assert_eq!(MINING, 0);
    }
}
