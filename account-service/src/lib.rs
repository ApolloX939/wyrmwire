//! Wyrmwire account service: accounts, codexes, world directory, and friends.

pub mod accounts;
pub mod clock;
pub mod config;
pub mod hash;
pub mod password;
pub mod recovery;
pub mod server;
pub mod sessions;
pub mod startup;
pub mod store;
pub mod tickets;
pub mod username;

/// The line printed when the service starts.
pub fn startup_banner() -> String {
    format!(
        "Wyrmwire account service {} (protocol {})",
        env!("CARGO_PKG_VERSION"),
        wyrmwire_protocol::PROTOCOL_VERSION,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_names_the_service_and_its_versions() {
        let banner = startup_banner();
        assert!(banner.contains("Wyrmwire account service"));
        assert!(banner.contains(env!("CARGO_PKG_VERSION")));
        assert!(banner.contains(&format!("protocol {}", wyrmwire_protocol::PROTOCOL_VERSION)));
    }
}
