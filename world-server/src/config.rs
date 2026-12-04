//! The world server's TOML config file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ed25519_dalek::VerifyingKey;
use serde::Deserialize;
use thiserror::Error;
use wyrmwire_sim::speed::GameSpeed;
use wyrmwire_transport::noise::parse_hex32;

/// Where the config file is looked for when `--config` isn't given.
pub const DEFAULT_PATH: &str = "world-server.toml";

/// Stands in for the account service's key in [`EXAMPLE`].
pub const KEY_PLACEHOLDER: &str = "<the account service's ticket signing key>";

/// A config file with every setting, shown when the file is missing.
pub const EXAMPLE: &str = r#"# Address and UDP port to listen on.
bind = "0.0.0.0:9000"
# The server's key pair; made on first start. Keep it secret.
key_file = "world-server.key"
max_players = 16
# Simulation threads. Leave out for one less than the CPU count.
# sim_threads = 3
# The key login tickets are signed with: the "Ticket signing key" the
# account service prints at startup (64 hex digits).
account_service_key = "<the account service's ticket signing key>"
# For development only: accept players without checking their login ticket.
# Then account_service_key isn't needed.
dev_accept_any_ticket = false
# How often the world is saved, in seconds. It's also saved on a clean stop.
save_interval_secs = 60

# The world's settings when it's first made. Once it's saved, the saved
# world is used and these are ignored.
[world]
seed = 12345
map_width = 250
map_height = 250
# 0 paused, 1 normal, 2 fast, 3 faster.
speed = 1

# Where the world is saved. Leave this section out to run in memory only:
# then nothing is saved.
[database]
url = "postgres://USER:PASSWORD@localhost:5432/wyrmwire_world"
# Seconds to keep retrying while the database isn't reachable at startup.
connect_timeout_secs = 30
max_connections = 4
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
    #[serde(default, rename = "account_service_key")]
    account_service_key_setting: Option<String>,
    /// Filled in from `account_service_key_setting` by
    /// [`Config::from_toml`]. Always there unless `dev_accept_any_ticket`
    /// is on.
    #[serde(skip)]
    pub account_service_key: Option<VerifyingKey>,
    #[serde(default)]
    pub dev_accept_any_ticket: bool,
    #[serde(default = "default_save_interval_secs")]
    pub save_interval_secs: u64,
    pub world: WorldConfig,
    /// Where the world is saved; `None` to keep it in memory only.
    #[serde(default)]
    pub database: Option<DatabaseConfig>,
}

/// How to reach PostgreSQL.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseConfig {
    pub url: String,
    #[serde(default = "default_connect_timeout_secs")]
    pub connect_timeout_secs: u64,
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
}

impl DatabaseConfig {
    /// How long to keep retrying while the database isn't reachable.
    pub fn connect_timeout(&self) -> Duration {
        Duration::from_secs(self.connect_timeout_secs)
    }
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

fn default_save_interval_secs() -> u64 {
    60
}

fn default_connect_timeout_secs() -> u64 {
    30
}

fn default_max_connections() -> u32 {
    4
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

    /// How often the world is saved.
    pub fn save_interval(&self) -> Duration {
        Duration::from_secs(self.save_interval_secs)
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
        if config.save_interval_secs == 0 {
            return invalid("save_interval_secs must be at least 1".to_owned());
        }
        if config
            .database
            .as_ref()
            .is_some_and(|d| d.max_connections == 0)
        {
            return invalid("database.max_connections must be at least 1".to_owned());
        }
        match &config.account_service_key_setting {
            Some(hex) => match parse_hex32(hex).and_then(|b| VerifyingKey::from_bytes(&b).ok()) {
                Some(key) => config.account_service_key = Some(key),
                None => {
                    return invalid(
                        "account_service_key must be the account service's ticket signing key (64 hex digits)".to_owned(),
                    );
                }
            },
            None if !config.dev_accept_any_ticket => {
                return invalid(
                    "account_service_key is needed to check login tickets (or turn on dev_accept_any_ticket)".to_owned(),
                );
            }
            None => {}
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
save_interval_secs = 30

[world]
seed = 42
map_width = 100
map_height = 80
speed = 2

[database]
url = "postgres://w:secret@localhost:5432/wyrmwire_world"
connect_timeout_secs = 5
max_connections = 3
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
        assert_eq!(config.save_interval(), Duration::from_secs(30));
        let database = config.database.unwrap();
        assert_eq!(
            database.url,
            "postgres://w:secret@localhost:5432/wyrmwire_world"
        );
        assert_eq!(database.connect_timeout(), Duration::from_secs(5));
        assert_eq!(database.max_connections, 3);
    }

    #[test]
    fn the_database_settings_have_defaults() {
        let config = with(&format!(
            "account_service_key = \"{}\"\n[database]\nurl = \"postgres://localhost/w\"",
            service_key()
        ))
        .unwrap();
        let database = config.database.unwrap();
        assert_eq!(database.connect_timeout(), Duration::from_secs(30));
        assert_eq!(database.max_connections, 4);
    }

    /// A ticket-signing public key, as the account service prints it.
    fn service_key() -> String {
        let key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]).verifying_key();
        wyrmwire_transport::noise::to_hex(&key.to_bytes())
    }

