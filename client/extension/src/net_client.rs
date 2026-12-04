//! The network node, kept as an autoload so it lives across scenes: reads
//! `client.toml`, holds the device key, polls the [`Driver`] each frame,
//! and turns the connection's events into signals with text for players.
//!
//! The device key file and the sockets are made on the first request, so
//! opening the menu doesn't touch the network.

use std::time::{SystemTime, UNIX_EPOCH};

use godot::classes::{FileAccess, INode, Node, ProjectSettings};
use godot::prelude::*;
use wyrmwire_transport::Keypair;
use wyrmwire_transport::key_file::load_or_create;

use crate::config::ClientConfig;
use crate::connection::{Connection, Event};
use crate::describe;
use crate::driver::{Driver, resolve};

/// Where the config is looked for, in order.
const CONFIG_PATHS: [&str; 2] = ["user://client.toml", "res://client.toml"];

/// The device's key: one per device, in the user folder.
const DEVICE_KEY_PATH: &str = "user://device.key";

/// The last username logged in with, to fill in the login screen.
const LAST_USERNAME_PATH: &str = "user://last_username.txt";

#[derive(GodotClass)]
#[class(base = Node)]
pub struct NetClient {
    base: Base<Node>,
    config: Result<ClientConfig, String>,
    driver: Option<Driver>,
}

#[godot_api]
impl INode for NetClient {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            config: load_config(),
            driver: None,
        }
    }

    fn process(&mut self, _delta: f64) {
        let Some(driver) = &mut self.driver else {
            return;
        };
        if let Err(err) = driver.poll() {
            let text = format!("Network error: {err}");
            self.driver = None;
            self.signals()
                .account_closed()
                .emit(&GString::from(text.as_str()));
            return;
        }
        while let Some(event) = self
            .driver
            .as_mut()
            .and_then(|d| d.connection().next_event())
        {
            self.announce(event);
        }
    }
}

#[godot_api]
impl NetClient {
    /// Signed up and logged in. Show the recovery codes once.
    #[signal]
    fn signed_up(username: GString, recovery_codes: PackedStringArray);
    /// Logged in, by login or recovery.
    #[signal]
    fn logged_in(username: GString);
    /// A sign-up, login, recovery, or new codes was refused.
    #[signal]
    fn refused(text: GString);
    /// New recovery codes, replacing the old ones.
    #[signal]
    fn recovery_codes(codes: PackedStringArray);
    /// Logged out by the account service, or lost it.
    #[signal]
    fn account_closed(text: GString);
    /// In the world: the map is ready.
    #[signal]
    fn joined();
    /// Not in the world anymore, or never got in.
    #[signal]
    fn left(text: GString);

    /// Why the node can't connect (a bad or missing `client.toml`), or
    /// empty when it can.
    #[func]
    fn setup_problem(&self) -> GString {
        self.config
            .as_ref()
            .err()
            .map_or_else(GString::new, |p| GString::from(p.as_str()))
    }

    /// The worlds `client.toml` offers, in order. `join` takes an index.
    #[func]
    fn world_names(&self) -> PackedStringArray {
        self.config
            .iter()
            .flat_map(|c| &c.worlds)
            .map(|w| GString::from(w.name.as_str()))
            .collect()
    }

    /// The username logged in as, or empty.
    #[func]
    fn username(&mut self) -> GString {
        let name = self
            .driver
            .as_mut()
            .and_then(|d| d.connection().username().map(str::to_owned));
        name.map_or_else(GString::new, |n| GString::from(n.as_str()))
    }

    /// The last username logged in with on this device, or empty.
    #[func]
    fn last_username(&self) -> GString {
        FileAccess::get_file_as_string(LAST_USERNAME_PATH).strip_edges()
    }

    /// Whether the world's map is ready.
    #[func]
    pub fn in_world(&mut self) -> bool {
        self.connection().is_some_and(|c| c.world().is_some())
    }

    #[func]
    fn sign_up(&mut self, username: GString, password: GString) {
        if let Some(c) = self.started(Self::refuse) {
            c.sign_up(&username.to_string(), &password.to_string());
        }
    }

    #[func]
    fn log_in(&mut self, username: GString, password: GString) {
        if let Some(c) = self.started(Self::refuse) {
            c.log_in(&username.to_string(), &password.to_string());
        }
    }

    #[func]
    fn recover(&mut self, username: GString, code: GString, new_password: GString) {
        if let Some(c) = self.started(Self::refuse) {
            c.recover(
                &username.to_string(),
                &code.to_string(),
                &new_password.to_string(),
            );
        }
    }

