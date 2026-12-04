//! The whole login: a player signs up with the account service, gets a
//! ticket for a world, and joins it. Both run in-process on localhost, with
//! accounts in memory.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;
use wyrmwire_account_service::accounts::Accounts;
use wyrmwire_account_service::clock::SystemClock;
use wyrmwire_account_service::hash::Hasher;
use wyrmwire_account_service::server::AccountServer;
use wyrmwire_account_service::store::InMemoryStore;
use wyrmwire_account_service::tickets::TicketIssuer;
use wyrmwire_protocol::{
    AccountReply, AccountRequest, ClientMessage, CloseReason, Hello, PROTOCOL_VERSION,
    ServerMessage, decode, encode,
};
use wyrmwire_transport::noise::to_hex;
use wyrmwire_transport::{Config as TransportConfig, Keypair, PublicKey, UdpClient};
use wyrmwire_world_server::config::Config;
use wyrmwire_world_server::server::WorldServer;

const WAIT: Duration = Duration::from_secs(5);

/// Something running in the background until stopped.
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

/// Starts the account service; returns it and its ticket-signing key.
async fn account_service() -> (Running, String) {
    let issuer = TicketIssuer::new(rand_secret());
    let signing_key = to_hex(&issuer.public_key().to_bytes());
    let accounts = Accounts::new(
        InMemoryStore::default(),
        SystemClock,
        Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1),
    );
    let bind = "127.0.0.1:0".parse().unwrap();
    let server = AccountServer::start(bind, Keypair::generate(), issuer, accounts)
        .await
        .unwrap();
    let (addr, key) = (server.local_addr().unwrap(), server.public_key());
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(async move {
        server
            .run(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let running = Running {
        addr,
        key,
        stop,
        task,
    };
    (running, signing_key)
}

/// Starts a world server that checks tickets signed with `signing_key`.
async fn world_server(signing_key: &str) -> Running {
    let text = format!(
        "bind = \"127.0.0.1:0\"\nsim_threads = 1\naccount_service_key = \"{signing_key}\"\n[world]\nseed = 9\nmap_width = 64\nmap_height = 64\n"
    );
    let config = Config::from_toml(&text).unwrap();
    let server = WorldServer::start(&config, Keypair::generate())
        .await
        .unwrap();
    let (addr, key) = (server.local_addr().unwrap(), server.public_key());
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(async move {
        server
            .run(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    Running {
        addr,
        key,
        stop,
        task,
    }
}

fn rand_secret() -> [u8; 32] {
    Keypair::generate().private_key()
}

/// One device: its account key, and a connection to each service.
struct Device {
    keys: Keypair,
    accounts: UdpClient,
    world: Option<UdpClient>,
}

impl Device {
    async fn new(service: &Running) -> Self {
        let keys = Keypair::generate();
        let accounts = connect(service, &keys).await;
        Self {
            keys,
            accounts,
            world: None,
        }
    }

    async fn ask(&mut self, request: &AccountRequest) -> AccountReply {
        self.accounts.client().send(encode(request));
        next(&mut self.accounts).await.expect("a reply")
    }

    async fn ticket(&mut self, world: &Running) -> Vec<u8> {
        let request = AccountRequest::Ticket {
            world_key: world.key.0,
        };
        match self.ask(&request).await {
            AccountReply::Ticket(ticket) => ticket,
            other => panic!("expected a ticket, got {other:?}"),
        }
    }

    /// Connects to the world with the account's key and says hello.
    async fn join(&mut self, world: &Running, ticket: Vec<u8>) -> ServerMessage {
        let mut udp = connect(world, &self.keys).await;
        let hello = ClientMessage::Hello(Hello {
            protocol_version: PROTOCOL_VERSION,
            ticket,
        });
        udp.client().send(encode(&hello));
        let answer = next(&mut udp).await.expect("an answer");
        self.world = Some(udp);
        answer
    }
}

async fn connect(to: &Running, keys: &Keypair) -> UdpClient {
    UdpClient::connect(to.addr, keys.clone(), to.key, TransportConfig::default())
        .await
        .unwrap()
}

/// The next message on a connection, or `None` after `WAIT`.
async fn next<T: serde::de::DeserializeOwned>(udp: &mut UdpClient) -> Option<T> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if let Some(bytes) = udp.client().receive_message() {
            return Some(decode(&bytes).unwrap());
        }
        udp.tick(Duration::from_millis(5)).await.unwrap();
    }
    None
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_up_get_a_ticket_and_join_a_world() {
    let (service, signing_key) = account_service().await;
    let world = world_server(&signing_key).await;

    let mut device = Device::new(&service).await;
    let reply = device
        .ask(&AccountRequest::SignUp {
            protocol_version: PROTOCOL_VERSION,
            username: "Apollo".to_owned(),
            password: "dragon fire".to_owned(),
        })
        .await;
    assert!(matches!(reply, AccountReply::SignedUp { .. }), "{reply:?}");
    let ticket = device.ticket(&world).await;
    let answer = device.join(&world, ticket).await;
    assert!(matches!(answer, ServerMessage::Welcome(_)), "{answer:?}");

    world.stop().await;
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn logging_in_on_another_device_moves_the_player_there() {
    let (service, signing_key) = account_service().await;
    let world = world_server(&signing_key).await;

    let mut laptop = Device::new(&service).await;
    laptop
        .ask(&AccountRequest::SignUp {
            protocol_version: PROTOCOL_VERSION,
            username: "Apollo".to_owned(),
            password: "dragon fire".to_owned(),
        })
        .await;
    let ticket = laptop.ticket(&world).await;
    laptop.join(&world, ticket).await;

    let mut desktop = Device::new(&service).await;
    let reply = desktop
        .ask(&AccountRequest::LogIn {
            protocol_version: PROTOCOL_VERSION,
            username: "apollo".to_owned(),
            password: "dragon fire".to_owned(),
        })
        .await;
    assert!(matches!(reply, AccountReply::LoggedIn { .. }), "{reply:?}");
    assert_eq!(
        next::<AccountReply>(&mut laptop.accounts).await,
        Some(AccountReply::LoggedInElsewhere)
    );

    let ticket = desktop.ticket(&world).await;
    let answer = desktop.join(&world, ticket).await;
    assert!(matches!(answer, ServerMessage::Welcome(_)), "{answer:?}");

    // The laptop's world connection is closed in favor of the desktop's.
    let laptop_world = laptop.world.as_mut().unwrap();
    let mut notice = None;
    while let Some(message) = next::<ServerMessage>(laptop_world).await {
        if !matches!(
            message,
            ServerMessage::TickUpdate(_) | ServerMessage::MapSnapshot(_)
        ) {
            notice = Some(message);
            break;
        }
    }
    assert_eq!(
        notice,
        Some(ServerMessage::Closing(CloseReason::JoinedElsewhere))
    );

    world.stop().await;
    service.stop().await;
}
