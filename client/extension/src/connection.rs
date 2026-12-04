//! The client's connections, with no I/O: the account service link (sign
//! up, log in, recover, tickets) and the world server link (join, the
//! map, commands). It takes packets and the time in and hands packets and
//! [`Event`]s out; the Godot node drives it from a UDP socket each frame.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::Duration;

use wyrmwire_protocol::{
    AccountRefusal, AccountReply, AccountRequest, ClientMessage, CloseReason, Hello,
    PROTOCOL_VERSION, RejectReason, ServerMessage, WireCommand, decode, encode,
};
use wyrmwire_sim::terrain::TerrainDefs;
use wyrmwire_transport::{
    Client, ClientState, Config as TransportConfig, DisconnectReason, Keypair, PublicKey,
};

use crate::world_state::WorldState;

/// Something that happened, for the screens to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Signed up and logged in. Show the codes once.
    SignedUp {
        username: String,
        recovery_codes: Vec<String>,
    },
    /// Logged in, by login or recovery.
    LoggedIn { username: String },
    /// The account service refused a sign-up, login, recovery, or new
    /// codes.
    Refused(AccountRefusal),
    /// New recovery codes, replacing the old ones.
    RecoveryCodes(Vec<String>),
    /// The account service connection ended.
    AccountClosed(AccountClosed),
    /// Joined the world: the map is ready.
    Joined,
    /// Not in the world anymore (or never got in), and why.
    Left(Left),
}

/// Why the account service connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountClosed {
    /// Another device logged in to the account.
    LoggedInElsewhere,
    /// Couldn't connect, or the connection dropped.
    Lost(DisconnectReason),
    /// The service sent something this client couldn't use.
    Broken(String),
}

/// Why the client isn't in the world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Left {
    /// The account service wouldn't give a ticket.
    TicketRefused(AccountRefusal),
    /// The world server refused the Hello.
    Rejected(RejectReason),
    /// The world server closed the connection, saying why.
    Closed(CloseReason),
    /// Couldn't connect, or the connection dropped.
    Lost(DisconnectReason),
    /// The server sent something this client couldn't use.
    Broken(String),
}

/// What an account reply answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Account,
    Ticket,
}

struct AccountLink {
    client: Client,
    /// Requests sent and not yet answered, oldest first.
    asked: VecDeque<Asked>,
    username: Option<String>,
}

enum WorldPhase {
    /// Waiting for the account service's ticket.
    Ticket,
    /// Hello sent; waiting for Welcome.
    Hello(Client),
    /// Welcome came; waiting for the snapshot.
    Snapshot(Client),
    Playing(Client, WorldState),
}

struct WorldLink {
    addr: SocketAddr,
    key: PublicKey,
    /// Whether a ticket refused as expired was already fetched again.
    retried: bool,
    phase: WorldPhase,
}

/// The client's connections.
pub struct Connection {
    keys: Keypair,
    account_addr: SocketAddr,
    account_key: PublicKey,
    transport: TransportConfig,
    defs: TerrainDefs,
    account: Option<AccountLink>,
    world: Option<WorldLink>,
    events: VecDeque<Event>,
    /// Packets from links that were dropped, still to go out.
    outbox: Vec<(SocketAddr, Vec<u8>)>,
    now: Duration,
}

impl Connection {
    /// A connection for the device key `keys`, to the account service at
    /// `account_addr` with Noise key `account_key`. Nothing is sent until
    /// a request needs it.
    pub fn new(keys: Keypair, account_addr: SocketAddr, account_key: PublicKey) -> Self {
        Self {
            keys,
            account_addr,
            account_key,
            transport: TransportConfig::default(),
            defs: TerrainDefs::builtin(),
            account: None,
            world: None,
            events: VecDeque::new(),
            outbox: Vec::new(),
            now: Duration::ZERO,
        }
    }

    pub fn sign_up(&mut self, username: &str, password: &str) {
        self.ask(
            AccountRequest::SignUp {
                protocol_version: PROTOCOL_VERSION,
                username: username.to_owned(),
                password: password.to_owned(),
            },
            Asked::Account,
        );
    }

    pub fn log_in(&mut self, username: &str, password: &str) {
        self.ask(
            AccountRequest::LogIn {
                protocol_version: PROTOCOL_VERSION,
                username: username.to_owned(),
                password: password.to_owned(),
            },
            Asked::Account,
        );
    }

