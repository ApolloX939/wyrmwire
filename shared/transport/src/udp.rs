//! Driving the transport with tokio UDP sockets.
//!
//! Each side has a `tick(wait)`: it receives packets until `wait` has
//! passed, then runs timers and sends what's queued. Call it once per game
//! tick or frame; use the core (`server()` or `client()`) in between to
//! send and receive messages.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout_at};

use crate::client::Client;
use crate::config::Config;
use crate::noise::{Keypair, PublicKey};
use crate::server::Server;

/// Room for any datagram we might be sent. Bigger ones are cut short and
/// then fail to parse.
const RECEIVE_BUFFER: usize = 2048;

/// A UDP receive error that only reports an earlier problem, not one with
/// the socket. Windows reports "connection reset" on a later receive when a
/// datagram we sent hit a closed port.
fn is_harmless(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused
    )
}

/// Receives datagrams until `deadline`, handing each to `handle`.
async fn receive_until(
    socket: &UdpSocket,
    deadline: Instant,
    mut handle: impl FnMut(SocketAddr, &[u8]),
) -> io::Result<()> {
    let mut buffer = [0; RECEIVE_BUFFER];
    loop {
        match timeout_at(deadline, socket.recv_from(&mut buffer)).await {
            Err(_elapsed) => return Ok(()),
            Ok(Ok((len, from))) => handle(from, &buffer[..len]),
            Ok(Err(err)) if is_harmless(&err) => {}
            Ok(Err(err)) => return Err(err),
        }
    }
}

/// Sends a datagram, ignoring the errors that only mean it can't arrive:
/// UDP gives no delivery promise anyway.
async fn send(socket: &UdpSocket, to: SocketAddr, bytes: &[u8]) -> io::Result<()> {
    match socket.send_to(bytes, to).await {
        Err(err) if is_harmless(&err) => Ok(()),
        result => result.map(|_| ()),
    }
}

/// A server's connections on a UDP socket.
pub struct UdpServer {
    socket: UdpSocket,
    server: Server,
    start: Instant,
}

impl UdpServer {
    /// Listens on `addr`.
    pub async fn bind(addr: SocketAddr, keys: Keypair, config: Config) -> io::Result<Self> {
        Ok(Self {
            socket: UdpSocket::bind(addr).await?,
            server: Server::new(keys, config),
            start: Instant::now(),
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// The connections: send and receive messages, read events.
    pub fn server(&mut self) -> &mut Server {
        &mut self.server
    }

    /// Receives packets for `wait`, then runs timers and sends.
    pub async fn tick(&mut self, wait: Duration) -> io::Result<()> {
        let start = self.start;
        let server = &mut self.server;
        receive_until(&self.socket, Instant::now() + wait, |from, bytes| {
            server.receive_packet(from, bytes, start.elapsed());
        })
        .await?;
        self.server.update(self.start.elapsed());
        for (to, bytes) in self.server.take_packets() {
            send(&self.socket, to, &bytes).await?;
        }
        Ok(())
    }
}

/// A client's connection on a UDP socket.
pub struct UdpClient {
    socket: UdpSocket,
    server_addr: SocketAddr,
    client: Client,
    start: Instant,
}

impl UdpClient {
    /// Starts connecting to the server at `server_addr` whose key is
    /// `server_key`, from a new socket on any local port.
    pub async fn connect(
        server_addr: SocketAddr,
        keys: Keypair,
        server_key: PublicKey,
        config: Config,
    ) -> io::Result<Self> {
        let local = if server_addr.is_ipv4() {
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
        } else {
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
        };
        let socket = UdpSocket::bind(local).await?;
        let start = Instant::now();
        let mut client = Self {
            socket,
            server_addr,
            client: Client::new(keys, server_key, config, Duration::ZERO),
            start,
        };
        client.flush().await?;
        Ok(client)
    }

    /// The connection: send and receive messages, check its state.
    pub fn client(&mut self) -> &mut Client {
        &mut self.client
    }

    /// Receives packets for `wait`, then runs timers and sends.
    pub async fn tick(&mut self, wait: Duration) -> io::Result<()> {
        let start = self.start;
        let server_addr = self.server_addr;
        let client = &mut self.client;
        receive_until(&self.socket, Instant::now() + wait, |from, bytes| {
            // Only the server may talk to us.
            if from == server_addr {
                client.receive_packet(bytes, start.elapsed());
            }
        })
        .await?;
        self.client.update(self.start.elapsed());
        self.flush().await
    }

    async fn flush(&mut self) -> io::Result<()> {
        for bytes in self.client.take_packets() {
            send(&self.socket, self.server_addr, &bytes).await?;
        }
        Ok(())
    }
}
