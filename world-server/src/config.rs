//! The world server's TOML config file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;
use wyrmwire_sim::speed::GameSpeed;

/// Where the config file is looked for when `--config` isn't given.
pub const DEFAULT_PATH: &str = "world-server.toml";

/// A config file with every setting, shown when the file is missing.
pub const EXAMPLE: &str = r#"# Address and UDP port to listen on.
bind = "0.0.0.0:9000"
# The server's key pair; made on first start. Keep it secret.
key_file = "world-server.key"
max_players = 16
# Simulation threads. Leave out for one less than the CPU count.
# sim_threads = 3
# For development only: accept players without checking their login ticket.
dev_accept_any_ticket = false

[world]
seed = 12345
map_width = 250
map_height = 250
# 0 paused, 1 normal, 2 fast, 3 faster.
speed = 1
"#;

/// The world server's settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_bind")]
    pub bind: SocketAddr,
    #[serde(default = "default_key_file")]
    pub key_file: PathBuf,
    #[serde(default = "default_max_players")]
    pub max_players: u32,
    #[serde(default, rename = "sim_threads")]
    sim_threads_setting: Option<usize>,
    #[serde(default)]
    pub dev_accept_any_ticket: bool,
    pub world: WorldConfig,
}

/// The world's settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldConfig {
    pub seed: u64,
    #[serde(default = "default_map_side")]
    pub map_width: u32,
    #[serde(default = "default_map_side")]
    pub map_height: u32,
    #[serde(default = "default_speed", rename = "speed")]
    speed_setting: u8,
    /// Filled in from `speed_setting` by [`Config::from_toml`].
    #[serde(skip, default = "default_game_speed")]
    pub speed: GameSpeed,
}

fn default_bind() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 9000))
}

fn default_key_file() -> PathBuf {
    PathBuf::from("world-server.key")
}

fn default_max_players() -> u32 {
    16
}

fn default_map_side() -> u32 {
    250
}

fn default_speed() -> u8 {
    1
}

fn default_game_speed() -> GameSpeed {
    GameSpeed::Normal
}

/// A game speed from its number in the config file.
fn speed_of(number: u8) -> Option<GameSpeed> {
    match number {
        0 => Some(GameSpeed::Paused),
        1 => Some(GameSpeed::Normal),
        2 => Some(GameSpeed::Fast),
        3 => Some(GameSpeed::Faster),
        _ => None,
    }
}

impl Config {
    /// Threads for the simulation: the setting, or one less than the CPU
    /// count (at least 1).
    pub fn sim_threads(&self) -> usize {
        self.sim_threads_setting.unwrap_or_else(|| {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            (cores - 1).max(1)
        })
    }
}

/// Why the config couldn't be loaded.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("no config file at {}. Create one like this:\n\n{EXAMPLE}", path.display())]
    NotFound { path: PathBuf },
    #[error("couldn't read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("bad config: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("bad config: {0}")]
    Invalid(String),
}

impl Config {
    /// Reads and checks the config file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                ConfigError::NotFound {
                    path: path.to_owned(),
                }
            } else {
                ConfigError::Read {
                    path: path.to_owned(),
                    source,
                }
            }
        })?;
        Self::from_toml(&text)
    }

    /// Parses and checks config text.
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let mut config: Self = toml::from_str(text)?;
        let invalid = |message: String| Err(ConfigError::Invalid(message));
        if config.max_players == 0 {
            return invalid("max_players must be at least 1".to_owned());
        }
        if config.sim_threads_setting == Some(0) {
            return invalid("sim_threads must be at least 1".to_owned());
        }
        let world = &mut config.world;
        if let Err(err) = wyrmwire_sim::map::TileMap::chunks_for(world.map_width, world.map_height)
        {
            return invalid(format!("world map size: {err}"));
        }
        match speed_of(world.speed_setting) {
            Some(speed) => world.speed = speed,
            None => return invalid("world.speed must be 0 (paused), 1, 2 or 3".to_owned()),
        }
        Ok(config)
    }
}

