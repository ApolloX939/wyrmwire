//! Wyrmwire game rules and world simulation, shared by the servers and the client.

pub mod colonist;
pub mod data;
pub mod item;
pub mod map;
pub mod map_sim;
pub mod mapgen;
pub mod net;
pub mod orders;
pub mod path;
pub mod plant;
pub mod rng;
pub mod save;
pub mod speed;
pub mod terrain;
pub mod work;

/// Full-detail simulation ticks per second at normal game speed.
/// The host's game speed setting scales this.
pub const TICKS_PER_SECOND: u32 = 20;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_detail_runs_at_twenty_ticks_per_second() {
        assert_eq!(TICKS_PER_SECOND, 20);
    }
}
