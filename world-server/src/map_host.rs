//! One map's simulation as the server runs it: commands in, tick updates
//! and join snapshots out. No threads or I/O here; see `sim_thread`.

use std::time::Duration;

use wyrmwire_protocol::{MapSnapshot, TickUpdate, Welcome, WireCommand};
use wyrmwire_sim::data::DataError;
use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map::MapError;
use wyrmwire_sim::map_sim::MapSim;
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::net::NetError;
use wyrmwire_sim::save::{MapSave, SaveError};
use wyrmwire_sim::speed::{GameSpeed, TickClock};

use crate::config::WorldConfig;
pub use crate::players::ClientId;

/// Colonists a new map starts with.
pub const STARTING_COLONISTS: usize = 3;

/// The most ticks run at once when the server falls behind: one second at
/// the fastest speed. Ticks beyond that are dropped, so a stall doesn't
/// turn into a long burst of catching up.
pub const MAX_CATCH_UP: u64 = 60;

/// What a world's map is made from.
#[derive(Debug, Clone)]
pub struct WorldSettings {
    pub seed: u64,
    pub map_width: u32,
    pub map_height: u32,
    pub speed: GameSpeed,
}

impl From<&WorldConfig> for WorldSettings {
    fn from(world: &WorldConfig) -> Self {
        Self {
            seed: world.seed,
            map_width: world.map_width,
            map_height: world.map_height,
            speed: world.speed,
        }
    }
}

/// Messages to a map.
#[derive(Debug, Clone)]
pub enum ToMap {
    /// A player joined: send them a snapshot.
    Join(ClientId),
    /// A command from a player who may give it.
    Command {
        client: ClientId,
        command: WireCommand,
    },
    /// Take a save, between ticks.
    Save,
}

/// Messages from a map, in the order they happened.
#[derive(Debug, Clone)]
pub enum FromMap {
    /// What one tick changed, for every player who has a snapshot.
    Update(TickUpdate),
    /// A joining player's welcome and snapshot, taken after a tick.
    Joined {
        client: ClientId,
        welcome: Welcome,
        snapshot: MapSnapshot,
    },
    /// A command the map refused, for the log.
    CommandRefused { client: ClientId, error: NetError },
    /// The save asked for.
    Save(MapSave),
}

