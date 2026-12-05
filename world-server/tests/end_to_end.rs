//! A world server running in-process, with players connecting over UDP on
//! localhost.

use std::time::Duration;

use ed25519_dalek::{Signer, SigningKey};
use tokio::sync::oneshot;
use tokio::time::Instant;
use wyrmwire_protocol::ticket::TICKET_LIFETIME_SECS;
use wyrmwire_protocol::{
    ClientMessage, CloseReason, Hello, MapSnapshot, PROTOCOL_VERSION, RejectReason, ServerMessage,
    TickUpdate, TicketBody, Tile, WireCommand, WireTool, decode, encode, ticket_bytes,
};
use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map::{TileMap, TilePos};
use wyrmwire_sim::map_sim::ColonistView;
use wyrmwire_sim::terrain::TerrainId;
use wyrmwire_sim::work::Mark;
use wyrmwire_transport::{ClientState, Config as TransportConfig, Keypair, PublicKey, UdpClient};
use wyrmwire_world_server::config::Config;
use wyrmwire_world_server::server::WorldServer;

const WAIT: Duration = Duration::from_secs(5);

/// Stands in for the account service's ticket-signing key.
fn account_service() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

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

    /// A server that checks tickets from [`account_service`].
    async fn checked() -> Self {
        let key = account_service().verifying_key().to_bytes();
        let hex = wyrmwire_transport::noise::to_hex(&key);
        Self::start(&format!("account_service_key = \"{hex}\"")).await
    }

    async fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.task.take().unwrap().await.unwrap();
    }
}

/// A player, with its own copy of the map built from what it's sent.
struct Player {
    udp: UdpClient,
    keys: Keypair,
    map: Option<TileMap>,
    colonists: Vec<ColonistView>,
    last_tick: Option<u64>,
    updates: Vec<TickUpdate>,
}

