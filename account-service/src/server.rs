//! The account service's network loop: clients connect over the transport
//! and send [`AccountRequest`]s. Slow account work (Argon2 and the
//! database) runs on Tokio's blocking pool, a few jobs at a time, so it
//! never holds up the loop.

use std::collections::BTreeSet;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Semaphore, mpsc};
use tokio::time::Instant;
use wyrmwire_protocol::{AccountReply, AccountRequest, decode, encode};
use wyrmwire_transport::{Config as TransportConfig, Keypair, PublicKey, ServerEvent, UdpServer};

use crate::accounts::Accounts;
use crate::clock::Clock;
use crate::sessions::{ClientId, Effect, Job, Outcome, Sessions};
use crate::store::{AccountStore, StoreError};
use crate::tickets::TicketIssuer;

/// How long each turn of the network loop waits for packets.
const TURN: Duration = Duration::from_millis(5);

/// How long a connection that logged in elsewhere stays open, so its
/// notice arrives.
const CLOSE_AFTER: Duration = Duration::from_secs(1);

/// A running account service.
pub struct AccountServer<S, C> {
    udp: UdpServer,
    public_key: PublicKey,
    accounts: Arc<Accounts<S, C>>,
    sessions: Sessions,
    /// Limits how many jobs run at once, since each Argon2 check takes a
    /// core and its memory.
    job_slots: Arc<Semaphore>,
    finished_tx: mpsc::UnboundedSender<(ClientId, Outcome)>,
    finished_rx: mpsc::UnboundedReceiver<(ClientId, Outcome)>,
    /// Clients with an open connection.
    connected: BTreeSet<ClientId>,
    /// Connections to close once their last message has gone out.
    closing: Vec<(ClientId, Instant)>,
}

impl<S, C> AccountServer<S, C>
where
    S: AccountStore + 'static,
    C: Clock + 'static,
{
    /// Listens on `bind`, with `noise_keys` for connections and `issuer`
    /// for tickets.
    pub async fn start(
        bind: SocketAddr,
        noise_keys: Keypair,
        issuer: TicketIssuer,
        accounts: Accounts<S, C>,
    ) -> std::io::Result<Self> {
        let public_key = noise_keys.public;
        let udp = UdpServer::bind(bind, noise_keys, TransportConfig::default()).await?;
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let (finished_tx, finished_rx) = mpsc::unbounded_channel();
        Ok(Self {
            udp,
            public_key,
            accounts: Arc::new(accounts),
            sessions: Sessions::new(issuer),
            job_slots: Arc::new(Semaphore::new(cores)),
            finished_tx,
            finished_rx,
            connected: BTreeSet::new(),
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

    /// Runs until `shutdown` finishes, then disconnects everyone.
    pub async fn run(mut self, shutdown: impl Future<Output = ()>) -> std::io::Result<()> {
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                result = self.udp.tick(TURN) => result?,
            }
            self.handle_events();
            self.handle_messages();
            self.handle_finished();
            self.close_due();
        }
        for client in std::mem::take(&mut self.connected) {
            self.udp.server().disconnect(client);
        }
        self.udp.tick(Duration::ZERO).await
    }

    fn handle_events(&mut self) {
        while let Some(event) = self.udp.server().next_event() {
            match event {
                ServerEvent::Connected { client, key, addr } => {
                    println!("{client:?} connected from {addr}");
                    self.sessions.connected(client, key.0);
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
        self.sessions.disconnected(client);
        self.connected.remove(&client);
        self.closing.retain(|&(c, _)| c != client);
    }

    fn handle_messages(&mut self) {
        let clients: Vec<ClientId> = self.connected.iter().copied().collect();
        for client in clients {
            while let Some(bytes) = self.udp.server().receive_message(client) {
                match decode::<AccountRequest>(&bytes) {
                    Ok(request) => {
                        let now = self.accounts.clock().now();
                        let effects = self.sessions.request(client, request, now);
                        self.apply(effects);
                    }
                    Err(err) => {
                        println!("{client:?} sent a bad message ({err}); disconnecting");
                        self.udp.server().disconnect(client);
                        self.forget(client);
                        break;
                    }
                }
            }
        }
    }

    fn handle_finished(&mut self) {
        while let Ok((client, outcome)) = self.finished_rx.try_recv() {
            let now = self.accounts.clock().now();
            let effects = self.sessions.finished(client, outcome, now);
            self.apply(effects);
        }
    }

    fn apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Send(client, reply) => self.send(client, &reply),
                Effect::Run(client, job) => self.run_job(client, job),
                Effect::Close(client) => {
                    println!("{client:?} logged in elsewhere; closing");
                    self.closing.push((client, Instant::now() + CLOSE_AFTER));
                }
            }
        }
    }

    /// Runs a job on the blocking pool once a slot is free, and passes its
    /// outcome back to the loop.
    fn run_job(&self, client: ClientId, job: Job) {
        let accounts = Arc::clone(&self.accounts);
        let slots = Arc::clone(&self.job_slots);
        let finished = self.finished_tx.clone();
        let runtime = tokio::runtime::Handle::current();
        tokio::spawn(async move {
            let Ok(_slot) = slots.acquire_owned().await else {
                return;
            };
            let failed = job.failed();
            let outcome =
                tokio::task::spawn_blocking(move || runtime.block_on(run(&accounts, job)))
                    .await
                    .unwrap_or(failed);
            // The loop may have stopped; then nobody needs the outcome.
            let _ = finished.send((client, outcome));
        });
    }

    fn close_due(&mut self) {
        let now = Instant::now();
        let due: Vec<ClientId> = self
            .closing
            .iter()
            .filter(|(_, at)| *at <= now)
            .map(|&(client, _)| client)
            .collect();
        for client in due {
            self.udp.server().disconnect(client);
            self.forget(client);
        }
    }

    fn send(&mut self, client: ClientId, reply: &AccountReply) {
        self.udp.server().send(client, encode(reply));
    }
}

/// Does a job's account work.
async fn run<S: AccountStore, C: Clock>(accounts: &Accounts<S, C>, job: Job) -> Outcome {
    match job {
        Job::SignUp {
            username,
            password,
            key,
        } => Outcome::SignedUp(accounts.sign_up(&username, &password, key).await),
        Job::LogIn {
            username,
            password,
            key,
        } => Outcome::LoggedIn(accounts.log_in(&username, &password, key).await),
        Job::Recover {
            username,
            code,
            new_password,
            key,
        } => Outcome::Recovered(accounts.recover(&username, &code, &new_password, key).await),
        Job::NewCodes(id) => Outcome::NewCodes(accounts.regenerate_codes(id).await),
    }
}

impl Job {
    /// The outcome if the job panicked.
    fn failed(&self) -> Outcome {
        let err = || StoreError::Backend("the account job failed".into());
        match self {
            Job::SignUp { .. } => Outcome::SignedUp(Err(err().into())),
            Job::LogIn { .. } => Outcome::LoggedIn(Err(err().into())),
            Job::Recover { .. } => Outcome::Recovered(Err(err().into())),
            Job::NewCodes(_) => Outcome::NewCodes(Err(err())),
        }
    }
}
