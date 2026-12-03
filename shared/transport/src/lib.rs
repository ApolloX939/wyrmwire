//! Wyrmwire's network transport: UDP packets encrypted with the Noise
//! Protocol Framework (IK pattern), carrying renet's reliable channels.
//!
//! The core is sans-IO: it takes packets and the time in, and hands
//! packets out. A tokio socket wrapper drives it.

pub mod client;
pub mod config;
pub mod noise;
pub mod packet;
pub mod replay;
pub mod server;

#[cfg(test)]
mod connection_tests;

pub use client::{Client, ClientState};
pub use config::Config;
pub use noise::{Keypair, PublicKey};
pub use server::{ClientId, Server, ServerEvent};

/// Why a connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectReason {
    /// The server never answered the handshake.
    HandshakeTimedOut,
    /// Nothing was received for the idle timeout.
    TimedOut,
}
