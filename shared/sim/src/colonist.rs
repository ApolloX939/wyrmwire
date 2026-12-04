//! Colonists: their components, path searches on a per-tick budget, and
//! walking.
//!
//! A move order starts a path search. Searches share a budget of explored
//! tiles per tick, oldest first, so a long one is spread over several
//! ticks. While a search runs, the colonist walks its best guess so far.
//! All of a search's routes branch from the same tree, so when a newer
//! route branches off elsewhere, the colonist walks back along its own
//! route to the branch point and continues from there.

use std::collections::VecDeque;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::map::{TileMap, TilePos};
use crate::path::{Pathfinder, Search};

/// Movement progress gained per tick. A step needs `ticks_per_tile` times
/// the step's cost (terrain path cost x 100 or x 141), so on normal ground
/// a straight step takes exactly `ticks_per_tile` ticks.
pub const PROGRESS_PER_TICK: u32 = 100 * 100;

/// Placeholder walking speed: ticks per tile on normal ground.
pub const BASE_TICKS_PER_TILE: u32 = 10;

/// Tiles all path searches on a map may explore per tick together.
pub const PATH_BUDGET: u32 = 5_000;

/// A colonist's stable id, used in commands and network messages.
#[derive(
    Component, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct ColonistId(pub u32);

#[derive(Component, Debug, Clone)]
pub struct Name(pub String);

/// The tile a colonist is on.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position(pub TilePos);

/// Walking: speed, where to, the route, and how far into the next step.
#[derive(Component, Debug, Clone, Default)]
pub struct Walker {
    pub ticks_per_tile: u32,
    pub target: Option<TilePos>,
    /// Tiles still to walk, next first.
    pub path: VecDeque<TilePos>,
    pub progress: u32,
    /// The search for the route, while it's still running.
    pub search: Option<Box<Search>>,
    /// While searching: the route walked from the search's start to here
    /// (start first), without detours that were walked back.
    pub trail: Vec<TilePos>,
}

impl Walker {
    pub fn new(ticks_per_tile: u32) -> Self {
        Self {
            ticks_per_tile,
            ..Self::default()
        }
    }

    pub fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// Starts heading for `target` with a new search from `here`.
    pub fn begin_search(&mut self, here: TilePos, target: TilePos, search: Search) {
        self.target = Some(target);
        self.path.clear();
        self.progress = 0;
        self.search = Some(Box::new(search));
        self.trail = vec![here];
    }

    /// Stands still with no order.
    pub fn stop(&mut self) {
        self.target = None;
        self.path.clear();
        self.progress = 0;
        self.search = None;
        self.trail.clear();
    }

    /// Switches to a route from the search's start (`route` excludes the
    /// start). If the colonist has walked off it, it first walks back along
    /// its trail to where the route branches off. Returns whether the path
    /// changed.
    pub fn set_route(&mut self, route: &[TilePos]) -> bool {
        let start = self.trail[0];
        let full = std::iter::once(&start).chain(route);
        // How much of the trail the route shares (at least the start).
        let shared = self
            .trail
            .iter()
            .zip(full)
            .take_while(|(a, b)| a == b)
            .count();
        let back = self.trail[shared - 1..self.trail.len() - 1].iter().rev();
        let forward = route.iter().skip(shared - 1);
        let path: VecDeque<TilePos> = back.chain(forward).copied().collect();
        if path == self.path {
            return false;
        }
        if path.front() != self.path.front() {
            self.progress = 0;
        }
        self.path = path;
        true
    }

    /// Progress needed for the step from `from` to `to`.
    pub fn step_need(
        &self,
        pathfinder: &Pathfinder,
        map: &TileMap,
        from: TilePos,
        to: TilePos,
    ) -> u32 {
        self.ticks_per_tile * pathfinder.step_cost(map, from, to)
    }

    /// Records a step to `next` on the trail, if searching.
    fn record_step(&mut self, next: TilePos) {
        if self.search.is_none() {
            return;
        }
        let len = self.trail.len();
        if len >= 2 && self.trail[len - 2] == next {
            self.trail.pop();
        } else {
            self.trail.push(next);
        }
    }
}

/// The map's pathfinder, as an ECS resource.
#[derive(Resource, Debug, Clone)]
pub struct MapPathfinder(pub Pathfinder);

/// Tiles path searches may explore each tick.
#[derive(Resource, Debug, Clone, Copy)]
pub struct PathBudget(pub u32);

/// Colonists with a search running, oldest first.
#[derive(Resource, Debug, Default)]
pub struct PathQueue(pub VecDeque<ColonistId>);

impl PathQueue {
    /// Puts a colonist at the back, removing any earlier place.
    pub fn enqueue(&mut self, id: ColonistId) {
        self.0.retain(|queued| *queued != id);
        self.0.push_back(id);
    }
}

/// Starts a search for a colonist and queues it. If no search can start
/// (the colonist isn't on passable ground), it stops.
pub fn order_walk(
    pathfinder: &Pathfinder,
    map: &TileMap,
    queue: &mut PathQueue,
    id: ColonistId,
    here: TilePos,
    walker: &mut Walker,
    target: TilePos,
) {
    match pathfinder.start_search(map, here, target) {
        Some(search) => {
            walker.begin_search(here, target, search);
            queue.enqueue(id);
        }
        None => walker.stop(),
    }
}

