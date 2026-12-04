//! Drives a [`Connection`] from real UDP sockets, without blocking: each
//! call to [`Driver::poll`] reads every packet waiting, runs the timers,
//! and sends what's due. The Godot node calls it once a frame.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Instant;

use crate::connection::Connection;

/// Looks up a `host:port` address, preferring IPv4.
pub fn resolve(address: &str) -> io::Result<SocketAddr> {
    let found: Vec<SocketAddr> = address.to_socket_addrs()?.collect();
    found
        .iter()
        .find(|addr| addr.is_ipv4())
        .or(found.first())
        .copied()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{address} not found")))
}

/// The largest packet the transport sends.
const MAX_PACKET: usize = 1_500;

/// A connection and the sockets it talks through.
pub struct Driver {
    connection: Connection,
    v4: UdpSocket,
    /// Opened the first time an IPv6 address is used.
    v6: Option<UdpSocket>,
    start: Instant,
}

impl Driver {
    pub fn new(connection: Connection) -> io::Result<Self> {
        Ok(Self {
            connection,
            v4: open(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))?,
            v6: None,
            start: Instant::now(),
        })
    }

    pub fn connection(&mut self) -> &mut Connection {
        &mut self.connection
    }

    /// Receives what's waiting, runs the connection, and sends.
    pub fn poll(&mut self) -> io::Result<()> {
        let now = self.start.elapsed();
        let mut buffer = [0u8; MAX_PACKET];
        for socket in std::iter::once(&self.v4).chain(&self.v6) {
            loop {
                match socket.recv_from(&mut buffer) {
                    Ok((len, from)) => self.connection.receive_packet(from, &buffer[..len], now),
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                    Err(err) if is_harmless(&err) => {}
                    Err(err) => return Err(err),
                }
            }
        }
        self.connection.update(now);
        for (to, bytes) in self.connection.take_packets() {
            let socket = if to.is_ipv4() {
                &self.v4
            } else {
                match &self.v6 {
                    Some(socket) => socket,
                    None => self
                        .v6
                        .insert(open(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)))?),
                }
            };
            match socket.send_to(&bytes, to) {
                Ok(_) => {}
                // A full send buffer drops the packet; renet resends.
                Err(err) if err.kind() == io::ErrorKind::WouldBlock || is_harmless(&err) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

fn open(addr: SocketAddr) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind(addr)?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// Errors from an unreachable peer, which UDP reports on later calls (on
/// Windows as ConnectionReset). The transport's timeouts handle them.
fn is_harmless(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::HostUnreachable
            | io::ErrorKind::NetworkUnreachable
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_resolve_preferring_ipv4() {
        assert_eq!(
            resolve("127.0.0.1:9000").unwrap(),
            "127.0.0.1:9000".parse().unwrap()
        );
        assert!(resolve("localhost:9000").unwrap().is_ipv4());
        assert_eq!(
            resolve("[::1]:9000").unwrap(),
            "[::1]:9000".parse().unwrap()
        );
        assert!(resolve("no port").is_err());
    }
}
