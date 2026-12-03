//! Timing and limits for connections.

use std::time::Duration;

/// Timing and limits for connections. Both sides use the same values.
#[derive(Debug, Clone)]
pub struct Config {
    /// A client gives up connecting after this long; a server drops a
    /// half-open session (handshake answered, no data yet) after this long.
    pub handshake_timeout: Duration,
    /// How often a client resends its handshake while waiting.
    pub handshake_resend: Duration,
    /// A connection with no packets received for this long is dropped.
    pub idle_timeout: Duration,
    /// A keepalive goes out after this long without sending anything.
    pub keepalive: Duration,
    /// New handshakes a server accepts from one IP address per second.
    pub handshakes_per_second: u32,
    /// The most half-open sessions a server keeps at once.
    pub max_half_open: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            handshake_timeout: Duration::from_secs(5),
            handshake_resend: Duration::from_millis(500),
            idle_timeout: Duration::from_secs(10),
            keepalive: Duration::from_secs(1),
            handshakes_per_second: 5,
            max_half_open: 1_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn defaults() {
        let config = Config::default();
        assert_eq!(config.handshake_timeout, Duration::from_secs(5));
        assert_eq!(config.handshake_resend, Duration::from_millis(500));
        assert_eq!(config.idle_timeout, Duration::from_secs(10));
        assert_eq!(config.keepalive, Duration::from_secs(1));
        assert_eq!(config.handshakes_per_second, 5);
        assert_eq!(config.max_half_open, 1_000);
    }
}
