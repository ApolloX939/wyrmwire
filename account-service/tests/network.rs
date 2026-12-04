//! The account service running in-process, with clients connecting over
//! UDP on localhost. Accounts are kept in memory.

use std::net::SocketAddr;
use std::time::Duration;

use ed25519_dalek::VerifyingKey;
use tokio::sync::oneshot;
use tokio::time::Instant;
use wyrmwire_account_service::accounts::Accounts;
use wyrmwire_account_service::clock::SystemClock;
use wyrmwire_account_service::hash::Hasher;
use wyrmwire_account_service::server::AccountServer;
use wyrmwire_account_service::store::InMemoryStore;
use wyrmwire_account_service::tickets::TicketIssuer;
use wyrmwire_protocol::{
    AccountRefusal, AccountReply, AccountRequest, PROTOCOL_VERSION, TicketError, check_ticket,
    decode, encode,
};
use wyrmwire_transport::{ClientState, Config as TransportConfig, Keypair, PublicKey, UdpClient};

const WAIT: Duration = Duration::from_secs(5);
const WORLD: [u8; 32] = [7; 32];

/// A running service; stops when told to.
struct TestService {
    addr: SocketAddr,
    key: PublicKey,
    ticket_key: VerifyingKey,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl TestService {
    async fn start() -> Self {
        let issuer = TicketIssuer::new([3; 32]);
        let ticket_key = issuer.public_key();
        let accounts = Accounts::new(
            InMemoryStore::default(),
            SystemClock,
            Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1),
        );
        let bind = "127.0.0.1:0".parse().unwrap();
        let server = AccountServer::start(bind, Keypair::generate(), issuer, accounts)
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
            ticket_key,
            stop: Some(stop),
            task: Some(task),
        }
    }

    async fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.task.take().unwrap().await.unwrap();
    }
}

/// A client of the account service.
struct Player {
    udp: UdpClient,
    keys: Keypair,
}

impl Player {
    async fn connect(service: &TestService) -> Self {
        let keys = Keypair::generate();
        let udp = UdpClient::connect(
            service.addr,
            keys.clone(),
            service.key,
            TransportConfig::default(),
        )
        .await
        .unwrap();
        Self { udp, keys }
    }

    fn send(&mut self, request: &AccountRequest) {
        self.udp.client().send(encode(request));
    }

    /// The next message from the service, or `None` after `WAIT`.
    async fn next(&mut self) -> Option<AccountReply> {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if let Some(bytes) = self.udp.client().receive_message() {
                return Some(decode(&bytes).unwrap());
            }
            self.udp.tick(Duration::from_millis(5)).await.unwrap();
        }
        None
    }

    async fn call(&mut self, request: &AccountRequest) -> AccountReply {
        self.send(request);
        self.next().await.expect("a reply")
    }

    async fn sign_up(&mut self, username: &str, password: &str) -> AccountReply {
        self.call(&AccountRequest::SignUp {
            protocol_version: PROTOCOL_VERSION,
            username: username.to_owned(),
            password: password.to_owned(),
        })
        .await
    }

    async fn log_in(&mut self, username: &str, password: &str) -> AccountReply {
        self.call(&AccountRequest::LogIn {
            protocol_version: PROTOCOL_VERSION,
            username: username.to_owned(),
            password: password.to_owned(),
        })
        .await
    }

    async fn ticket(&mut self) -> Vec<u8> {
        match self
            .call(&AccountRequest::Ticket { world_key: WORLD })
            .await
        {
            AccountReply::Ticket(ticket) => ticket,
            other => panic!("expected a ticket, got {other:?}"),
        }
    }

    /// Waits until the connection has closed.
    async fn closed(&mut self) -> bool {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if matches!(self.udp.client().state(), ClientState::Disconnected(_)) {
                return true;
            }
            self.udp.tick(Duration::from_millis(5)).await.unwrap();
        }
        false
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_up_and_get_a_ticket_for_a_world() {
    let service = TestService::start().await;
    let mut player = Player::connect(&service).await;
    let reply = player.sign_up("Apollo", "dragon fire").await;
    let AccountReply::SignedUp {
        account_id,
        username,
        recovery_codes,
    } = reply
    else {
        panic!("expected SignedUp, got {reply:?}");
    };
    assert_eq!(username, "Apollo");
    assert_eq!(recovery_codes.len(), 10);

    let ticket = player.ticket().await;
    let body = check_ticket(
        &ticket,
        &service.ticket_key,
        &WORLD,
        &player.keys.public.0,
        now(),
    )
    .unwrap();
    assert_eq!(body.account_id, account_id);
    assert_eq!(body.username, "Apollo");
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn logging_in_from_another_device_moves_the_account_there() {
    let service = TestService::start().await;
    let mut first = Player::connect(&service).await;
    first.sign_up("Apollo", "dragon fire").await;

    let mut second = Player::connect(&service).await;
    let reply = second.log_in("apollo", "dragon fire").await;
    assert!(
        matches!(&reply, AccountReply::LoggedIn { username, .. } if username == "Apollo"),
        "{reply:?}"
    );
    assert_eq!(first.next().await, Some(AccountReply::LoggedInElsewhere));
    assert!(first.closed().await);

    // Tickets now carry the second device's key, not the first's.
    let ticket = second.ticket().await;
    let check =
        |key: &Keypair| check_ticket(&ticket, &service.ticket_key, &WORLD, &key.public.0, now());
    assert!(check(&second.keys).is_ok());
    assert_eq!(check(&first.keys), Err(TicketError::WrongKey));
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_passwords_and_early_requests_are_refused() {
    let service = TestService::start().await;
    let mut player = Player::connect(&service).await;
    assert_eq!(
        player
            .call(&AccountRequest::Ticket { world_key: WORLD })
            .await,
        AccountReply::Refused(AccountRefusal::NotLoggedIn)
    );
    player.sign_up("Apollo", "dragon fire").await;

    let mut other = Player::connect(&service).await;
    assert_eq!(
        other.log_in("Apollo", "wrong secret").await,
        AccountReply::Refused(AccountRefusal::WrongCredentials)
    );
    assert_eq!(
        other.sign_up("APOLLO", "dragon fire").await,
        AccountReply::Refused(AccountRefusal::UsernameTaken)
    );
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_sent_together_are_answered_in_order() {
    let service = TestService::start().await;
    let mut player = Player::connect(&service).await;
    player.send(&AccountRequest::SignUp {
        protocol_version: PROTOCOL_VERSION,
        username: "Apollo".to_owned(),
        password: "dragon fire".to_owned(),
    });
    player.send(&AccountRequest::NewRecoveryCodes);
    player.send(&AccountRequest::Ticket { world_key: WORLD });
    assert!(matches!(
        player.next().await,
        Some(AccountReply::SignedUp { .. })
    ));
    assert!(matches!(
        player.next().await,
        Some(AccountReply::RecoveryCodes(codes)) if codes.len() == 10
    ));
    assert!(matches!(player.next().await, Some(AccountReply::Ticket(_))));
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_sending_garbage_is_disconnected() {
    let service = TestService::start().await;
    let mut player = Player::connect(&service).await;
    player.udp.client().send(vec![0, 255, 255, 255]);
    assert!(player.closed().await);
    service.stop().await;
}
