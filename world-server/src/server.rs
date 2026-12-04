//! The world server: players connect over the transport and play on the
//! map. One async loop runs the network; the map runs on the sim pool.

use std::collections::{BTreeSet, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::time::Instant;
use wyrmwire_protocol::{ClientMessage, ServerMessage, decode, encode};
use wyrmwire_transport::{
    Bytes, Config as TransportConfig, Keypair, PublicKey, ServerEvent, UdpServer,
};

use crate::config::Config;
use crate::map_host::WorldSettings;
use crate::players::{ClientId, CommandCheck, Join, Players};
use crate::sim_thread::{FromMap, SimError, SimThread, ToMap};

/// How long each turn of the network loop waits for packets.
const TURN: Duration = Duration::from_millis(5);

/// How long a rejected player stays connected, so the rejection arrives.
const CLOSE_AFTER_REJECT: Duration = Duration::from_secs(1);

/// Why the server couldn't start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("couldn't listen on the configured address: {0}")]
    Bind(#[from] std::io::Error),
    #[error(transparent)]
    Sim(#[from] SimError),
}

/// A running world server.
pub struct WorldServer {
    udp: UdpServer,
    sim: SimThread,
    players: Players,
    public_key: PublicKey,
    /// Clients with an open connection.
    connected: BTreeSet<ClientId>,
    /// Joined players who have their snapshot, so get every tick update.
    in_step: HashSet<ClientId>,
    /// Rejected clients to disconnect once their rejection has gone out.
    closing: Vec<(ClientId, Instant)>,
}

impl WorldServer {
    /// Listens on the configured address and starts the map.
    pub async fn start(config: &Config, keys: Keypair) -> Result<Self, StartError> {
        let public_key = keys.public;
        let udp = UdpServer::bind(config.bind, keys, TransportConfig::default()).await?;
        let sim = SimThread::spawn(&WorldSettings::from(&config.world), config.sim_threads())?;
        Ok(Self {
            udp,
            sim,
            players: Players::new(config.max_players, config.dev_accept_any_ticket),
            public_key,
            connected: BTreeSet::new(),
            in_step: HashSet::new(),
            closing: Vec::new(),
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.udp.local_addr()
    }

    /// The key clients need to connect.
    pub fn public_key(&self) -> PublicKey {
        self.public_key
    }

    /// Runs until `shutdown` finishes, then disconnects everyone and stops
    /// the map.
    pub async fn run(mut self, shutdown: impl Future<Output = ()>) -> std::io::Result<()> {
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                result = self.udp.tick(TURN) => result?,
            }
            self.handle_events();
            self.handle_messages();
            self.handle_map();
            self.close_rejected();
        }
        for client in std::mem::take(&mut self.connected) {
            self.udp.server().disconnect(client);
        }
        self.udp.tick(Duration::ZERO).await?;
        self.sim.stop();
        Ok(())
    }

    fn handle_events(&mut self) {
        while let Some(event) = self.udp.server().next_event() {
            match event {
                ServerEvent::Connected { client, addr, .. } => {
                    println!("{client:?} connected from {addr}");
                    self.connected.insert(client);
                }
                ServerEvent::Disconnected { client, reason } => {
                    println!("{client:?} disconnected: {reason:?}");
                    self.forget(client);
                }
            }
        }
    }

    fn forget(&mut self, client: ClientId) {
        let controller = self.players.controller();
        self.connected.remove(&client);
        self.in_step.remove(&client);
        self.closing.retain(|(c, _)| *c != client);
        self.players.leave(client);
        if controller == Some(client) {
            match self.players.controller() {
                Some(next) => println!("{next:?} now controls the map"),
                None => println!("Nobody controls the map"),
            }
        }
    }

    fn handle_messages(&mut self) {
        let clients: Vec<ClientId> = self.connected.iter().copied().collect();
        for client in clients {
            while self.connected.contains(&client) {
                let Some(bytes) = self.udp.server().receive_message(client) else {
                    break;
                };
                match decode::<ClientMessage>(&bytes) {
                    Ok(message) => self.handle_message(client, message),
                    Err(err) => {
                        println!("{client:?} sent a bad message ({err}); disconnecting");
                        self.udp.server().disconnect(client);
                        self.forget(client);
                    }
                }
            }
        }
    }

    fn handle_message(&mut self, client: ClientId, message: ClientMessage) {
        match message {
            ClientMessage::Hello(hello) => match self.players.hello(client, &hello) {
                Join::Joined => {
                    println!("{client:?} joined");
                    self.sim.send(ToMap::Join(client));
                }
                Join::AlreadyJoined => {}
                Join::Rejected(reason) => {
                    println!("{client:?} rejected: {reason:?}");
                    self.send(client, &ServerMessage::Rejected(reason));
                    self.closing
                        .push((client, Instant::now() + CLOSE_AFTER_REJECT));
                }
            },
            ClientMessage::Command(command) => match self.players.check_command(client) {
                CommandCheck::Allowed => self.sim.send(ToMap::Command { client, command }),
                refused => println!("Ignored a command from {client:?}: {refused:?}"),
            },
        }
    }

    fn handle_map(&mut self) {
        while let Some(message) = self.sim.try_receive() {
            match message {
                FromMap::Update(update) => {
                    // Encoded once, shared by every player without copying.
                    let bytes = Bytes::from(encode(&ServerMessage::TickUpdate(update)));
                    for &client in &self.in_step {
                        self.udp.server().send(client, bytes.clone());
                    }
                }
                FromMap::Joined {
                    client,
                    welcome,
                    snapshot,
                } => {
                    // They may have left while the snapshot was taken.
                    if self.players.is_joined(client) {
                        self.send(client, &ServerMessage::Welcome(welcome));
                        self.send(client, &ServerMessage::MapSnapshot(snapshot));
                        self.in_step.insert(client);
                    }
                }
                FromMap::CommandRefused { client, error } => {
                    println!("The map refused a command from {client:?}: {error}");
                }
            }
        }
    }

    fn close_rejected(&mut self) {
        let now = Instant::now();
        let (due, waiting): (Vec<_>, Vec<_>) =
            self.closing.drain(..).partition(|(_, at)| *at <= now);
        self.closing = waiting;
        for (client, _) in due {
            self.udp.server().disconnect(client);
            self.forget(client);
        }
    }

    fn send(&mut self, client: ClientId, message: &ServerMessage) {
        self.udp.server().send(client, encode(message));
    }
}