/// Why a map couldn't be made.
#[derive(Debug, thiserror::Error)]
pub enum MapHostError {
    #[error("map generation settings: {0}")]
    Data(#[from] DataError),
    #[error("map: {0}")]
    Map(#[from] MapError),
    #[error("the saved world: {0}")]
    Save(#[from] SaveError),
}

/// One map, run by the server.
pub struct MapHost {
    sim: MapSim,
    clock: TickClock,
    joining: Vec<ClientId>,
    pending: Vec<FromMap>,
}

impl MapHost {
    /// Generates the world's map from its seed and adds the starting
    /// colonists.
    pub fn new(settings: &WorldSettings) -> Result<Self, MapHostError> {
        let defs = Defs::builtin();
        let generator = MapGenerator::new(&MapGenSettings::builtin(), &defs)?;
        let map = generator.generate(settings.map_width, settings.map_height, settings.seed)?;
        let mut sim = MapSim::new(map, defs, settings.seed, 0);
        sim.spawn_starting_colonists(STARTING_COLONISTS);
        // Colonists are part of every snapshot; updates start from here.
        sim.tick_update();
        Ok(Self {
            sim,
            clock: TickClock::new(settings.speed),
            joining: Vec::new(),
            pending: Vec::new(),
        })
    }

    /// The map from a save, run at `speed`.
    pub fn from_save(save: &MapSave, speed: GameSpeed) -> Result<Self, MapHostError> {
        let mut sim = MapSim::load(save, Defs::builtin())?;
        // As for a new map: updates start from here.
        sim.tick_update();
        Ok(Self {
            sim,
            clock: TickClock::new(speed),
            joining: Vec::new(),
            pending: Vec::new(),
        })
    }

    pub fn sim(&self) -> &MapSim {
        &self.sim
    }

    /// The map's state to save: see [`MapSim::take_save`].
    pub fn take_save(&mut self) -> MapSave {
        self.sim.take_save()
    }

    pub fn handle(&mut self, message: ToMap) {
        match message {
            ToMap::Join(client) => self.joining.push(client),
            ToMap::Command { client, command } => {
                if let Err(error) = self.sim.submit_wire(command) {
                    self.pending.push(FromMap::CommandRefused { client, error });
                }
            }
            ToMap::Save => {
                let save = self.sim.take_save();
                self.pending.push(FromMap::Save(save));
            }
        }
    }

    /// Runs the ticks that `real` time is worth and returns what happened.
    /// Joining players get their snapshot right after the next tick, or at
    /// once while paused.
    pub fn advance(&mut self, real: Duration) -> Vec<FromMap> {
        let mut out = std::mem::take(&mut self.pending);
        let ticks = self.clock.advance(real).min(MAX_CATCH_UP);
        for _ in 0..ticks {
            self.sim.step();
            out.push(FromMap::Update(self.sim.tick_update()));
            self.welcome_joining(&mut out);
        }
        if self.clock.speed() == GameSpeed::Paused {
            self.welcome_joining(&mut out);
        }
        out
    }

    fn welcome_joining(&mut self, out: &mut Vec<FromMap>) {
        for client in self.joining.drain(..) {
            out.push(FromMap::Joined {
                client,
                welcome: Welcome {
                    tick: self.sim.tick(),
                },
                snapshot: self.sim.snapshot(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wyrmwire_protocol::{Tile, WireCommand};
    use wyrmwire_sim::speed::GameSpeed;

    const A: ClientId = ClientId(1);

    fn world(speed: GameSpeed) -> WorldSettings {
        WorldSettings {
            seed: 42,
            map_width: 70,
            map_height: 40,
            speed,
        }
    }

    fn host() -> MapHost {
        MapHost::new(&world(GameSpeed::Normal)).unwrap()
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn update_ticks(out: &[FromMap]) -> Vec<u64> {
        out.iter()
            .filter_map(|m| match m {
                FromMap::Update(update) => Some(update.tick),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_new_map_is_generated_with_starting_colonists() {
        let host = host();
        let snapshot = host.sim().snapshot();
        assert_eq!((snapshot.width, snapshot.height), (70, 40));
        assert_eq!(snapshot.colonists.len(), STARTING_COLONISTS);
        assert_eq!(snapshot.tick, 0);
    }

    #[test]
    fn a_save_is_taken_between_ticks_and_loads_as_the_map() {
        let mut host = host();
        host.advance(ms(500));
        host.handle(ToMap::Save);
        let save = host
            .advance(ms(0))
            .into_iter()
            .find_map(|m| match m {
                FromMap::Save(save) => Some(save),
                _ => None,
            })
            .expect("a save");
        assert_eq!(save.tick, host.sim().tick());
        let loaded = MapHost::from_save(&save, GameSpeed::Normal).unwrap();
        assert_eq!(loaded.sim().state_hash(), host.sim().state_hash());
    }

    #[test]
    fn a_save_from_an_older_format_says_to_clear_the_world() {
        let mut save = host().take_save();
        save.state[0] -= 1;
        let error = MapHost::from_save(&save, GameSpeed::Normal)
            .err()
            .expect("refused");
        assert!(error.to_string().contains("clear the world"), "{error}");
    }

    #[test]
    fn the_same_seed_makes_the_same_map() {
        assert_eq!(host().sim().state_hash(), host().sim().state_hash());
    }

    #[test]
    fn real_time_becomes_ticks_with_an_update_each() {
        let mut host = host();
        assert!(host.advance(ms(49)).is_empty());
        assert_eq!(update_ticks(&host.advance(ms(1))), [1]);
        assert_eq!(update_ticks(&host.advance(ms(1_000))).len(), 20);
        assert_eq!(host.sim().tick(), 21);
    }

    #[test]
    fn the_speed_setting_scales_ticks() {
        let mut host = MapHost::new(&world(GameSpeed::Fast)).unwrap();
        assert_eq!(update_ticks(&host.advance(ms(1_000))).len(), 40);
    }

    #[test]
    fn falling_far_behind_runs_only_a_few_ticks() {
        let mut host = host();
        assert_eq!(
            update_ticks(&host.advance(Duration::from_secs(10))).len(),
            MAX_CATCH_UP as usize
        );
    }

    #[test]
    fn a_joining_player_gets_a_snapshot_right_after_the_next_tick() {
        let mut host = host();
        host.advance(ms(50));
        host.handle(ToMap::Join(A));
        assert!(host.advance(ms(10)).is_empty());
        let out = host.advance(ms(40));
        assert_eq!(out.len(), 2);
        let FromMap::Update(update) = &out[0] else {
            panic!("{out:?}")
        };
        let FromMap::Joined {
            client,
            welcome,
            snapshot,
        } = &out[1]
        else {
            panic!("{out:?}")
        };
        assert_eq!(*client, A);
        assert_eq!(update.tick, 2);
        assert_eq!(welcome.tick, 2);
        assert_eq!(snapshot.tick, 2);
    }

    #[test]
    fn a_paused_map_answers_joins_at_once() {
        let mut host = MapHost::new(&world(GameSpeed::Paused)).unwrap();
        host.handle(ToMap::Join(A));
        let out = host.advance(ms(0));
        assert!(matches!(&out[..], [FromMap::Joined { client: A, .. }]));
        assert!(host.advance(ms(5_000)).is_empty());
    }

    #[test]
    fn commands_take_effect_on_the_next_tick() {
        let mut host = host();
        host.advance(ms(50));
        let here = host
            .sim()
            .map()
            .terrain(wyrmwire_sim::map::TilePos::new(5, 5))
            .unwrap();
        // Any terrain but the one already there.
        let terrain = if here.0 == 0 { 1 } else { 0 };
        host.handle(ToMap::Command {
            client: A,
            command: WireCommand::SetTerrain {
                tile: Tile { x: 5, y: 5 },
                terrain,
            },
        });
        host.handle(ToMap::Command {
            client: A,
            command: WireCommand::MoveTo {
                colonist: 0,
                target: Tile { x: 60, y: 30 },
            },
        });
        let out = host.advance(ms(50));
        let [FromMap::Update(update)] = &out[..] else {
            panic!("{out:?}")
        };
        assert_eq!(update.chunks.len(), 1);
        assert_eq!(update.colonists.len(), 1);
        assert_eq!(update.colonists[0].id, 0);
    }

    #[test]
    fn bad_commands_are_reported() {
        let mut host = host();
        host.handle(ToMap::Command {
            client: A,
            command: WireCommand::MoveTo {
                colonist: 99,
                target: Tile { x: 1, y: 1 },
            },
        });
        let out = host.advance(ms(0));
        assert!(
            matches!(&out[..], [FromMap::CommandRefused { client: A, .. }]),
            "{out:?}"
        );
    }
}