    pub fn recover(&mut self, username: &str, code: &str, new_password: &str) {
        self.ask(
            AccountRequest::Recover {
                protocol_version: PROTOCOL_VERSION,
                username: username.to_owned(),
                code: code.to_owned(),
                new_password: new_password.to_owned(),
            },
            Asked::Account,
        );
    }

    pub fn new_recovery_codes(&mut self) {
        self.ask(AccountRequest::NewRecoveryCodes, Asked::Account);
    }

    /// The username logged in as, if any.
    pub fn username(&self) -> Option<&str> {
        self.account.as_ref()?.username.as_deref()
    }

    /// Closes the account service connection, and leaves any world.
    pub fn log_out(&mut self) {
        self.leave();
        if let Some(mut link) = self.account.take() {
            link.client.disconnect();
            self.flush(self.account_addr, &mut link.client);
        }
    }

    /// Joins the world server at `addr` with Noise key `key`: gets a
    /// ticket, connects, and says hello. Leaves any other world first.
    pub fn join(&mut self, addr: SocketAddr, key: PublicKey) {
        self.leave();
        self.world = Some(WorldLink {
            addr,
            key,
            retried: false,
            phase: WorldPhase::Ticket,
        });
        self.ask(AccountRequest::Ticket { world_key: key.0 }, Asked::Ticket);
    }

    /// Leaves the world, telling the server.
    pub fn leave(&mut self) {
        if let Some(world) = self.world.take() {
            self.close_world(world);
        }
    }

    /// The world's map, once joined.
    pub fn world(&self) -> Option<&WorldState> {
        match &self.world.as_ref()?.phase {
            WorldPhase::Playing(_, state) => Some(state),
            _ => None,
        }
    }

    pub fn world_mut(&mut self) -> Option<&mut WorldState> {
        match &mut self.world.as_mut()?.phase {
            WorldPhase::Playing(_, state) => Some(state),
            _ => None,
        }
    }

    /// Sends a command to the world, if joined.
    pub fn send_command(&mut self, command: WireCommand) {
        if let Some(WorldLink {
            phase: WorldPhase::Playing(client, _),
            ..
        }) = &mut self.world
        {
            client.send(encode(&ClientMessage::Command(command)));
        }
    }

    /// Handles a packet from `from`.
    pub fn receive_packet(&mut self, from: SocketAddr, bytes: &[u8], now: Duration) {
        if from == self.account_addr
            && let Some(link) = &mut self.account
        {
            link.client.receive_packet(bytes, now);
        } else if let Some(world) = &mut self.world
            && from == world.addr
            && let Some(client) = world.phase.client_mut()
        {
            client.receive_packet(bytes, now);
        }
    }

    /// Runs timers and handles what arrived.
    pub fn update(&mut self, now: Duration) {
        self.now = now;
        if let Some(link) = self.account.take() {
            self.update_account(link);
        }
        if let Some(world) = self.world.take() {
            self.update_world(world);
        }
    }

    /// Packets to send, with where to.
    pub fn take_packets(&mut self) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut packets = std::mem::take(&mut self.outbox);
        if let Some(link) = &mut self.account {
            let to = self.account_addr;
            packets.extend(link.client.take_packets().into_iter().map(|p| (to, p)));
        }
        if let Some(world) = &mut self.world {
            let to = world.addr;
            if let Some(client) = world.phase.client_mut() {
                packets.extend(client.take_packets().into_iter().map(|p| (to, p)));
            }
        }
        packets
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Sends an account request, connecting first if needed.
    fn ask(&mut self, request: AccountRequest, asked: Asked) {
        let open = self
            .account
            .as_ref()
            .is_some_and(|link| !matches!(link.client.state(), ClientState::Disconnected(_)));
        if !open {
            self.account = Some(AccountLink {
                client: Client::new(
                    self.keys.clone(),
                    self.account_key,
                    self.transport.clone(),
                    self.now,
                ),
                asked: VecDeque::new(),
                username: None,
            });
        }
        let link = self.account.as_mut().expect("just opened");
        link.client.send(encode(&request));
        link.asked.push_back(asked);
    }

