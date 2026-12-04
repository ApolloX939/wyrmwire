//! The world server: players connect over the transport and play on the
//! map. One async loop runs the network; the map runs on the sim pool.
//! With a store, the world is loaded or made at the start, then saved
//! every interval and on a clean stop by a writer task, so the sim never
//! waits for the database.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use wyrmwire_protocol::{ClientMessage, CloseReason, ServerMessage, decode, encode};
use wyrmwire_transport::{
    Bytes, Config as TransportConfig, Keypair, PublicKey, ServerEvent, UdpServer,
};

use wyrmwire_sim::save::MapSave;

use crate::config::Config;
use crate::map_host::{MapHost, MapHostError, WorldSettings};
use crate::players::{ClientId, CommandCheck, Join, Players, Tickets};
use crate::saver::Saver;
use crate::sim_thread::{FromMap, SimError, SimThread, ToMap};
use crate::store::{StoreError, WorldStore};

/// How long each turn of the network loop waits for packets.
const TURN: Duration = Duration::from_millis(5);

/// How long a rejected or replaced player stays connected, so the reason
/// arrives.
const CLOSE_AFTER: Duration = Duration::from_secs(1);

/// Why the server couldn't start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("couldn't listen on the configured address: {0}")]
    Bind(#[from] std::io::Error),
    #[error(transparent)]
    Sim(#[from] SimError),
    #[error("couldn't make the world: {0}")]
    Map(#[from] MapHostError),
    #[error("couldn't load or save the world: {0}")]
    Store(#[from] StoreError),
}

/// Where the running world came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldOrigin {
    /// Made from the config's world settings, and saved.
    Made,
    /// Loaded from the store; the config's world settings were ignored.
    Loaded {
        seed: u64,
        width: u32,
        height: u32,
        tick: u64,
    },
}

/// Saving while the server runs: saves go to a writer task.
struct Saving {
    to_writer: UnboundedSender<MapSave>,
    writer: JoinHandle<Option<u64>>,
    interval: Duration,
    next: Instant,
    /// Saves asked of the map and not yet received.
    asked: usize,
}

impl Saving {
    fn start<S: WorldStore + 'static>(store: S, mut saver: Saver, interval: Duration) -> Self {
        let (to_writer, mut saves) = unbounded_channel::<MapSave>();
        // Returns the tick of the last save, if it was written.
        let writer = tokio::spawn(async move {
            let mut last = None;
            while let Some(save) = saves.recv().await {
                let tick = save.tick;
                let changes = saver.changes(save);
                match store.save(&changes).await {
                    Ok(()) => last = Some(tick),
                    Err(err) => {
                        eprintln!(
                            "Couldn't save the world: {err}. Trying again with the next save."
                        );
                        saver.failed(changes);
                        last = None;
                    }
                }
            }
            last
        });
        Self {
            to_writer,
            writer,
            interval,
            next: Instant::now() + interval,
            asked: 0,
        }
    }

    /// Hands a save from the map to the writer.
    fn write(&mut self, save: MapSave) {
        self.asked = self.asked.saturating_sub(1);
        let _ = self.to_writer.send(save);
    }

    /// Waits for the writer to finish; the tick of the last save if it
    /// was written.
    async fn finish(self) -> Option<u64> {
        drop(self.to_writer);
        self.writer.await.ok().flatten()
    }
}

/// A running world server.
pub struct WorldServer {
    udp: UdpServer,
    sim: SimThread,
    players: Players,
    public_key: PublicKey,
    /// Clients with an open connection, and the keys they proved.
    connected: BTreeMap<ClientId, PublicKey>,
    /// Joined players who have their snapshot, so get every tick update.
    in_step: HashSet<ClientId>,
    /// Clients to disconnect once the reason has gone out.
    closing: Vec<(ClientId, Instant)>,
    /// `None` when the world is kept in memory only.
    saving: Option<Saving>,
}

impl WorldServer {
    /// Makes the world from the config, keeping it in memory only, listens
    /// on the configured address, and starts the map.
    pub async fn start(config: &Config, keys: Keypair) -> Result<Self, StartError> {
        let host = MapHost::new(&WorldSettings::from(&config.world))?;
        Self::listen(config, keys, host, None).await
    }

    /// Loads the world from `store`, or makes it from the config and saves
    /// it, then listens and starts the map. The world is saved every
    /// interval and when the server stops.
    pub async fn start_saved<S: WorldStore + 'static>(
        config: &Config,
        keys: Keypair,
        store: S,
    ) -> Result<(Self, WorldOrigin), StartError> {
        let (host, saver, origin) = match store.load().await? {
            Some(saved) => {
                let host = MapHost::from_save(&saved.save, config.world.speed)?;
                let origin = WorldOrigin::Loaded {
                    seed: saved.seed,
                    width: saved.save.width,
                    height: saved.save.height,
                    tick: saved.save.tick,
                };
                (host, Saver::loaded(saved.seed, &saved.save), origin)
            }
            None => {
                let mut host = MapHost::new(&WorldSettings::from(&config.world))?;
                let mut saver = Saver::new(config.world.seed);
                store.save(&saver.changes(host.take_save())).await?;
                (host, saver, WorldOrigin::Made)
            }
        };
        let saving = Saving::start(store, saver, config.save_interval());
        let server = Self::listen(config, keys, host, Some(saving)).await?;
        Ok((server, origin))
    }

    async fn listen(
        config: &Config,
        keys: Keypair,
        host: MapHost,
        saving: Option<Saving>,
    ) -> Result<Self, StartError> {
        let public_key = keys.public;
        let udp = UdpServer::bind(config.bind, keys, TransportConfig::default()).await?;
        let sim = SimThread::spawn(host, config.sim_threads())?;
        let tickets = match config.account_service_key {
            Some(service_key) if !config.dev_accept_any_ticket => Tickets::Check {
                service_key: Box::new(service_key),
                world_key: public_key.0,
            },
            _ => Tickets::AcceptAny,
        };
        Ok(Self {
            udp,
            sim,
            players: Players::new(config.max_players, tickets),
            public_key,
            connected: BTreeMap::new(),
            in_step: HashSet::new(),
            closing: Vec::new(),
            saving,
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.udp.local_addr()
    }

    /// The key clients need to connect.
    pub fn public_key(&self) -> PublicKey {
        self.public_key
    }

    /// Runs until `shutdown` finishes, then disconnects everyone, saves
    /// the world one last time, and stops the map.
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
            self.save_if_due();
        }
        for client in std::mem::take(&mut self.connected).into_keys() {
            self.udp.server().disconnect(client);
        }
        self.udp.tick(Duration::ZERO).await?;
        self.save_last().await;
        self.sim.stop();
        Ok(())
    }

    fn save_if_due(&mut self) {
        let Some(saving) = &mut self.saving else {
            return;
        };
        if Instant::now() >= saving.next {
            saving.next += saving.interval;
            saving.asked += 1;
            self.sim.send(ToMap::Save);
        }
    }

    /// Asks the map for a last save, writes it and any still on the way,
    /// and waits for the writer.
    async fn save_last(&mut self) {
        let Some(mut saving) = self.saving.take() else {
            return;
        };
        saving.asked += 1;
        self.sim.send(ToMap::Save);
        while saving.asked > 0 {
            match self.sim.receive().await {
                Some(FromMap::Save(save)) => saving.write(save),
                Some(_) => {}
                None => break,
            }
        }
        match saving.finish().await {
            Some(tick) => println!("Saved the world at tick {tick}."),
            None => {
                eprintln!("The world's last save failed; changes since the one before are lost.")
            }
        }
    }

    fn handle_events(&mut self) {
        while let Some(event) = self.udp.server().next_event() {
            match event {
                ServerEvent::Connected { client, key, addr } => {
                    println!("{client:?} connected from {addr}");
                    self.connected.insert(client, key);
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
        let clients: Vec<ClientId> = self.connected.keys().copied().collect();
        for client in clients {
            while self.connected.contains_key(&client) {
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
            ClientMessage::Hello(hello) => {
                let Some(key) = self.connected.get(&client) else {
                    return;
                };
                match self.players.hello(client, &key.0, &hello, unix_now()) {
                    Join::Joined { replaced } => {
                        match self.players.account(client) {
                            Some(account) => {
                                println!(
                                    "{client:?} joined as {} ({})",
                                    account.username, account.id
                                )
                            }
                            None => println!("{client:?} joined"),
                        }
                        if let Some(old) = replaced {
                            println!("{old:?} replaced by {client:?}; closing");
                            self.in_step.remove(&old);
                            self.send(old, &ServerMessage::Closing(CloseReason::JoinedElsewhere));
                            self.close_soon(old);
                        }
                        self.sim.send(ToMap::Join(client));
                    }
                    Join::AlreadyJoined => {}
                    Join::Rejected(reason) => {
                        println!("{client:?} rejected: {reason:?}");
                        self.send(client, &ServerMessage::Rejected(reason));
                        self.close_soon(client);
                    }
                }
            }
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
                FromMap::Save(save) => {
                    if let Some(saving) = &mut self.saving {
                        saving.write(save);
                    }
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

    fn close_soon(&mut self, client: ClientId) {
        self.closing.push((client, Instant::now() + CLOSE_AFTER));
    }

    fn send(&mut self, client: ClientId, message: &ServerMessage) {
        self.udp.server().send(client, encode(message));
    }
}

/// Seconds since the Unix epoch, as tickets count time.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}
