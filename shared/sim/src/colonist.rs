//! Colonists: their components, and walking along paths.

use std::collections::VecDeque;

use bevy_ecs::prelude::*;

use crate::map::{TileMap, TilePos};
use crate::path::Pathfinder;

/// Movement progress gained per tick. A step needs `ticks_per_tile` times
/// the step's cost (terrain path cost x 100 or x 141), so on normal ground
/// a straight step takes exactly `ticks_per_tile` ticks.
pub const PROGRESS_PER_TICK: u32 = 100 * 100;

/// Placeholder walking speed: ticks per tile on normal ground.
pub const BASE_TICKS_PER_TILE: u32 = 10;

/// A colonist's stable id, used in commands and network messages.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ColonistId(pub u32);

#[derive(Component, Debug, Clone)]
pub struct Name(pub String);

/// The tile a colonist is on.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position(pub TilePos);

/// Walking: speed, where to, and how far into the current step.
#[derive(Component, Debug, Clone, Default)]
pub struct Walker {
    pub ticks_per_tile: u32,
    pub target: Option<TilePos>,
    pub path: VecDeque<TilePos>,
    pub progress: u32,
}

impl Walker {
    pub fn new(ticks_per_tile: u32) -> Self {
        Self {
            ticks_per_tile,
            ..Self::default()
        }
    }

    /// Starts walking along a new path (from the current tile, not
    /// included). An empty path means standing still.
    pub fn follow(&mut self, target: TilePos, path: Vec<TilePos>) {
        self.progress = 0;
        self.target = (!path.is_empty()).then_some(target);
        self.path = path.into();
    }

    pub fn stop(&mut self) {
        self.follow(TilePos::new(0, 0), Vec::new());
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
}

/// The map's pathfinder, as an ECS resource.
#[derive(Resource, Debug, Clone)]
pub struct MapPathfinder(pub Pathfinder);

/// Moves every walking colonist forward one tick.
pub fn walk(
    map: Res<TileMap>,
    pathfinder: Res<MapPathfinder>,
    mut walkers: Query<(&mut Position, &mut Walker)>,
) {
    let pathfinder = &pathfinder.0;
    for (mut position, mut walker) in &mut walkers {
        if walker.path.is_empty() {
            continue;
        }
        walker.progress += PROGRESS_PER_TICK;
        while let Some(&next) = walker.path.front() {
            let here = position.0;
            if !pathfinder.can_step(&map, here, next) {
                // The way is blocked now: find a new path to the target.
                let target = walker.target.expect("walking has a target");
                match pathfinder.find(&map, here, target) {
                    Some(path) if !path.tiles.is_empty() => {
                        let progress = walker.progress;
                        walker.follow(target, path.tiles);
                        walker.progress = progress;
                        continue;
                    }
                    _ => {
                        walker.stop();
                        break;
                    }
                }
            }
            let need = walker.step_need(pathfinder, &map, here, next);
            if walker.progress < need {
                break;
            }
            walker.progress -= need;
            position.0 = next;
            walker.path.pop_front();
            if walker.path.is_empty() {
                walker.stop();
            }
        }
    }
}
