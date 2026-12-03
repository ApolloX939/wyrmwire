//! Wyrmwire's network transport: UDP packets encrypted with the Noise
//! Protocol Framework (IK pattern), carrying renet's reliable channels.
//!
//! The core is sans-IO: it takes packets and the time in, and hands
//! packets out. A tokio socket wrapper drives it.

pub mod noise;
pub mod replay;
