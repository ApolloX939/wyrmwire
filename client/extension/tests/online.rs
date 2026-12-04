//! The client's connection core and driver against the real account
//! service and world server, all in-process on localhost (accounts in
//! memory).

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;
use wyrmwire_account_service::accounts::Accounts;
use wyrmwire_account_service::clock::SystemClock;
use wyrmwire_account_service::hash::Hasher;
use wyrmwire_account_service::server::AccountServer;
use wyrmwire_account_service::store::InMemoryStore;
use wyrmwire_account_service::tickets::TicketIssuer;
use wyrmwire_client::connection::{AccountClosed, Connection, Event, Left};
use wyrmwire_client::driver::Driver;
use wyrmwire_protocol::{CloseReason, Tile, WireCommand};
use wyrmwire_transport::noise::to_hex;
use wyrmwire_transport::{Keypair, PublicKey};
use wyrmwire_world_server::config::Config;
use wyrmwire_world_server::server::WorldServer;

const WAIT: Duration = Duration::from_secs(5);

/// A service running in the background until stopped.
struct Running {
    addr: SocketAddr,
    key: PublicKey,
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl Running {
    async fn stop(self) {
        let _ = self.stop.send(());
        self.task.await.unwrap();
    }
}

/// Starts the account service and a world server that trusts it.
async fn services() -> (Running, Running) {
    let issuer = TicketIssuer::new(Keypair::generate().private_key());
    let signing_key = to_hex(&issuer.public_key().to_bytes());
    let accounts = Accounts::new(
        InMemoryStore::default(),
        SystemClock,
        Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1),
    );
    let bind = "127.0.0.1:0".parse().unwrap();
    let service = AccountServer::start(bind, Keypair::generate(), issuer, accounts)
        .await
        .unwrap();
    let account = spawn(
        service.local_addr().unwrap(),
        service.public_key(),
        |stop| async move { service.run(stop).await.unwrap() },
    );

    let text = format!(
        "bind = \"127.0.0.1:0\"\nsim_threads = 1\naccount_service_key = \"{signing_key}\"\n[world]\nseed = 9\nmap_width = 64\nmap_height = 64\n"
    );
    let config = Config::from_toml(&text).unwrap();
    let server = WorldServer::start(&config, Keypair::generate())
        .await
        .unwrap();
    let world = spawn(
        server.local_addr().unwrap(),
        server.public_key(),
        |stop| async move { server.run(stop).await.unwrap() },
    );
    (account, world)
}

/// The future that tells a service to stop.
type Stop = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Runs a service until stopped; `run` gets the future that says when.
fn spawn<Fut>(addr: SocketAddr, key: PublicKey, run: impl FnOnce(Stop) -> Fut) -> Running
where
    Fut: Future<Output = ()> + Send + 'static,
{
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(run(Box::pin(async {
        let _ = stopped.await;
    })));
    Running {
        addr,
        key,
        stop,
        task,
    }
}

/// A client: its driver, polled like a game's frames.
struct Game {
    driver: Driver,
}

impl Game {
    fn new(account: &Running) -> Self {
        let connection = Connection::new(Keypair::generate(), account.addr, account.key);
        Self {
            driver: Driver::new(connection).unwrap(),
        }
    }

    /// Polls frames until an event arrives.
    async fn event(&mut self) -> Event {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            self.driver.poll().unwrap();
            if let Some(event) = self.driver.connection().next_event() {
                return event;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no event");
    }

    /// Polls frames for `time`.
    async fn frames(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.driver.poll().unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn sign_up(&mut self, username: &str) {
        self.driver.connection().sign_up(username, "dragon fire");
        let event = self.event().await;
        assert!(matches!(event, Event::SignedUp { .. }), "{event:?}");
    }

    async fn join(&mut self, world: &Running) {
        self.driver.connection().join(world.addr, world.key);
        assert_eq!(self.event().await, Event::Joined);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_up_join_and_play() {
    let (account, world) = services().await;
    let mut game = Game::new(&account);
    game.sign_up("Apollo").await;
    game.join(&world).await;

    let state = game.driver.connection().world().unwrap();
    assert_eq!((state.map().width(), state.map().height()), (64, 64));
    let start_tick = state.tick();
    let colonist = state.colonists()[0].id.0;

    game.driver.connection().send_command(WireCommand::MoveTo {
        colonist,
        target: Tile { x: 60, y: 60 },
    });
    game.frames(Duration::from_millis(500)).await;
    let state = game.driver.connection().world().unwrap();
    assert!(state.tick() > start_tick);
    let walker = state
        .colonists()
        .iter()
        .find(|c| c.id.0 == colonist)
        .unwrap();
    assert!(!walker.path.is_empty() || walker.searching, "{walker:?}");

    world.stop().await;
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn logging_in_on_another_device_moves_the_player() {
    let (account, world) = services().await;
    let mut laptop = Game::new(&account);
    laptop.sign_up("Apollo").await;
    laptop.join(&world).await;

    let mut desktop = Game::new(&account);
    desktop.driver.connection().log_in("apollo", "dragon fire");
    assert_eq!(
        desktop.event().await,
        Event::LoggedIn {
            username: "Apollo".to_owned()
        }
    );
    assert_eq!(
        laptop.event().await,
        Event::AccountClosed(AccountClosed::LoggedInElsewhere)
    );
    desktop.join(&world).await;
    assert_eq!(
        laptop.event().await,
        Event::Left(Left::Closed(CloseReason::JoinedElsewhere))
    );

    world.stop().await;
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_password_is_refused() {
    let (account, world) = services().await;
    let mut game = Game::new(&account);
    game.sign_up("Apollo").await;
    let mut other = Game::new(&account);
    other.driver.connection().log_in("Apollo", "wrong secret");
    assert_eq!(
        other.event().await,
        Event::Refused(wyrmwire_protocol::AccountRefusal::WrongCredentials)
    );
    world.stop().await;
    account.stop().await;
}