    fn update_account(&mut self, mut link: AccountLink) {
        link.client.update(self.now);
        while let Some(bytes) = link.client.receive_message() {
            let reply = match decode::<AccountReply>(&bytes) {
                Ok(reply) => reply,
                Err(err) => {
                    return self.close_account(link, AccountClosed::Broken(err.to_string()));
                }
            };
            if reply == AccountReply::LoggedInElsewhere {
                return self.close_account(link, AccountClosed::LoggedInElsewhere);
            }
            let Some(asked) = link.asked.pop_front() else {
                return self.close_account(link, AccountClosed::Broken(format!("{reply:?}")));
            };
            match (asked, reply) {
                (
                    Asked::Account,
                    AccountReply::SignedUp {
                        username,
                        recovery_codes,
                        ..
                    },
                ) => {
                    link.username = Some(username.clone());
                    self.events.push_back(Event::SignedUp {
                        username,
                        recovery_codes,
                    });
                }
                (Asked::Account, AccountReply::LoggedIn { username, .. }) => {
                    link.username = Some(username.clone());
                    self.events.push_back(Event::LoggedIn { username });
                }
                (Asked::Account, AccountReply::RecoveryCodes(codes)) => {
                    self.events.push_back(Event::RecoveryCodes(codes));
                }
                (Asked::Account, AccountReply::Refused(why)) => {
                    self.events.push_back(Event::Refused(why));
                }
                (Asked::Ticket, AccountReply::Ticket(ticket)) => self.ticket_came(ticket),
                (Asked::Ticket, AccountReply::Refused(why)) => {
                    if self.awaiting_ticket() {
                        self.world = None;
                        self.events.push_back(Event::Left(Left::TicketRefused(why)));
                    }
                }
                (_, reply) => {
                    return self.close_account(link, AccountClosed::Broken(format!("{reply:?}")));
                }
            }
        }
        if let ClientState::Disconnected(reason) = link.client.state() {
            let reason = reason.clone();
            return self.close_account(link, AccountClosed::Lost(reason));
        }
        self.account = Some(link);
    }

    /// Ends the account link for `why`. A world still waiting for its
    /// ticket won't get one.
    fn close_account(&mut self, mut link: AccountLink, why: AccountClosed) {
        link.client.disconnect();
        self.flush(self.account_addr, &mut link.client);
        if self.awaiting_ticket() {
            self.world = None;
            let reason = match &why {
                AccountClosed::Lost(reason) => reason.clone(),
                _ => DisconnectReason::ClosedByPeer,
            };
            self.events.push_back(Event::Left(Left::Lost(reason)));
        }
        self.events.push_back(Event::AccountClosed(why));
    }

    fn awaiting_ticket(&self) -> bool {
        matches!(
            self.world,
            Some(WorldLink {
                phase: WorldPhase::Ticket,
                ..
            })
        )
    }

    /// Connects to the world waiting for this ticket and says hello.
    fn ticket_came(&mut self, ticket: Vec<u8>) {
        let Some(world) = self
            .world
            .as_mut()
            .filter(|w| matches!(w.phase, WorldPhase::Ticket))
        else {
            return;
        };
        let mut client = Client::new(
            self.keys.clone(),
            world.key,
            self.transport.clone(),
            self.now,
        );
        let hello = ClientMessage::Hello(Hello {
            protocol_version: PROTOCOL_VERSION,
            ticket,
        });
        client.send(encode(&hello));
        world.phase = WorldPhase::Hello(client);
    }

    fn update_world(&mut self, mut world: WorldLink) {
        if let Some(client) = world.phase.client_mut() {
            client.update(self.now);
        }
        while let Some(bytes) = world.phase.client_mut().and_then(Client::receive_message) {
            let next = match decode::<ServerMessage>(&bytes) {
                Ok(message) => self.world_message(&mut world, message),
                Err(err) => Next::Leave(Left::Broken(err.to_string())),
            };
            match next {
                Next::Stay => {}
                Next::Leave(why) => return self.left(world, why),
                Next::NewTicket => {
                    // Fetch a fresh ticket and connect again.
                    world.retried = true;
                    self.close_world_client(&mut world);
                    let world_key = world.key.0;
                    self.world = Some(world);
                    self.ask(AccountRequest::Ticket { world_key }, Asked::Ticket);
                    return;
                }
            }
        }
        if let Some(client) = world.phase.client_mut()
            && let ClientState::Disconnected(reason) = client.state()
        {
            let reason = reason.clone();
            return self.left(world, Left::Lost(reason));
        }
        self.world = Some(world);
    }

