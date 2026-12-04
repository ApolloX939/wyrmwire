//! The client's config file, `client.toml`: where the account service is
//! and which worlds to offer, until the world directory exists. Looked for
//! in the user folder first (`user://client.toml`), then in the project
//! (`res://client.toml`, set up for the dev services).

use serde::Deserialize;
use thiserror::Error;
use wyrmwire_transport::PublicKey;

/// Where the account service is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceEntry {
    /// `host:port`, resolved when connecting.
    pub address: String,
    pub key: PublicKey,
}

/// A world to offer in the world list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldEntry {
    pub name: String,
    /// `host:port`, resolved when connecting.
    pub address: String,
    pub key: PublicKey,
}

/// The client's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientConfig {
    pub account_service: ServiceEntry,
    pub worlds: Vec<WorldEntry>,
}

/// Why the config couldn't be used.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("bad client.toml: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("bad client.toml: {0}")]
    Invalid(String),
}

/// The file as written, before keys and addresses are checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    account_service: RawEntry,
    #[serde(default)]
    worlds: Vec<RawWorld>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    address: String,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWorld {
    name: String,
    address: String,
    key: String,
}

impl ClientConfig {
    /// Parses and checks config text.
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let raw: RawConfig = toml::from_str(text)?;
        let account_service = ServiceEntry {
            address: checked_address(raw.account_service.address, "account_service")?,
            key: checked_key(&raw.account_service.key, "account_service")?,
        };
        let worlds = raw
            .worlds
            .into_iter()
            .map(|world| {
                let what = format!("world {:?}", world.name);
                Ok(WorldEntry {
                    address: checked_address(world.address, &what)?,
                    key: checked_key(&world.key, &what)?,
                    name: world.name,
                })
            })
            .collect::<Result<_, ConfigError>>()?;
        Ok(Self {
            account_service,
            worlds,
        })
    }
}

/// An address needs a host and a port.
fn checked_address(address: String, what: &str) -> Result<String, ConfigError> {
    match address.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => Ok(address),
        _ => Err(ConfigError::Invalid(format!(
            "{what}: address {address:?} needs a host and a port, like \"127.0.0.1:9000\""
        ))),
    }
}

fn checked_key(key: &str, what: &str) -> Result<PublicKey, ConfigError> {
    key.parse().map_err(|_| {
        ConfigError::Invalid(format!("{what}: key must be 64 hex digits, got {key:?}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "2b1234b8ece494c559b98d956076dcb1cf821d94c2c0fd60789afac2988d6e3b";
    const KEY_B: &str = "ad48bdceb0d3003aa2563e54a937b0be6d406dac6dde8000bdbdcb0a770fbc13";

    fn full() -> String {
        format!(
            r#"
[account_service]
address = "accounts.example.com:9100"
key = "{KEY_A}"

[[worlds]]
name = "Home"
address = "127.0.0.1:9000"
key = "{KEY_B}"

[[worlds]]
name = "Friends"
address = "friends.example.com:9000"
key = "{KEY_B}"
"#
        )
    }

    #[test]
    fn reads_the_service_and_the_worlds_in_order() {
        let config = ClientConfig::from_toml(&full()).unwrap();
        assert_eq!(
            config.account_service,
            ServiceEntry {
                address: "accounts.example.com:9100".to_owned(),
                key: KEY_A.parse().unwrap(),
            }
        );
        let names: Vec<&str> = config.worlds.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Home", "Friends"]);
        assert_eq!(config.worlds[1].address, "friends.example.com:9000");
        assert_eq!(config.worlds[1].key, KEY_B.parse().unwrap());
    }

    #[test]
    fn worlds_are_optional() {
        let text = format!("[account_service]\naddress = \"a:1\"\nkey = \"{KEY_A}\"\n");
        assert!(ClientConfig::from_toml(&text).unwrap().worlds.is_empty());
    }

    #[test]
    fn mistakes_are_refused_and_named() {
        let bad_key = full().replacen(KEY_B, "not a key", 1);
        let no_port = full().replace("127.0.0.1:9000", "127.0.0.1");
        // cspell:disable-next-line
        let unknown = full().replace("[[worlds]]\nname = \"Home\"", "[[worlds]]\nnmae = \"Home\"");
        for (text, says) in [
            (bad_key, "Home"),
            (no_port, "Home"),
            // cspell:disable-next-line
            (unknown, "nmae"),
            (String::new(), "account_service"),
        ] {
            let err = ClientConfig::from_toml(&text).unwrap_err().to_string();
            assert!(err.contains(says), "{err}");
        }
    }

    /// The checked-in dev setup lines up: client.toml and the dev world
    /// configs name the public halves of the dev key files.
    #[test]
    fn the_dev_setup_uses_the_dev_keys() {
        use wyrmwire_transport::Keypair;
        use wyrmwire_transport::noise::{parse_hex32, to_hex};

        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let read = |path: &str| std::fs::read_to_string(format!("{root}/{path}")).unwrap();
        let secret = |name: &str| parse_hex32(read(&format!("dev/keys/{name}")).trim()).unwrap();
        let noise = |name: &str| Keypair::from_private(secret(name)).public;

        let config = ClientConfig::from_toml(&read("client/godot/client.toml")).unwrap();
        assert_eq!(
            config.account_service.key,
            noise("account-service-noise.dev-key")
        );
        assert_eq!(config.worlds[0].key, noise("world-server-noise.dev-key"));

        let signing =
            ed25519_dalek::SigningKey::from_bytes(&secret("account-service-signing.dev-key"))
                .verifying_key();
        let line = format!("account_service_key = \"{}\"", to_hex(&signing.to_bytes()));
        for world in ["dev/world-server.toml", "dev/world-server.local.toml"] {
            assert!(read(world).contains(&line), "{world}");
        }
    }
}