/// Why the command-line arguments were refused.
#[derive(Debug, Error)]
pub enum ArgsError {
    #[error("--config needs a path")]
    MissingPath,
    #[error("unknown argument {0:?}. Usage: wyrmwire-world-server [--config <path>]")]
    Unknown(String),
}

/// The config file path from the command-line arguments (without the
/// program name): `--config <path>`, or [`DEFAULT_PATH`].
pub fn config_path(args: impl IntoIterator<Item = String>) -> Result<PathBuf, ArgsError> {
    let mut path = PathBuf::from(DEFAULT_PATH);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => path = args.next().ok_or(ArgsError::MissingPath)?.into(),
            _ => return Err(ArgsError::Unknown(arg)),
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"
bind = "127.0.0.1:9100"
key_file = "keys/world.key"
max_players = 4
sim_threads = 2
dev_accept_any_ticket = true

[world]
seed = 42
map_width = 100
map_height = 80
speed = 2
"#;

    #[test]
    fn reads_all_settings() {
        let config = Config::from_toml(FULL).unwrap();
        assert_eq!(config.bind, "127.0.0.1:9100".parse().unwrap());
        assert_eq!(config.key_file, PathBuf::from("keys/world.key"));
        assert_eq!(config.max_players, 4);
        assert_eq!(config.sim_threads(), 2);
        assert!(config.dev_accept_any_ticket);
        assert_eq!(config.world.seed, 42);
        assert_eq!((config.world.map_width, config.world.map_height), (100, 80));
        assert_eq!(config.world.speed, GameSpeed::Fast);
    }

    #[test]
    fn only_the_seed_is_required() {
        let config = Config::from_toml("[world]\nseed = 7\n").unwrap();
        assert_eq!(config.bind, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(config.key_file, PathBuf::from("world-server.key"));
        assert_eq!(config.max_players, 16);
        assert!(!config.dev_accept_any_ticket);
        assert_eq!(
            (config.world.map_width, config.world.map_height),
            (250, 250)
        );
        assert_eq!(config.world.speed, GameSpeed::Normal);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        assert_eq!(config.sim_threads(), (cores - 1).max(1));
        assert!(matches!(Config::from_toml(""), Err(ConfigError::Parse(_))));
        assert!(matches!(
            Config::from_toml("[world]\n"),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn the_example_is_a_valid_config() {
        let config = Config::from_toml(EXAMPLE).unwrap();
        assert_eq!(config.bind, "0.0.0.0:9000".parse().unwrap());
    }

    #[test]
    fn unknown_settings_are_refused() {
        // cspell:disable-next-line
        let typo = "max_playres = 3\n[world]\nseed = 1\n";
        assert!(matches!(
            Config::from_toml(typo),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn bad_values_are_refused() {
        for bad in [
            "max_players = 0\n[world]\nseed = 1\n",
            "sim_threads = 0\n[world]\nseed = 1\n",
            "[world]\nseed = 1\nmap_width = 0\n",
            "[world]\nseed = 1\nspeed = 4\n",
        ] {
            assert!(
                matches!(Config::from_toml(bad), Err(ConfigError::Invalid(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_missing_file_names_the_path_and_shows_an_example() {
        let err = Config::load(Path::new("no/such/world-server.toml")).unwrap_err();
        assert!(matches!(err, ConfigError::NotFound { .. }));
        let message = err.to_string();
        assert!(message.contains("no/such/world-server.toml"), "{message}");
        assert!(message.contains("[world]"), "{message}");
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn config_path_defaults_to_the_working_directory() {
        assert_eq!(config_path(args(&[])).unwrap(), PathBuf::from(DEFAULT_PATH));
        assert_eq!(DEFAULT_PATH, "world-server.toml");
        assert_eq!(
            config_path(args(&["--config", "etc/world.toml"])).unwrap(),
            PathBuf::from("etc/world.toml")
        );
        assert!(config_path(args(&["--config"])).is_err());
        assert!(config_path(args(&["--verbose"])).is_err());
    }
}