    /// Handles one message from the world server.
    fn world_message(&mut self, world: &mut WorldLink, message: ServerMessage) -> Next {
        let phase = std::mem::replace(&mut world.phase, WorldPhase::Ticket);
        let (phase, next) = match (phase, message) {
            (phase, ServerMessage::Closing(why)) => (phase, Next::Leave(Left::Closed(why))),
            (WorldPhase::Hello(client), ServerMessage::Rejected(why)) => {
                let next = if why == RejectReason::TicketExpired && !world.retried {
                    Next::NewTicket
                } else {
                    Next::Leave(Left::Rejected(why))
                };
                (WorldPhase::Hello(client), next)
            }
            (WorldPhase::Hello(client), ServerMessage::Welcome(_)) => {
                (WorldPhase::Snapshot(client), Next::Stay)
            }
            (WorldPhase::Snapshot(client), ServerMessage::MapSnapshot(snapshot)) => {
                match WorldState::from_snapshot(&snapshot, &self.defs) {
                    Ok(state) => {
                        self.events.push_back(Event::Joined);
                        (WorldPhase::Playing(client, state), Next::Stay)
                    }
                    Err(err) => (
                        WorldPhase::Snapshot(client),
                        Next::Leave(Left::Broken(err.to_string())),
                    ),
                }
            }
            (WorldPhase::Playing(client, mut state), ServerMessage::TickUpdate(update)) => {
                let next = match state.apply(&update, &self.defs) {
                    Ok(()) => Next::Stay,
                    Err(err) => Next::Leave(Left::Broken(err.to_string())),
                };
                (WorldPhase::Playing(client, state), next)
            }
            (phase, message) => (
                phase,
                Next::Leave(Left::Broken(format!("unexpected {message:?}"))),
            ),
        };
        world.phase = phase;
        next
    }

    /// Leaves the world for `why`, telling the server if still connected.
    fn left(&mut self, world: WorldLink, why: Left) {
        self.close_world(world);
        self.events.push_back(Event::Left(why));
    }

    fn close_world(&mut self, mut world: WorldLink) {
        self.close_world_client(&mut world);
    }

    /// Disconnects from the world server, keeping the link's details.
    fn close_world_client(&mut self, world: &mut WorldLink) {
        let addr = world.addr;
        if let Some(client) = world.phase.client_mut() {
            client.disconnect();
            self.flush(addr, client);
        }
        world.phase = WorldPhase::Ticket;
    }

    /// Keeps a closing link's last packets to go out.
    fn flush(&mut self, to: SocketAddr, client: &mut Client) {
        self.outbox
            .extend(client.take_packets().into_iter().map(|p| (to, p)));
    }
}

/// What a world message means for the link.
enum Next {
    Stay,
    Leave(Left),
    /// The ticket expired on the way: fetch another and try again.
    NewTicket,
}

