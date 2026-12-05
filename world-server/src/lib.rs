//! Wyrmwire world server: runs one persistent world.

pub mod config;
pub mod map_host;
pub mod players;
pub mod saver;
pub mod server;
pub mod sim_thread;
pub mod startup;
pub mod store;

/// The line printed when the server starts.
pub fn startup_banner() -> String {
    format!(
        "Wyrmwire world server {} (protocol {}, {} ticks/sec)",
        env!("CARGO_PKG_VERSION"),
        wyrmwire_protocol::PROTOCOL_VERSION,
        wyrmwire_sim::TICKS_PER_SECOND,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_names_the_server_and_its_versions() {
        let banner = startup_banner();
        assert!(banner.contains("Wyrmwire world server"));
        assert!(banner.contains(env!("CARGO_PKG_VERSION")));
        assert!(banner.contains(&format!("protocol {}", wyrmwire_protocol::PROTOCOL_VERSION)));
        assert!(banner.contains(&format!("{} ticks/sec", wyrmwire_sim::TICKS_PER_SECOND)));
    }
}
