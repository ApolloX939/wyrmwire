//! The transport over real UDP sockets on localhost.

use std::net::SocketAddr;
use std::time::Duration;

use wyrmwire_protocol::{ClientMessage, Hello, PROTOCOL_VERSION, ServerMessage, Welcome};
use wyrmwire_transport::{
    ClientId, ClientState, Config, DisconnectReason, Keypair, ServerEvent, UdpClient, UdpServer,
};

const WAIT: Duration = Duration::from_millis(5);

fn localhost() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

fn quick() -> Config {
    Config {
        handshake_timeout: Duration::from_millis(600),
        handshake_resend: Duration::from_millis(100),
        ..Config::default()
    }
}

async fn server() -> (UdpServer, Keypair) {
    let keys = Keypair::generate();
    let server = UdpServer::bind(localhost(), keys.clone(), Config::default())
        .await
        .unwrap();
    (server, keys)
}

async fn client_for(server: &UdpServer, server_keys: &Keypair) -> UdpClient {
    UdpClient::connect(
        server.local_addr().unwrap(),
        Keypair::generate(),
        server_keys.public,
        Config::default(),
    )
    .await
    .unwrap()
}

/// Ticks everything until `done` or two seconds pass.
async fn tick_until(
    server: &mut UdpServer,
    clients: &mut [&mut UdpClient],
    mut done: impl FnMut(&mut UdpServer, &mut [&mut UdpClient]) -> bool,
) -> bool {
    for _ in 0..400 {
        for client in clients.iter_mut() {
            client.tick(WAIT).await.unwrap();
        }
        server.tick(WAIT).await.unwrap();
        if done(server, clients) {
            return true;
        }
    }
    false
}

fn connected_ids(server: &mut UdpServer, ids: &mut Vec<ClientId>) {
    while let Some(event) = server.server().next_event() {
        if let ServerEvent::Connected { client, .. } = event {
            ids.push(client);
        }
    }
}

#[tokio::test]
async fn hello_and_welcome_over_localhost() {
    let (mut server, keys) = server().await;
    let mut client = client_for(&server, &keys).await;
    let hello = ClientMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        ticket: Vec::new(),
    });
    client.client().send(wyrmwire_protocol::encode(&hello));
    let mut ids = Vec::new();
    let mut got_hello = None;
    assert!(
        tick_until(&mut server, &mut [&mut client], |server, _| {
            connected_ids(server, &mut ids);
            if let Some(&id) = ids.first() {
                got_hello = server.server().receive_message(id);
            }
            got_hello.is_some()
        })
        .await
    );
    let got: ClientMessage = wyrmwire_protocol::decode(&got_hello.unwrap()).unwrap();
    assert_eq!(got, hello);

    let welcome = ServerMessage::Welcome(Welcome { tick: 12 });
    server
        .server()
        .send(ids[0], wyrmwire_protocol::encode(&welcome));
    let mut got_welcome = None;
    assert!(
        tick_until(&mut server, &mut [&mut client], |_, clients| {
            got_welcome = clients[0].client().receive_message();
            got_welcome.is_some()
        })
        .await
    );
    let got: ServerMessage = wyrmwire_protocol::decode(&got_welcome.unwrap()).unwrap();
    assert_eq!(got, welcome);
}

#[tokio::test]
async fn two_clients_get_their_own_messages() {
    let (mut server, keys) = server().await;
    let mut a = client_for(&server, &keys).await;
    let mut b = client_for(&server, &keys).await;
    let mut ids = Vec::new();
    assert!(
        tick_until(&mut server, &mut [&mut a, &mut b], |server, _| {
            connected_ids(server, &mut ids);
            ids.len() == 2
        })
        .await
    );
    // Find which id is which by asking each client to say its name.
    a.client().send(b"a".to_vec());
    b.client().send(b"b".to_vec());
    let mut names: [Option<Vec<u8>>; 2] = [None, None];
    assert!(
        tick_until(&mut server, &mut [&mut a, &mut b], |server, _| {
            for (i, &id) in ids.iter().enumerate() {
                if let Some(name) = server.server().receive_message(id) {
                    names[i] = Some(name.to_vec());
                }
            }
            names.iter().all(Option::is_some)
        })
        .await
    );
    for (i, &id) in ids.iter().enumerate() {
        let mut reply = names[i].clone().unwrap();
        reply.extend(b"!");
        server.server().send(id, reply);
    }
    let (mut got_a, mut got_b) = (None, None);
    assert!(
        tick_until(&mut server, &mut [&mut a, &mut b], |_, clients| {
            got_a = got_a
                .take()
                .or_else(|| clients[0].client().receive_message());
            got_b = got_b
                .take()
                .or_else(|| clients[1].client().receive_message());
            got_a.is_some() && got_b.is_some()
        })
        .await
    );
    assert_eq!(got_a.unwrap().to_vec(), b"a!");
    assert_eq!(got_b.unwrap().to_vec(), b"b!");
}

#[tokio::test]
async fn a_disconnect_reaches_the_server() {
    let (mut server, keys) = server().await;
    let mut client = client_for(&server, &keys).await;
    let mut ids = Vec::new();
    assert!(
        tick_until(&mut server, &mut [&mut client], |server, _| {
            connected_ids(server, &mut ids);
            !ids.is_empty()
        })
        .await
    );
    client.client().disconnect();
    let mut events = Vec::new();
    assert!(
        tick_until(&mut server, &mut [&mut client], |server, _| {
            events.extend(std::iter::from_fn(|| server.server().next_event()));
            !events.is_empty()
        })
        .await
    );
    assert_eq!(
        events,
        [ServerEvent::Disconnected {
            client: ids[0],
            reason: DisconnectReason::ClosedByPeer
        }]
    );
}

#[tokio::test]
async fn the_wrong_server_key_times_out() {
    let (mut server, _) = server().await;
    let mut client = UdpClient::connect(
        server.local_addr().unwrap(),
        Keypair::generate(),
        Keypair::generate().public,
        quick(),
    )
    .await
    .unwrap();
    assert!(
        tick_until(&mut server, &mut [&mut client], |_, clients| {
            *clients[0].client().state() != ClientState::Connecting
        })
        .await
    );
    assert_eq!(
        *client.client().state(),
        ClientState::Disconnected(DisconnectReason::HandshakeTimedOut)
    );
}

#[tokio::test]
async fn no_server_at_the_address_times_out_without_errors() {
    // Bind and drop a socket to find a port nothing listens on.
    let free = std::net::UdpSocket::bind(localhost())
        .unwrap()
        .local_addr()
        .unwrap();
    let mut client = UdpClient::connect(
        free,
        Keypair::generate(),
        Keypair::generate().public,
        quick(),
    )
    .await
    .unwrap();
    for _ in 0..200 {
        // On Windows, sends to a closed port make later receives fail with
        // "connection reset"; tick must shrug that off.
        client.tick(WAIT).await.unwrap();
        if *client.client().state() != ClientState::Connecting {
            break;
        }
    }
    assert_eq!(
        *client.client().state(),
        ClientState::Disconnected(DisconnectReason::HandshakeTimedOut)
    );
}
