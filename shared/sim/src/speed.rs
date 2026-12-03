//! Game speed, and turning real time into ticks.

use std::time::Duration;

use crate::TICKS_PER_SECOND;

/// How fast the world runs. The host picks it and can pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameSpeed {
    Paused,
    Normal,
    Fast,
    Faster,
}

impl GameSpeed {
    /// How many times normal speed.
    pub fn multiplier(self) -> u32 {
        match self {
            Self::Paused => 0,
            Self::Normal => 1,
            Self::Fast => 2,
            Self::Faster => 3,
        }
    }

    pub fn ticks_per_second(self) -> u32 {
        TICKS_PER_SECOND * self.multiplier()
    }
}

/// Game time per tick: 50 ms.
const TICK_NANOS: u128 = 1_000_000_000 / TICKS_PER_SECOND as u128;

/// Counts real time and says how many ticks to run. Integer math only,
/// so it never drifts.
#[derive(Debug, Clone)]
pub struct TickClock {
    speed: GameSpeed,
    /// Game time toward the next tick.
    partial_nanos: u128,
}

impl TickClock {
    pub fn new(speed: GameSpeed) -> Self {
        Self {
            speed,
            partial_nanos: 0,
        }
    }

    pub fn speed(&self) -> GameSpeed {
        self.speed
    }

    /// Changes the speed. Pausing drops any partial tick.
    pub fn set_speed(&mut self, speed: GameSpeed) {
        self.speed = speed;
        if speed == GameSpeed::Paused {
            self.partial_nanos = 0;
        }
    }

    /// Adds real time that has passed; returns how many ticks to run now.
    pub fn advance(&mut self, real: Duration) -> u64 {
        self.partial_nanos += real.as_nanos() * u128::from(self.speed.multiplier());
        let ticks = self.partial_nanos / TICK_NANOS;
        self.partial_nanos %= TICK_NANOS;
        ticks as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn speeds_scale_the_tick_rate() {
        assert_eq!(GameSpeed::Paused.ticks_per_second(), 0);
        assert_eq!(GameSpeed::Normal.ticks_per_second(), 20);
        assert_eq!(GameSpeed::Fast.ticks_per_second(), 40);
        assert_eq!(GameSpeed::Faster.ticks_per_second(), 60);
    }

    #[test]
    fn normal_speed_ticks_every_50_ms() {
        let mut clock = TickClock::new(GameSpeed::Normal);
        assert_eq!(clock.advance(MS(49)), 0);
        assert_eq!(clock.advance(MS(1)), 1);
        assert_eq!(clock.advance(MS(1000)), 20);
    }

    #[test]
    fn faster_speeds_tick_more_often() {
        let mut fast = TickClock::new(GameSpeed::Fast);
        assert_eq!(fast.advance(MS(1000)), 40);
        let mut faster = TickClock::new(GameSpeed::Faster);
        assert_eq!(faster.advance(MS(1000)), 60);
        assert_eq!(faster.advance(MS(16)), 0);
        assert_eq!(faster.advance(MS(1)), 1);
    }

    #[test]
    fn paused_time_is_not_saved_up() {
        let mut clock = TickClock::new(GameSpeed::Paused);
        assert_eq!(clock.advance(MS(10_000)), 0);
        clock.set_speed(GameSpeed::Normal);
        assert_eq!(clock.advance(MS(0)), 0);
        assert_eq!(clock.speed(), GameSpeed::Normal);
    }

    #[test]
    fn changing_speed_keeps_the_partial_tick() {
        let mut clock = TickClock::new(GameSpeed::Normal);
        assert_eq!(clock.advance(MS(40)), 0);
        clock.set_speed(GameSpeed::Fast);
        // 40 ms of game time so far; 5 ms at 2x adds 10 ms.
        assert_eq!(clock.advance(MS(5)), 1);
    }

    #[test]
    fn pausing_drops_the_partial_tick() {
        let mut clock = TickClock::new(GameSpeed::Normal);
        clock.advance(MS(40));
        clock.set_speed(GameSpeed::Paused);
        clock.set_speed(GameSpeed::Normal);
        assert_eq!(clock.advance(MS(10)), 0);
    }
}
