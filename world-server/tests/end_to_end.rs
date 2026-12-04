//! A world server running in-process, with players connecting over UDP on
//! localhost.

use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;
use wyrmwire_protocol::{
    ClientMessage, Hello, MapSnapshot, PROTOCOL_VERSION, RejectReason, ServerMessage, TickUpdate,
    Tile, WireCommand, decode, encode,
};
use wyrmwire_sim::map::{TileMap, TilePos};
use wyrmwire_sim::map_sim::ColonistView;
use wyrmwire_sim::terrain::{TerrainDefs, TerrainId};
use wyrmwire_transport::{ClientState, Config as TransportConfig, Keypair, PublicKey, UdpClient};
use wyrmwire_world_server::config::Config;
use wyrmwire_world_server::server::WorldServer;

const WAIT: Duration = Duration::from_secs(5);

/// A running server; stops when dropped.
struct TestServer {
    addr: std::net::SocketAddr,
    key: PublicKey,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl TestServer {
    async fn start(extra: &str) -> Self {
        let text = format!(
            "bind = \"127.0.0.1:0\"\nsim_threads = 1\n{extra}\n[world]\nseed = 9\nmap_width = 64\nmap_height = 64\n"
        );
        let config = Config::from_toml(&text).unwrap();
        let server = WorldServer::start(&config, Keypair::generate())
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let key = server.public_key();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(async move {
            server
                .run(async {
                    let _ = stopped.await;
                })
                .await
                .unwrap();
        });
        Self {
            addr,
            key,
            stop: Some(stop),
            task: Some(task),
        }
    }

    async fn dev() -> Self {
        Self::start("dev_accept_any_ticket = true").await
    }

    async fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.task.take().unwrap().await.unwrap();
    }
}

/// A player, with its own copy of the map built from what it's sent.
struct Player {
    udp: UdpClient,
    map: Option<TileMap>,
    colonists: Vec<ColonistView>,
    last_tick: Option<u64>,
    updates: Vec<TickUpdate>,
}

impl Player {
    async fn connect(server: &TestServer) -> Self {
        let udp = UdpClient::connect(
            server.addr,
            Keypair::generate(),
            server.key,
            TransportConfig::default(),
        )
        .await
        .unwrap();
        Self {
            udp,
            map: None,
            colonists: Vec::new(),
            last_tick: None,
            updates: Vec::new(),
        }
    }

    fn send(&mut self, message: &ClientMessage) {
        self.udp.client().send(encode(message));
    }

    fn hello(&mut self) {
        self.send(&ClientMessage::Hello(Hello {
            protocol_version: PROTOCOL_VERSION,
            ticket: Vec::new(),
        }));
    }

    fn command(&mut self, command: WireCommand) {
        self.send(&ClientMessage::Command(command));
    }

    /// The next message from the server, or `None` after `WAIT`.
    async fn next(&mut self) -> Option<ServerMessage> {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if let Some(bytes) = self.udp.client().receive_message() {
                return Some(decode(&bytes).unwrap());
            }
            self.udp.tick(Duration::from_millis(5)).await.unwrap();
        }
        None
    }

    /// Joins: Hello, then Welcome and a snapshot.
    async fn join(&mut self) -> MapSnapshot {
        self.hello();
        let Some(ServerMessage::Welcome(welcome)) = self.next().await else {
            panic!("no welcome");
        };
        let Some(ServerMessage::MapSnapshot(snapshot)) = self.next().await else {
            panic!("no snapshot");
        };
        assert_eq!(snapshot.tick, welcome.tick);
        self.map = Some(TileMap::from_snapshot(&snapshot, &TerrainDefs::builtin()).unwrap());
        self.colonists = snapshot
            .colonists
            .iter()
            .cloned()
            .map(ColonistView::from)
            .collect();
        self.last_tick = Some(snapshot.tick);
        snapshot
    }

    /// Receives and applies tick updates for `time`, checking that ticks
    /// follow each other with none missed.
    async fn follow(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.udp.tick(Duration::from_millis(5)).await.unwrap();
            while let Some(bytes) = self.udp.client().receive_message() {
                let ServerMessage::TickUpdate(update) = decode(&bytes).unwrap() else {
                    panic!("expected a tick update");
                };
                self.apply(update);
            }
        }
    }

    fn apply(&mut self, update: TickUpdate) {
        let last = self.last_tick.expect("joined");
        assert_eq!(update.tick, last + 1, "ticks must follow each other");
        self.last_tick = Some(update.tick);
        let defs = TerrainDefs::builtin();
        for chunk in &update.chunks {
            self.map
                .as_mut()
                .unwrap()
                .apply_chunk(chunk, &defs)
                .unwrap();
        }
        for full in &update.colonists {
            let view = ColonistView::from(full.clone());
            match self.colonists.iter_mut().find(|c| c.id == view.id) {
                Some(slot) => *slot = view,
                None => self.colonists.push(view),
            }
        }
        for motion in &update.motion {
            let slot = self
                .colonists
                .iter_mut()
                .find(|c| c.id.0 == motion.id)
                .unwrap();
            slot.apply_motion(motion).unwrap();
        }
        self.updates.push(update);
    }

    fn terrain(&self, x: i32, y: i32) -> TerrainId {
        self.map
            .as_ref()
            .unwrap()
            .terrain(TilePos::new(x, y))
            .unwrap()
    }

    /// Ticks the connection until it's closed, or `WAIT` passes.
    async fn wait_closed(&mut self) -> bool {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            self.udp.tick(Duration::from_millis(5)).await.unwrap();
            if matches!(self.udp.client().state(), ClientState::Disconnected(_)) {
                return true;
            }
        }
        false
    }
}