/// Runs queued searches within this tick's budget, oldest first. Finished
/// searches give their final route; unfinished ones their best guess.
pub fn run_searches(
    map: Res<TileMap>,
    pathfinder: Res<MapPathfinder>,
    budget: Res<PathBudget>,
    mut queue: ResMut<PathQueue>,
    mut walkers: Query<(&ColonistId, &mut Walker)>,
) {
    let mut budget = budget.0;
    let mut i = 0;
    while i < queue.0.len() && budget > 0 {
        let id = queue.0[i];
        let Some((_, mut changes)) = walkers.iter_mut().find(|(c, _)| **c == id) else {
            queue.0.remove(i);
            continue;
        };
        // Only a different route counts as a change (see `walk`).
        let walker = changes.bypass_change_detection();
        let Some(search) = walker.search.as_mut() else {
            queue.0.remove(i);
            continue;
        };
        match pathfinder.0.advance(search, &map, &mut budget) {
            Some(path) => {
                walker.set_route(&path.tiles);
                walker.search = None;
                walker.trail.clear();
                if walker.path.is_empty() {
                    walker.stop();
                }
                changes.set_changed();
                queue.0.remove(i);
            }
            None => {
                let guess = search.best_guess();
                if walker.set_route(&guess.tiles) {
                    changes.set_changed();
                }
                i += 1;
            }
        }
    }
}

/// Moves every walking colonist forward one tick.
///
/// Walking along a route doesn't mark the [`Walker`] changed, so network
/// updates can tell a new route (sent in full) from progress along one.
pub fn walk(
    map: Res<TileMap>,
    pathfinder: Res<MapPathfinder>,
    mut queue: ResMut<PathQueue>,
    mut walkers: Query<(&ColonistId, &mut Position, &mut Walker)>,
) {
    let pathfinder = &pathfinder.0;
    for (&id, mut position, mut changes) in &mut walkers {
        if changes.path.is_empty() {
            continue;
        }
        let walker = changes.bypass_change_detection();
        let mut new_route = false;
        walker.progress += PROGRESS_PER_TICK;
        while let Some(&next) = walker.path.front() {
            let here = position.0;
            if !pathfinder.can_step(&map, here, next) {
                // Blocked. A running search will see it; otherwise start a
                // new one from here. Either way, wait this tick.
                if !walker.searching() {
                    let target = walker.target.expect("walking has a target");
                    order_walk(pathfinder, &map, &mut queue, id, here, walker, target);
                    new_route = true;
                }
                break;
            }
            let need = walker.step_need(pathfinder, &map, here, next);
            if walker.progress < need {
                break;
            }
            walker.progress -= need;
            position.0 = next;
            walker.path.pop_front();
            walker.record_step(next);
            if walker.path.is_empty() {
                if walker.searching() {
                    // At the end of the guess: wait for more of the route.
                    walker.progress = 0;
                } else {
                    walker.stop();
                }
            }
        }
        if new_route {
            changes.set_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    fn walker_with_trail(trail: &[TilePos]) -> Walker {
        Walker {
            trail: trail.to_vec(),
            ..Walker::new(10)
        }
    }

    #[test]
    fn a_route_that_continues_the_trail_goes_straight_on() {
        let mut walker = walker_with_trail(&[p(0, 0), p(1, 0)]);
        walker.set_route(&[p(1, 0), p(2, 0), p(3, 0)]);
        assert_eq!(walker.path, [p(2, 0), p(3, 0)]);
    }

    #[test]
    fn a_route_that_branches_off_earlier_walks_back_first() {
        // Walked (0,0) -> (1,0) -> (2,0); the new route turns down at (1,0).
        let mut walker = walker_with_trail(&[p(0, 0), p(1, 0), p(2, 0)]);
        walker.set_route(&[p(1, 0), p(1, 1), p(1, 2)]);
        assert_eq!(walker.path, [p(1, 0), p(1, 1), p(1, 2)]);
    }

    #[test]
    fn a_route_from_the_start_walks_all_the_way_back() {
        let mut walker = walker_with_trail(&[p(0, 0), p(1, 0), p(2, 0)]);
        walker.set_route(&[p(0, 1)]);
        assert_eq!(walker.path, [p(1, 0), p(0, 0), p(0, 1)]);
    }

    #[test]
    fn walking_back_shortens_the_trail() {
        let mut walker = walker_with_trail(&[p(0, 0), p(1, 0), p(2, 0)]);
        walker.search = Some(Box::new(
            Pathfinder::new(&crate::terrain::TerrainDefs::builtin())
                .start_search(
                    &TileMap::new(5, 5, crate::terrain::TerrainId(0)).unwrap(),
                    p(0, 0),
                    p(4, 4),
                )
                .unwrap(),
        ));
        walker.record_step(p(1, 0));
        assert_eq!(walker.trail, [p(0, 0), p(1, 0)]);
        walker.record_step(p(1, 1));
        assert_eq!(walker.trail, [p(0, 0), p(1, 0), p(1, 1)]);
    }
}