impl WorldPhase {
    fn client_mut(&mut self) -> Option<&mut Client> {
        match self {
            WorldPhase::Ticket => None,
            WorldPhase::Hello(client)
            | WorldPhase::Snapshot(client)
            | WorldPhase::Playing(client, _) => Some(client),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wyrmwire_protocol::{TickUpdate, Welcome};
    use wyrmwire_sim::map_sim::MapSim;
    use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
    use wyrmwire_transport::{ClientId, Server, ServerEvent};

    const STEP: Duration = Duration::from_millis(10);

    fn addr(last: u8) -> SocketAddr {
        SocketAddr::from(([10, 0, 0, last], 9000))
    }

    /// A service the test scripts: an in-memory transport server.
    struct Fake {
        server: Server,
        addr: SocketAddr,
        key: PublicKey,
        clients: Vec<ClientId>,
        /// Client keys, as they connected.
        keys: Vec<PublicKey>,
        gone: Vec<ClientId>,
    }

    impl Fake {
        fn new(last: u8) -> Self {
            let keys = Keypair::generate();
            let key = keys.public;
            Self {
                server: Server::new(keys, TransportConfig::default()),
                addr: addr(last),
                key,
                clients: Vec::new(),
                keys: Vec::new(),
                gone: Vec::new(),
            }
        }

        fn events(&mut self) {
            while let Some(event) = self.server.next_event() {
                match event {
                    ServerEvent::Connected { client, key, .. } => {
                        self.clients.push(client);
                        self.keys.push(key);
                    }
                    ServerEvent::Disconnected { client, .. } => self.gone.push(client),
                }
            }
        }

        /// The last connected client.
        fn client(&self) -> ClientId {
            *self.clients.last().expect("a client connected")
        }

        fn receive<T: serde::de::DeserializeOwned>(&mut self) -> Vec<T> {
            let client = self.client();
            let mut messages = Vec::new();
            while let Some(bytes) = self.server.receive_message(client) {
                messages.push(decode(&bytes).unwrap());
            }
            messages
        }

        fn send<T: serde::Serialize>(&mut self, message: &T) {
            let client = self.client();
            self.server.send(client, encode(message));
        }
    }

    /// The client and both fake services, on a shared clock.
    struct Net {
        conn: Connection,
        keys: Keypair,
        account: Fake,
        world: Fake,
        now: Duration,
    }

    const CLIENT: u8 = 1;

    impl Net {
        fn new() -> Self {
            let account = Fake::new(2);
            let world = Fake::new(3);
            let keys = Keypair::generate();
            Self {
                conn: Connection::new(keys.clone(), account.addr, account.key),
                keys,
                account,
                world,
                now: Duration::ZERO,
            }
        }

        /// Moves time on and delivers packets every way, `rounds` times.
        fn pump(&mut self, rounds: usize) {
            for _ in 0..rounds {
                self.now += STEP;
                self.conn.update(self.now);
                for (to, bytes) in self.conn.take_packets() {
                    for fake in [&mut self.account, &mut self.world] {
                        if to == fake.addr {
                            fake.server.receive_packet(addr(CLIENT), &bytes, self.now);
                        }
                    }
                }
                for fake in [&mut self.account, &mut self.world] {
                    fake.server.update(self.now);
                    for (_, bytes) in fake.server.take_packets() {
                        self.conn.receive_packet(fake.addr, &bytes, self.now);
                    }
                    fake.events();
                }
            }
        }

        fn events(&mut self) -> Vec<Event> {
            std::iter::from_fn(|| self.conn.next_event()).collect()
        }

        /// The account service's side of a login.
        fn logged_in(&mut self) {
            self.conn.log_in("apollo", "dragon fire");
            self.pump(5);
            let asked: Vec<AccountRequest> = self.account.receive();
            assert!(matches!(asked[..], [AccountRequest::LogIn { .. }]));
            self.account.send(&AccountReply::LoggedIn {
                account_id: 5,
                username: "Apollo".to_owned(),
            });
            self.pump(5);
            assert_eq!(
                self.events(),
                [Event::LoggedIn {
                    username: "Apollo".to_owned()
                }]
            );
        }

        /// Asks to join and plays the account service: gives a ticket.
        fn ticket_given(&mut self, ticket: Vec<u8>) {
            let asked: Vec<AccountRequest> = self.account.receive();
            assert_eq!(
                asked,
                [AccountRequest::Ticket {
                    world_key: self.world.key.0
                }]
            );
            self.account.send(&AccountReply::Ticket(ticket));
            self.pump(5);
        }

        /// The world server's side of a join.
        fn welcomed(&mut self, map: &mut MapSim) {
            self.world
                .send(&ServerMessage::Welcome(Welcome { tick: map.tick() }));
            self.world.send(&ServerMessage::MapSnapshot(map.snapshot()));
            map.tick_update();
            self.pump(5);
        }

        fn join(&mut self, map: &mut MapSim) {
            self.logged_in();
            self.conn.join(self.world.addr, self.world.key);
            self.pump(5);
            self.ticket_given(vec![1, 2, 3]);
            let hello: Vec<ClientMessage> = self.world.receive();
            assert!(matches!(hello[..], [ClientMessage::Hello(_)]));
            self.welcomed(map);
            assert_eq!(self.events(), [Event::Joined]);
        }
    }

    fn map() -> MapSim {
        let defs = TerrainDefs::builtin();
        let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
            .unwrap()
            .generate(64, 64, 3)
            .unwrap();
        let mut sim = MapSim::new(map, defs, 3, 0);
        sim.spawn_starting_colonists(3);
        sim
    }

    fn step(map: &mut MapSim) -> TickUpdate {
        map.run(1);
        map.tick_update()
    }

    #[test]
    fn nothing_is_sent_until_asked() {
        let mut net = Net::new();
        net.pump(10);
        assert!(net.account.clients.is_empty());
        assert!(net.events().is_empty());
    }

    #[test]
    fn logging_in_uses_the_device_key() {
        let mut net = Net::new();
        net.logged_in();
        assert_eq!(net.account.keys, [net.keys.public]);
        assert_eq!(net.conn.username(), Some("Apollo"));
    }

    #[test]
    fn sign_up_and_recovery_send_what_they_say() {
        let mut net = Net::new();
        net.conn.sign_up("Apollo", "dragon fire");
        net.pump(5);
        let asked: Vec<AccountRequest> = net.account.receive();
        assert_eq!(
            asked,
            [AccountRequest::SignUp {
                protocol_version: PROTOCOL_VERSION,
                username: "Apollo".to_owned(),
                password: "dragon fire".to_owned(),
            }]
        );
        net.account
            .send(&AccountReply::Refused(AccountRefusal::UsernameTaken));
        net.pump(5);
        assert_eq!(
            net.events(),
            [Event::Refused(AccountRefusal::UsernameTaken)]
        );
        assert_eq!(net.conn.username(), None);

        // The same connection may try again.
        net.conn.recover("Apollo", "BEAR-WAVE-DUNE", "new secret");
        net.pump(5);
        let asked: Vec<AccountRequest> = net.account.receive();
        assert_eq!(
            asked,
            [AccountRequest::Recover {
                protocol_version: PROTOCOL_VERSION,
                username: "Apollo".to_owned(),
                code: "BEAR-WAVE-DUNE".to_owned(),
                new_password: "new secret".to_owned(),
            }]
        );
        assert_eq!(net.account.clients.len(), 1);
    }

    #[test]
    fn sign_up_shows_the_codes_and_new_codes_replace_them() {
        let mut net = Net::new();
        net.conn.sign_up("Apollo", "dragon fire");
        net.pump(5);
        net.account.receive::<AccountRequest>();
        let codes = vec!["AAAA-BBBB-CCCC".to_owned()];
        net.account.send(&AccountReply::SignedUp {
            account_id: 5,
            username: "Apollo".to_owned(),
            recovery_codes: codes.clone(),
        });
        net.pump(5);
        assert_eq!(
            net.events(),
            [Event::SignedUp {
                username: "Apollo".to_owned(),
                recovery_codes: codes,
            }]
        );
        assert_eq!(net.conn.username(), Some("Apollo"));

        net.conn.new_recovery_codes();
        net.pump(5);
        let asked: Vec<AccountRequest> = net.account.receive();
        assert_eq!(asked, [AccountRequest::NewRecoveryCodes]);
        let new = vec!["DDDD-EEEE-FFFF".to_owned()];
        net.account.send(&AccountReply::RecoveryCodes(new.clone()));
        net.pump(5);
        assert_eq!(net.events(), [Event::RecoveryCodes(new)]);
    }

    #[test]
    fn joining_gets_a_ticket_then_says_hello_with_it() {
        let mut net = Net::new();
        let mut map = map();
        net.logged_in();
        net.conn.join(net.world.addr, net.world.key);
        net.pump(5);
        // No world connection until the ticket comes.
        assert!(net.world.clients.is_empty());
        net.ticket_given(vec![1, 2, 3]);
        assert_eq!(net.world.keys, [net.keys.public]);
        let hello: Vec<ClientMessage> = net.world.receive();
        assert_eq!(
            hello,
            [ClientMessage::Hello(Hello {
                protocol_version: PROTOCOL_VERSION,
                ticket: vec![1, 2, 3],
            })]
        );
        assert!(net.conn.world().is_none());
        net.welcomed(&mut map);
        assert_eq!(net.events(), [Event::Joined]);
        assert_eq!(net.conn.world().unwrap().tick(), map.tick());
    }

    #[test]
    fn tick_updates_keep_the_map_and_commands_go_to_the_world() {
        let mut net = Net::new();
        let mut map = map();
        net.join(&mut map);
        for _ in 0..3 {
            let update = step(&mut map);
            net.world.send(&ServerMessage::TickUpdate(update));
        }
        net.pump(5);
        assert_eq!(net.conn.world().unwrap().tick(), map.tick());
        assert_eq!(net.conn.world().unwrap().colonists(), &map.colonists()[..]);

        let command = WireCommand::MoveTo {
            colonist: 0,
            target: wyrmwire_protocol::Tile { x: 1, y: 1 },
        };
        net.conn.send_command(command.clone());
        net.pump(5);
        let sent: Vec<ClientMessage> = net.world.receive();
        assert_eq!(sent, [ClientMessage::Command(command)]);
    }

    #[test]
    fn an_expired_ticket_is_fetched_again_once() {
        let mut net = Net::new();
        net.logged_in();
        net.conn.join(net.world.addr, net.world.key);
        net.pump(5);
        net.ticket_given(vec![1]);
        net.world.receive::<ClientMessage>();
        net.world
            .send(&ServerMessage::Rejected(RejectReason::TicketExpired));
        net.pump(5);
        assert!(net.events().is_empty());
        // A fresh ticket, on a fresh connection.
        net.ticket_given(vec![2]);
        assert_eq!(net.world.clients.len(), 2);
        let hello: Vec<ClientMessage> = net.world.receive();
        assert!(matches!(&hello[..], [ClientMessage::Hello(h)] if h.ticket == [2]));
        // Expired again: give up.
        net.world
            .send(&ServerMessage::Rejected(RejectReason::TicketExpired));
        net.pump(5);
        assert_eq!(
            net.events(),
            [Event::Left(Left::Rejected(RejectReason::TicketExpired))]
        );
    }

    #[test]
    fn refusals_and_closing_say_why_the_player_left() {
        let mut net = Net::new();
        net.logged_in();

        net.conn.join(net.world.addr, net.world.key);
        net.pump(5);
        net.account.receive::<AccountRequest>();
        net.account
            .send(&AccountReply::Refused(AccountRefusal::ServiceError));
        net.pump(5);
        assert_eq!(
            net.events(),
            [Event::Left(Left::TicketRefused(
                AccountRefusal::ServiceError
            ))]
        );

        net.conn.join(net.world.addr, net.world.key);
        net.pump(5);
        net.ticket_given(vec![1]);
        net.world.receive::<ClientMessage>();
        net.world.send(&ServerMessage::Rejected(RejectReason::Full));
        net.pump(5);
        assert_eq!(
            net.events(),
            [Event::Left(Left::Rejected(RejectReason::Full))]
        );

        let mut map = map();
        net.conn.join(net.world.addr, net.world.key);
        net.pump(5);
        net.ticket_given(vec![1]);
        net.world.receive::<ClientMessage>();
        net.welcomed(&mut map);
        assert_eq!(net.events(), [Event::Joined]);
        net.world
            .send(&ServerMessage::Closing(CloseReason::JoinedElsewhere));
        net.pump(5);
        assert_eq!(
            net.events(),
            [Event::Left(Left::Closed(CloseReason::JoinedElsewhere))]
        );
        assert!(net.conn.world().is_none());
    }

    #[test]
    fn an_update_out_of_step_leaves_the_world() {
        let mut net = Net::new();
        let mut map = map();
        net.join(&mut map);
        step(&mut map);
        let skipped = step(&mut map);
        net.world.send(&ServerMessage::TickUpdate(skipped));
        net.pump(5);
        let events = net.events();
        assert!(
            matches!(&events[..], [Event::Left(Left::Broken(_))]),
            "{events:?}"
        );
        assert!(net.conn.world().is_none());
        // The server is told the client left.
        net.pump(5);
        assert_eq!(net.world.gone, net.world.clients);
    }

    #[test]
    fn leaving_and_logging_out_close_the_connections() {
        let mut net = Net::new();
        let mut map = map();
        net.join(&mut map);
        net.conn.leave();
        net.pump(5);
        assert_eq!(net.world.gone.len(), 1);
        assert!(net.conn.world().is_none());
        assert!(net.events().is_empty());

        net.conn.log_out();
        net.pump(5);
        assert_eq!(net.account.gone.len(), 1);
        assert_eq!(net.conn.username(), None);
        assert!(net.events().is_empty());
    }

    #[test]
    fn being_logged_in_elsewhere_is_told() {
        let mut net = Net::new();
        net.logged_in();
        net.account.send(&AccountReply::LoggedInElsewhere);
        net.pump(5);
        assert_eq!(
            net.events(),
            [Event::AccountClosed(AccountClosed::LoggedInElsewhere)]
        );
        assert_eq!(net.conn.username(), None);
    }

    #[test]
    fn an_unreachable_service_is_reported() {
        let mut net = Net::new();
        // Packets to the account service go nowhere.
        net.conn.log_in("apollo", "dragon fire");
        for _ in 0..700 {
            net.now += STEP;
            net.conn.update(net.now);
            net.conn.take_packets();
        }
        assert_eq!(
            net.events(),
            [Event::AccountClosed(AccountClosed::Lost(
                DisconnectReason::HandshakeTimedOut
            ))]
        );
    }
}