/// A terrain id other than `not`.
fn other_terrain(not: TerrainId) -> u16 {
    if not.0 == 0 { 1 } else { 0 }
}

#[tokio::test]
async fn a_player_joins_and_follows_every_tick() {
    let server = TestServer::dev().await;
    let mut player = Player::connect(&server).await;
    let snapshot = player.join().await;
    assert_eq!((snapshot.width, snapshot.height), (64, 64));
    assert_eq!(snapshot.colonists.len(), 3);
    player.follow(Duration::from_millis(500)).await;
    let ticks = player.last_tick.unwrap() - snapshot.tick;
    assert!(ticks >= 5, "only {ticks} ticks in half a second");
    server.stop().await;
}

#[tokio::test]
async fn the_controllers_commands_reach_every_player() {
    let server = TestServer::dev().await;
    let mut first = Player::connect(&server).await;
    first.join().await;
    let mut second = Player::connect(&server).await;
    second.join().await;

    let terrain = other_terrain(first.terrain(3, 3));
    first.command(WireCommand::SetTerrain {
        tile: Tile { x: 3, y: 3 },
        terrain,
    });
    first.command(WireCommand::MoveTo {
        colonist: 0,
        target: Tile { x: 60, y: 60 },
    });
    let start = first.colonists[0].pos;
    for _ in 0..10 {
        first.follow(Duration::from_millis(50)).await;
        second.follow(Duration::from_millis(50)).await;
    }
    for player in [&first, &second] {
        assert_eq!(player.terrain(3, 3), TerrainId(terrain));
        assert_ne!(player.colonists[0].pos, start);
    }
    server.stop().await;
}

#[tokio::test]
async fn other_players_commands_are_ignored_until_they_control_the_map() {
    let server = TestServer::dev().await;
    let mut first = Player::connect(&server).await;
    first.join().await;
    let mut second = Player::connect(&server).await;
    second.join().await;

    let before = second.terrain(10, 10);
    second.command(WireCommand::SetTerrain {
        tile: Tile { x: 10, y: 10 },
        terrain: other_terrain(before),
    });
    second.follow(Duration::from_millis(400)).await;
    assert_eq!(second.terrain(10, 10), before);

    // The first player leaves; control passes to the second.
    first.udp.client().disconnect();
    first.udp.tick(Duration::from_millis(5)).await.unwrap();
    second.follow(Duration::from_millis(300)).await;
    second.command(WireCommand::SetTerrain {
        tile: Tile { x: 10, y: 10 },
        terrain: other_terrain(before),
    });
    second.follow(Duration::from_millis(400)).await;
    assert_ne!(second.terrain(10, 10), before);
    server.stop().await;
}

#[tokio::test]
async fn a_different_protocol_version_is_rejected_and_closed() {
    let server = TestServer::dev().await;
    let mut player = Player::connect(&server).await;
    player.send(&ClientMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION + 1,
        ticket: Vec::new(),
    }));
    assert_eq!(
        player.next().await,
        Some(ServerMessage::Rejected(RejectReason::VersionMismatch {
            server: PROTOCOL_VERSION
        }))
    );
    assert!(player.wait_closed().await);
    server.stop().await;
}

#[tokio::test]
async fn tickets_are_refused_without_the_dev_setting() {
    let server = TestServer::start("").await;
    let mut player = Player::connect(&server).await;
    player.hello();
    assert_eq!(
        player.next().await,
        Some(ServerMessage::Rejected(RejectReason::BadTicket))
    );
    server.stop().await;
}

#[tokio::test]
async fn a_full_server_rejects_more_players() {
    let server = TestServer::start("dev_accept_any_ticket = true\nmax_players = 1").await;
    let mut first = Player::connect(&server).await;
    first.join().await;
    let mut second = Player::connect(&server).await;
    second.hello();
    assert_eq!(
        second.next().await,
        Some(ServerMessage::Rejected(RejectReason::Full))
    );
    server.stop().await;
}

#[tokio::test]
async fn garbage_gets_a_player_disconnected() {
    let server = TestServer::dev().await;
    let mut player = Player::connect(&server).await;
    player.udp.client().send(vec![0xFF, 1, 2, 3]);
    assert!(player.wait_closed().await);
    server.stop().await;
}

#[tokio::test]
async fn stopping_the_server_disconnects_players() {
    let server = TestServer::dev().await;
    let mut player = Player::connect(&server).await;
    player.join().await;
    server.stop().await;
    assert!(player.wait_closed().await);
}
