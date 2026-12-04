//! The account service's TOML config file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

/// Where the config file is looked for when `--config` isn't given.
pub const DEFAULT_PATH: &str = "account-service.toml";

/// A config file with every setting, shown when the file is missing.
pub const EXAMPLE: &str = r#"# Address and UDP port to listen on.
bind = "0.0.0.0:9100"
# The service's keys, made on first start. Keep them secret. The Noise key
# is for connections; the signing key signs login tickets.
noise_key_file = "account-service-noise.key"
signing_key_file = "account-service-signing.key"

[database]
url = "postgres://USER:PASSWORD@localhost:5432/wyrmwire_accounts"
# Seconds to keep retrying while the database isn't reachable at startup.
connect_timeout_secs = 30
max_connections = 10
"#;

/// The account service's settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_bind")]
    pub bind: SocketAddr,
    #[serde(default = "default_noise_key_file")]
    pub noise_key_file: PathBuf,
    #[serde(default = "default_signing_key_file")]
    pub signing_key_file: PathBuf,
    pub database: DatabaseConfig,
}

fn default_bind() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 9100))
}

fn default_noise_key_file() -> PathBuf {
    PathBuf::from("account-service-noise.key")
}

fn default_signing_key_file() -> PathBuf {
    PathBuf::from("account-service-signing.key")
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

fn default_connect_timeout_secs() -> u64 {
    30
}

fn default_max_connections() -> u32 {
    10
}

impl DatabaseConfig {
    /// How long to keep retrying while the database isn't reachable.
    pub fn connect_timeout(&self) -> Duration {
        Duration::from_secs(self.connect_timeout_secs)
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
        let config: Self = toml::from_str(text)?;
        if config.database.max_connections == 0 {
            return Err(ConfigError::Invalid(
                "database.max_connections must be at least 1".to_owned(),
            ));
        }
        if config.noise_key_file == config.signing_key_file {
            return Err(ConfigError::Invalid(
                "noise_key_file and signing_key_file must be different files".to_owned(),
            ));
        }
        Ok(config)
    }
}

/// Why the command-line arguments were refused.
#[derive(Debug, Error)]
pub enum ArgsError {
    #[error("--config needs a path")]
    MissingPath,
    #[error("unknown argument {0:?}. Usage: wyrmwire-account-service [--config <path>]")]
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
bind = "127.0.0.1:9200"
noise_key_file = "keys/noise.key"
signing_key_file = "keys/signing.key"

[database]
url = "postgres://wyrmwire:secret@localhost:5432/wyrmwire_accounts"
connect_timeout_secs = 5
max_connections = 4
"#;

    #[test]
    fn reads_all_settings() {
        let config = Config::from_toml(FULL).unwrap();
        assert_eq!(
            config.database.url,
            "postgres://wyrmwire:secret@localhost:5432/wyrmwire_accounts"
        );
        assert_eq!(config.database.connect_timeout(), Duration::from_secs(5));
        assert_eq!(config.database.max_connections, 4);
        assert_eq!(config.bind, "127.0.0.1:9200".parse().unwrap());
        assert_eq!(config.noise_key_file, PathBuf::from("keys/noise.key"));
        assert_eq!(config.signing_key_file, PathBuf::from("keys/signing.key"));
    }

    #[test]
    fn address_and_key_files_have_defaults() {
        let config = Config::from_toml(
            "[database]
url = \"postgres://localhost/a\"
",
        )
        .unwrap();
        assert_eq!(config.bind, "0.0.0.0:9100".parse().unwrap());
        assert_eq!(
            config.noise_key_file,
            PathBuf::from("account-service-noise.key")
        );
        assert_eq!(
            config.signing_key_file,
            PathBuf::from("account-service-signing.key")
        );
    }

    #[test]
    fn the_two_keys_need_different_files() {
        let same = "noise_key_file = \"a.key\"
signing_key_file = \"a.key\"
[database]
url = \"postgres://localhost/a\"
";
        assert!(matches!(
            Config::from_toml(same),
            Err(ConfigError::Invalid(_))
        ));
    }

    #[test]
    fn the_example_is_a_valid_config() {
        assert!(Config::from_toml(EXAMPLE).is_ok());
    }

    #[test]
    fn timeout_and_pool_size_have_defaults() {
        let config = Config::from_toml("[database]\nurl = \"postgres://localhost/a\"\n").unwrap();
        assert_eq!(config.database.connect_timeout(), Duration::from_secs(30));
        assert_eq!(config.database.max_connections, 10);
    }

    #[test]
    fn the_database_url_is_required() {
        assert!(matches!(
            Config::from_toml("[database]\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(Config::from_toml(""), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn unknown_settings_are_refused() {
        // cspell:disable-next-line
        let typo = "[database]\nurl = \"postgres://localhost/a\"\nmax_conections = 4\n";
        assert!(matches!(
            Config::from_toml(typo),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn a_pool_needs_at_least_one_connection() {
        let zero = "[database]\nurl = \"postgres://localhost/a\"\nmax_connections = 0\n";
        assert!(matches!(
            Config::from_toml(zero),
            Err(ConfigError::Invalid(_))
        ));
    }

    #[test]
    fn a_missing_file_names_the_path_and_shows_an_example() {
        let path = Path::new("no/such/account-service.toml");
        let err = Config::load(path).unwrap_err();
        assert!(matches!(err, ConfigError::NotFound { .. }));
        let message = err.to_string();
        assert!(
            message.contains("no/such/account-service.toml"),
            "{message}"
        );
        assert!(message.contains("[database]"), "{message}");
    }

    #[test]
    fn loads_a_file() {
        let dir = std::env::temp_dir().join(format!("wyrmwire-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("account-service.toml");
        std::fs::write(&path, FULL).unwrap();
        let config = Config::load(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(config.database.max_connections, 4);
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn config_path_defaults_to_the_working_directory() {
        assert_eq!(config_path(args(&[])).unwrap(), PathBuf::from(DEFAULT_PATH));
        assert_eq!(DEFAULT_PATH, "account-service.toml");
    }

    #[test]
    fn config_path_can_be_given() {
        assert_eq!(
            config_path(args(&["--config", "etc/accounts.toml"])).unwrap(),
            PathBuf::from("etc/accounts.toml")
        );
    }

    #[test]
    fn bad_arguments_are_refused() {
        assert!(config_path(args(&["--config"])).is_err());
        assert!(config_path(args(&["--verbose"])).is_err());
    }
}
