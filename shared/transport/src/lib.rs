//! Wyrmwire's network transport: UDP packets encrypted with the Noise
//! Protocol Framework (IK pattern), carrying renet's reliable channels.
//!
//! The core is sans-IO: it takes packets and the time in, and hands
//! packets out. A tokio socket wrapper drives it (the `udp` feature, on by
//! default); the client drives the core itself.

pub mod client;
pub mod config;
pub mod key_file;
pub mod noise;
pub mod packet;
pub mod replay;
pub mod server;
#[cfg(feature = "udp")]
pub mod udp;

#[cfg(test)]
mod connection_tests;

pub use client::{Client, ClientState};
pub use config::Config;
pub use noise::{Keypair, PublicKey};
/// Message bytes that can be shared without copying.
pub use renet::Bytes;
pub use server::{ClientId, Server, ServerEvent};
#[cfg(feature = "udp")]
pub use udp::{UdpClient, UdpServer};

use std::time::Duration;

use renet::{ChannelConfig, ConnectionConfig, SendType};

/// Why a connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectReason {
    /// The server never answered the handshake.
    HandshakeTimedOut,
    /// Nothing was received for the idle timeout.
    TimedOut,
    /// This side closed the connection.
    Closed,
    /// The other side closed the connection.
    ClosedByPeer,
    /// The reliable channel failed, for example because too much data
    /// went unacknowledged.
    Channel(String),
}

/// The one renet channel: reliable and ordered, both ways.
const CHANNEL: u8 = 0;

/// How many copies of a disconnect notice are sent, since any may be lost.
/// If all are, the other side times out instead.
const DISCONNECT_COPIES: usize = 3;

fn renet_config() -> ConnectionConfig {
    let channels = vec![ChannelConfig {
        channel_id: CHANNEL,
        max_memory_usage_bytes: 4 * 1024 * 1024,
        send_type: SendType::ReliableOrdered {
            resend_time: Duration::from_millis(300),
        },
    }];
    ConnectionConfig {
        available_bytes_per_tick: 60_000,
        server_channels_config: channels.clone(),
        client_channels_config: channels,
    }
}