    /// A config with the given top-level settings and a seed.
    fn with(settings: &str) -> Result<Config, ConfigError> {
        Config::from_toml(&format!("{settings}\n[world]\nseed = 7\n"))
    }

    #[test]
    fn only_the_seed_and_the_account_service_key_are_required() {
        let config = with(&format!("account_service_key = \"{}\"", service_key())).unwrap();
        assert_eq!(config.bind, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(config.key_file, PathBuf::from("world-server.key"));
        assert_eq!(config.max_players, 16);
        assert!(!config.dev_accept_any_ticket);
        assert_eq!(
            (config.world.map_width, config.world.map_height),
            (250, 250)
        );
        assert_eq!(config.world.speed, GameSpeed::Normal);
        assert!(config.database.is_none());
        assert_eq!(config.save_interval(), Duration::from_secs(60));
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        assert_eq!(config.sim_threads(), (cores - 1).max(1));
        assert!(matches!(Config::from_toml(""), Err(ConfigError::Parse(_))));
        assert!(matches!(
            Config::from_toml("dev_accept_any_ticket = true\n[world]\n"),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn the_example_is_a_valid_config_once_the_key_is_filled_in() {
        let example = EXAMPLE.replace(KEY_PLACEHOLDER, &service_key());
        let config = Config::from_toml(&example).unwrap();
        assert_eq!(config.bind, "0.0.0.0:9000".parse().unwrap());
        assert!(config.database.is_some());
    }

    #[test]
    fn reads_the_account_service_key() {
        let hex = service_key();
        let config = with(&format!("account_service_key = \"{hex}\"")).unwrap();
        let key = config.account_service_key.unwrap();
        assert_eq!(wyrmwire_transport::noise::to_hex(&key.to_bytes()), hex);
    }

    #[test]
    fn the_account_service_key_is_required_unless_any_ticket_is_accepted() {
        assert!(matches!(with(""), Err(ConfigError::Invalid(_))));
        let dev = with("dev_accept_any_ticket = true").unwrap();
        assert!(dev.account_service_key.is_none());
    }

    #[test]
    fn a_bad_account_service_key_is_refused() {
        // The last is 64 hex digits but not a point on the curve.
        let not_a_point = format!("{}80", "ff".repeat(31));
        for bad in ["", "abc", &"zz".repeat(32), &not_a_point] {
            assert!(
                matches!(
                    with(&format!("account_service_key = \"{bad}\"")),
                    Err(ConfigError::Invalid(_))
                ),
                "{bad:?}"
            );
        }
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
            "save_interval_secs = 0\n[world]\nseed = 1\n",
            "[world]\nseed = 1\n[database]\nurl = \"postgres://localhost/w\"\nmax_connections = 0\n",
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