    #[func]
    fn new_recovery_codes(&mut self) {
        if let Some(c) = self.started(Self::refuse) {
            c.new_recovery_codes();
        }
    }

    /// Leaves any world and closes the account service connection.
    #[func]
    fn log_out(&mut self) {
        if let Some(c) = self.connection() {
            c.log_out();
        }
    }

    /// Joins the world at `index` in [`Self::world_names`].
    #[func]
    fn join(&mut self, index: i64) {
        let world = self.config.as_ref().ok().and_then(|c| {
            let i = usize::try_from(index).ok()?;
            c.worlds.get(i).cloned()
        });
        let Some(world) = world else {
            self.leave_with(format!("There's no world {index}."));
            return;
        };
        let addr = match resolve(&world.address) {
            Ok(addr) => addr,
            Err(err) => {
                self.leave_with(format!("Can't find {}: {err}", world.address));
                return;
            }
        };
        if let Some(c) = self.started(Self::leave_with) {
            c.join(addr, world.key);
        }
    }

    /// Leaves the world, telling the server.
    #[func]
    fn leave(&mut self) {
        if let Some(c) = self.connection() {
            c.leave();
        }
    }
}

impl NetClient {
    /// The connection, if anything was asked of it yet.
    pub fn connection(&mut self) -> Option<&mut Connection> {
        self.driver.as_mut().map(Driver::connection)
    }

    /// The connection, made on first use. If it can't be made, says why
    /// through `fail` and returns `None`.
    fn started(&mut self, fail: fn(&mut Self, String)) -> Option<&mut Connection> {
        if self.driver.is_none() {
            match self.start() {
                Ok(driver) => self.driver = Some(driver),
                Err(problem) => {
                    fail(self, problem);
                    return None;
                }
            }
        }
        self.connection()
    }

    fn start(&self) -> Result<Driver, String> {
        let config = self.config.as_ref().map_err(Clone::clone)?;
        let path = ProjectSettings::singleton()
            .globalize_path(DEVICE_KEY_PATH)
            .to_string();
        let (private, _) = load_or_create(path.as_ref(), || Keypair::generate().private_key())
            .map_err(|err| err.to_string())?;
        let service = &config.account_service;
        let addr = resolve(&service.address).map_err(|err| {
            format!(
                "Can't find the account service at {}: {err}",
                service.address
            )
        })?;
        let connection = Connection::new(Keypair::from_private(private), addr, service.key);
        Driver::new(connection).map_err(|err| format!("Can't open a network socket: {err}"))
    }

    fn refuse(&mut self, text: String) {
        self.signals().refused().emit(&GString::from(text.as_str()));
    }

    fn leave_with(&mut self, text: String) {
        self.signals().left().emit(&GString::from(text.as_str()));
    }

    fn announce(&mut self, event: Event) {
        let now = unix_now();
        let text = |s: String| GString::from(s.as_str());
        match event {
            Event::SignedUp {
                username,
                recovery_codes,
            } => {
                remember_username(&username);
                let codes = strings(&recovery_codes);
                self.signals().signed_up().emit(&text(username), &codes);
            }
            Event::LoggedIn { username } => {
                remember_username(&username);
                self.signals().logged_in().emit(&text(username));
            }
            Event::Refused(why) => self
                .signals()
                .refused()
                .emit(&text(describe::refusal(&why, now))),
            Event::RecoveryCodes(codes) => self.signals().recovery_codes().emit(&strings(&codes)),
            Event::AccountClosed(why) => self
                .signals()
                .account_closed()
                .emit(&text(describe::account_closed(&why))),
            Event::Joined => self.signals().joined().emit(),
            Event::Left(why) => self.signals().left().emit(&text(describe::left(&why, now))),
        }
    }
}

/// Reads the first config file found.
fn load_config() -> Result<ClientConfig, String> {
    let Some(path) = CONFIG_PATHS
        .into_iter()
        .find(|p| FileAccess::file_exists(*p))
    else {
        return Err(format!("No client.toml in {}.", CONFIG_PATHS.join(" or ")));
    };
    let text = FileAccess::get_file_as_string(path).to_string();
    ClientConfig::from_toml(&text).map_err(|err| format!("{path}: {err}"))
}

fn remember_username(username: &str) {
    if let Some(mut file) = FileAccess::open(
        LAST_USERNAME_PATH,
        godot::classes::file_access::ModeFlags::WRITE,
    ) {
        file.store_string(username);
    }
}

fn strings(list: &[String]) -> PackedStringArray {
    list.iter().map(|s| GString::from(s.as_str())).collect()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
