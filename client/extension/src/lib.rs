//! Wyrmwire client: the Rust GDExtension loaded by the Godot project.

pub mod config;
pub mod connection;
pub mod describe;
pub mod driver;
pub mod map_view;
pub mod net_client;
pub mod world_state;

use godot::prelude::*;

struct WyrmwireExtension;

#[gdextension]
unsafe impl ExtensionLibrary for WyrmwireExtension {}

/// The line shown by the client's test scene.
pub fn client_banner() -> String {
    format!(
        "Wyrmwire client {} (protocol {}, {} ticks/sec)",
        env!("CARGO_PKG_VERSION"),
        wyrmwire_protocol::PROTOCOL_VERSION,
        wyrmwire_sim::TICKS_PER_SECOND,
    )
}

/// Version information for GDScript, and a check that the extension loaded.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
struct WyrmwireInfo {
    base: Base<RefCounted>,
}

#[godot_api]
impl WyrmwireInfo {
    #[func]
    fn banner(&self) -> GString {
        GString::from(client_banner().as_str())
    }

    #[func]
    fn protocol_version(&self) -> i64 {
        wyrmwire_protocol::PROTOCOL_VERSION.into()
    }

    #[func]
    fn ticks_per_second(&self) -> i64 {
        wyrmwire_sim::TICKS_PER_SECOND.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_names_the_client_and_its_versions() {
        let banner = client_banner();
        assert!(banner.contains("Wyrmwire client"));
        assert!(banner.contains(env!("CARGO_PKG_VERSION")));
        assert!(banner.contains(&format!("protocol {}", wyrmwire_protocol::PROTOCOL_VERSION)));
        assert!(banner.contains("20 ticks/sec"));
    }
}