impl Player {
    async fn connect(server: &TestServer) -> Self {
        let keys = Keypair::generate();
        let udp = UdpClient::connect(
            server.addr,
            keys.clone(),
            server.key,
            TransportConfig::default(),
        )
        .await
        .unwrap();
        Self {
            udp,
            keys,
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
        self.hello_with(Vec::new());
    }

    fn hello_with(&mut self, ticket: Vec<u8>) {
        self.send(&ClientMessage::Hello(Hello {
            protocol_version: PROTOCOL_VERSION,
            ticket,
        }));
    }

    /// A ticket from [`account_service`] for `account` on this connection,
    /// to join the world server with key `world`.
    fn ticket(&self, account: i64, world: PublicKey) -> Vec<u8> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let body = TicketBody {
            account_id: account,
            username: format!("player{account}"),
            client_key: self.keys.public.0,
            world_key: world.0,
            issued_at: now,
            expires_at: now + TICKET_LIFETIME_SECS,
        };
        ticket_bytes(&body, |bytes| account_service().sign(bytes).to_bytes())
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

    /// Joins with the dev setting: Hello, then Welcome and a snapshot.
    async fn join(&mut self) -> MapSnapshot {
        self.join_with(Vec::new()).await
    }

    /// Joins with a ticket.
    async fn join_with(&mut self, ticket: Vec<u8>) -> MapSnapshot {
        self.hello_with(ticket);
        let Some(ServerMessage::Welcome(welcome)) = self.next().await else {
            panic!("no welcome");
        };
        let Some(ServerMessage::MapSnapshot(snapshot)) = self.next().await else {
            panic!("no snapshot");
        };
        assert_eq!(snapshot.tick, welcome.tick);
        self.map = Some(TileMap::from_snapshot(&snapshot, &Defs::builtin()).unwrap());
        self.colonists = snapshot
            .colonists
            .iter()
            .cloned()
            .map(|c| ColonistView::try_from(c).unwrap())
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
        let defs = Defs::builtin();
        for chunk in &update.chunks {
            self.map
                .as_mut()
                .unwrap()
                .apply_chunk(chunk, &defs)
                .unwrap();
        }
        for full in &update.colonists {
            let view = ColonistView::try_from(full.clone()).unwrap();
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
async fn marks_zones_and_priorities_reach_every_player() {
    let server = TestServer::dev().await;
    let mut first = Player::connect(&server).await;
    first.join().await;
    let mut second = Player::connect(&server).await;
    second.join().await;

    let defs = Defs::builtin();
    let tree = defs.plants.id_of("tree");
    let grass = defs.terrain.id_of("grass").unwrap();
    let map = first.map.as_ref().unwrap();
    let tiles = || (0..64).flat_map(|y| (0..64).map(move |x| TilePos::new(x, y)));
    let pos = tiles()
        .find(|&pos| map.plant(pos) == tree)
        .expect("a tree on the dev map");
    let open = tiles()
        .find(|&pos| map.terrain(pos) == Some(grass) && map.plant(pos).is_none())
        .expect("open grass on the dev map");
    first.command(WireCommand::Zone {
        from: open.into(),
        to: open.into(),
        add: true,
    });
    first.command(WireCommand::Mark {
        from: pos.into(),
        to: pos.into(),
        tool: WireTool::Chop,
    });
    first.command(WireCommand::SetPriority {
        colonist: 0,
        work: 2,
        priority: 0,
    });
    for _ in 0..10 {
        first.follow(Duration::from_millis(50)).await;
        second.follow(Duration::from_millis(50)).await;
    }
    for player in [&first, &second] {
        // Chopping takes longer than this, so the mark is still there.
        assert_eq!(player.map.as_ref().unwrap().mark(pos), Some(Mark::Chop));
        assert!(player.map.as_ref().unwrap().zoned(open));
        assert_eq!(player.colonists[0].priorities[2], 0);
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
async fn a_player_with_a_ticket_joins() {
    let server = TestServer::checked().await;
    let mut player = Player::connect(&server).await;
    let ticket = player.ticket(5, server.key);
    player.join_with(ticket).await;
    player.follow(Duration::from_millis(200)).await;
    assert!(!player.updates.is_empty());
    server.stop().await;
}

#[tokio::test]
async fn players_without_a_good_ticket_are_rejected_and_closed() {
    let server = TestServer::checked().await;
    let mut player = Player::connect(&server).await;
    let other = Player::connect(&server).await;
    let not_ours = other.ticket(5, server.key);
    let other_world = player.ticket(5, PublicKey([1; 32]));
    for (ticket, reason) in [
        (Vec::new(), RejectReason::BadTicket),
        (not_ours, RejectReason::BadTicket),
        (other_world, RejectReason::TicketForAnotherWorld),
    ] {
        player.hello_with(ticket);
        assert_eq!(player.next().await, Some(ServerMessage::Rejected(reason)));
    }
    assert!(player.wait_closed().await);
    server.stop().await;
}

#[tokio::test]
async fn joining_again_closes_the_older_connection() {
    let server = TestServer::checked().await;
    let mut first = Player::connect(&server).await;
    let ticket = first.ticket(5, server.key);
    first.join_with(ticket).await;

    let mut second = Player::connect(&server).await;
    let ticket = second.ticket(5, server.key);
    second.join_with(ticket).await;

    // The first may get a few more tick updates before the notice.
    let mut notice = None;
    while let Some(message) = first.next().await {
        if !matches!(message, ServerMessage::TickUpdate(_)) {
            notice = Some(message);
            break;
        }
    }
    assert_eq!(
        notice,
        Some(ServerMessage::Closing(CloseReason::JoinedElsewhere))
    );
    assert!(first.wait_closed().await);

    // The second took the first's place, so it controls the map.
    let terrain = other_terrain(second.terrain(2, 2));
    second.command(WireCommand::SetTerrain {
        tile: Tile { x: 2, y: 2 },
        terrain,
    });
    second.follow(Duration::from_millis(400)).await;
    assert_eq!(second.terrain(2, 2), TerrainId(terrain));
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
