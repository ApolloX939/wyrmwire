//! The Noise layer: key pairs, the IK handshake, and sessions that encrypt
//! packets. Every packet carries its own counter (UDP loses and reorders
//! packets), and a session refuses counters it has already seen.

use std::fmt;
use std::str::FromStr;

use snow::params::{DHChoice, NoiseParams};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::{Builder, HandshakeState, StatelessTransportState};
use thiserror::Error;

use crate::replay::ReplayWindow;

/// The Noise protocol: IK handshake, X25519, ChaCha20-Poly1305, BLAKE2s.
const PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

/// Mixed into every handshake, so it only matches our own protocol.
const PROLOGUE: &[u8] = b"wyrmwire transport 1";

/// Bytes the authentication tag adds to every encrypted payload.
pub const TAG_LEN: usize = 16;

/// The client's first handshake message: its ephemeral key, its static key
/// (encrypted), and an empty payload's tag.
pub const INIT_LEN: usize = 32 + (32 + TAG_LEN) + TAG_LEN;

/// The server's handshake response: its ephemeral key and an empty
/// payload's tag.
pub const RESPONSE_LEN: usize = 32 + TAG_LEN;

fn params() -> NoiseParams {
    PARAMS.parse().expect("the Noise parameters are valid")
}

/// An X25519 public key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
    /// A key from exactly 32 bytes.
    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }
}

/// Prints the key as 64 lowercase hex digits.
impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&to_hex(&self.0))
    }
}

/// Why text isn't a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a key is 64 hex digits")]
pub struct BadKey;

impl FromStr for PublicKey {
    type Err = BadKey;

    fn from_str(text: &str) -> Result<Self, BadKey> {
        parse_hex32(text).map(Self).ok_or(BadKey)
    }
}

/// 32 bytes as 64 lowercase hex digits.
pub fn to_hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 64 hex digits (either case) as 32 bytes.
pub fn parse_hex32(text: &str) -> Option<[u8; 32]> {
    let digits = text.as_bytes();
    if digits.len() != 64 {
        return None;
    }
    let mut bytes = [0; 32];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks(2)) {
        let pair = std::str::from_utf8(pair).ok()?;
        *byte = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(bytes)
}

/// A static key pair: a server's, or a player account's.
#[derive(Clone)]
pub struct Keypair {
    private: [u8; 32],
    pub public: PublicKey,
}

impl Keypair {
    /// A new random key pair.
    pub fn generate() -> Self {
        let pair = Builder::new(params())
            .generate_keypair()
            .expect("key generation works");
        Self {
            private: pair.private.try_into().expect("X25519 keys are 32 bytes"),
            public: PublicKey::from_slice(&pair.public).expect("X25519 keys are 32 bytes"),
        }
    }

    /// The key pair with this private key (for loading a saved key).
    pub fn from_private(private: [u8; 32]) -> Self {
        let mut dh = DefaultResolver
            .resolve_dh(&DHChoice::Curve25519)
            .expect("X25519 is built in");
        dh.set(&private);
        Self {
            private,
            public: PublicKey::from_slice(dh.pubkey()).expect("X25519 keys are 32 bytes"),
        }
    }

    /// The private key, for saving. Keep it secret.
    pub fn private_key(&self) -> [u8; 32] {
        self.private
    }
}

impl fmt::Debug for Keypair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keypair")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

/// Why the Noise layer refused something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NoiseError {
    #[error("handshake failed")]
    Handshake,
    #[error("packet failed to decrypt")]
    Decrypt,
    #[error("packet was already received or is too old")]
    Replay,
}

/// The client's side of a handshake that's waiting for the response.
pub struct ClientHandshake {
    state: HandshakeState,
}

impl ClientHandshake {
    /// Starts a handshake with the server whose public key is known.
    /// Returns the first message to send.
    pub fn start(client: &Keypair, server: &PublicKey) -> Result<(Self, Vec<u8>), NoiseError> {
        let mut state = Builder::new(params())
            .local_private_key(&client.private)
            .and_then(|b| b.remote_public_key(&server.0))
            .and_then(|b| b.prologue(PROLOGUE))
            .and_then(|b| b.build_initiator())
            .map_err(|_| NoiseError::Handshake)?;
        let mut init = vec![0; INIT_LEN];
        let len = state
            .write_message(&[], &mut init)
            .map_err(|_| NoiseError::Handshake)?;
        init.truncate(len);
        Ok((Self { state }, init))
    }

    /// Finishes the handshake with the server's response.
    pub fn finish(mut self, response: &[u8]) -> Result<Session, NoiseError> {
        let mut payload = [0; RESPONSE_LEN];
        self.state
            .read_message(response, &mut payload)
            .map_err(|_| NoiseError::Handshake)?;
        Session::new(self.state)
    }
}

/// A handshake the server accepted.
pub struct Accepted {
    pub session: Session,
    /// The client's static key, proven by the handshake.
    pub client_key: PublicKey,
    /// The response to send back.
    pub response: Vec<u8>,
}

/// The server's side of a handshake: checks the client's first message
/// and makes the response.
pub fn accept(server: &Keypair, init: &[u8]) -> Result<Accepted, NoiseError> {
    let fail = |_| NoiseError::Handshake;
    if init.len() != INIT_LEN {
        return Err(NoiseError::Handshake);
    }
    let mut state = Builder::new(params())
        .local_private_key(&server.private)
        .and_then(|b| b.prologue(PROLOGUE))
        .and_then(|b| b.build_responder())
        .map_err(fail)?;
    let mut payload = [0; INIT_LEN];
    state.read_message(init, &mut payload).map_err(fail)?;
    let client_key = state
        .get_remote_static()
        .and_then(PublicKey::from_slice)
        .ok_or(NoiseError::Handshake)?;
    let mut response = vec![0; RESPONSE_LEN];
    let len = state.write_message(&[], &mut response).map_err(fail)?;
    response.truncate(len);
    Ok(Accepted {
        session: Session::new(state)?,
        client_key,
        response,
    })
}

/// An encrypted session after a handshake.
pub struct Session {
    transport: StatelessTransportState,
    next_counter: u64,
    received: ReplayWindow,
}

impl Session {
    fn new(state: HandshakeState) -> Result<Self, NoiseError> {
        Ok(Self {
            transport: state
                .into_stateless_transport_mode()
                .map_err(|_| NoiseError::Handshake)?,
            next_counter: 0,
            received: ReplayWindow::default(),
        })
    }

    /// Encrypts a payload. `header` isn't encrypted but is authenticated:
    /// the receiver must give the same bytes. Returns the packet's counter
    /// and the encrypted payload.
    ///
    /// # Panics
    /// If the payload is over 65,519 bytes (Noise's limit).
    pub fn seal(&mut self, header: &[u8], payload: &[u8]) -> (u64, Vec<u8>) {
        let counter = self.next_counter;
        self.next_counter += 1;
        let mut sealed = vec![0; payload.len() + TAG_LEN];
        self.transport
            .write_message_with_additional_data(counter, header, payload, &mut sealed)
            .expect("payload fits in a Noise message");
        (counter, sealed)
    }

    /// Decrypts a payload sealed by the other side, refusing ones that
    /// were tampered with or already received.
    pub fn open(
        &mut self,
        header: &[u8],
        counter: u64,
        sealed: &[u8],
    ) -> Result<Vec<u8>, NoiseError> {
        if !self.received.check(counter) {
            return Err(NoiseError::Replay);
        }
        if sealed.len() < TAG_LEN {
            return Err(NoiseError::Decrypt);
        }
        let mut payload = vec![0; sealed.len() - TAG_LEN];
        self.transport
            .read_message_with_additional_data(counter, header, sealed, &mut payload)
            .map_err(|_| NoiseError::Decrypt)?;
        self.received.accept(counter);
        Ok(payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A finished handshake: (client session, server session, client key
    /// as the server saw it).
    fn connect(client: &Keypair, server: &Keypair) -> (Session, Session, PublicKey) {
        let (handshake, init) = ClientHandshake::start(client, &server.public).unwrap();
        let accepted = accept(server, &init).unwrap();
        let client_session = handshake.finish(&accepted.response).unwrap();
        (client_session, accepted.session, accepted.client_key)
    }

    #[test]
    fn key_pairs_are_32_bytes_and_differ() {
        let a = Keypair::generate();
        let b = Keypair::generate();
        assert_eq!(a.public.0.len(), 32);
        assert_ne!(a.public, b.public);
    }

    #[test]
    fn handshake_messages_have_fixed_sizes() {
        let client = Keypair::generate();
        let server = Keypair::generate();
        let (_, init) = ClientHandshake::start(&client, &server.public).unwrap();
        assert_eq!(init.len(), INIT_LEN);
        let accepted = accept(&server, &init).unwrap();
        assert_eq!(accepted.response.len(), RESPONSE_LEN);
    }

    #[test]
    fn the_server_learns_the_client_key() {
        let client = Keypair::generate();
        let server = Keypair::generate();
        let (_, _, seen) = connect(&client, &server);
        assert_eq!(seen, client.public);
    }

    #[test]
    fn both_sides_can_send() {
        let (mut client, mut server, _) = connect(&Keypair::generate(), &Keypair::generate());
        let (counter, sealed) = client.seal(b"head", b"hello server");
        assert_eq!(sealed.len(), b"hello server".len() + TAG_LEN);
        assert_eq!(
            server.open(b"head", counter, &sealed).unwrap(),
            b"hello server"
        );
        let (counter, sealed) = server.seal(b"", b"hello client");
        assert_eq!(client.open(b"", counter, &sealed).unwrap(), b"hello client");
    }

    #[test]
    fn counters_count_up() {
        let (mut client, _, _) = connect(&Keypair::generate(), &Keypair::generate());
        let counters: Vec<u64> = (0..3).map(|_| client.seal(b"", b"x").0).collect();
        assert_eq!(counters, [0, 1, 2]);
    }

    #[test]
    fn a_handshake_for_another_server_fails() {
        let client = Keypair::generate();
        let server = Keypair::generate();
        let impostor = Keypair::generate();
        let (_, init) = ClientHandshake::start(&client, &server.public).unwrap();
        assert!(matches!(
            accept(&impostor, &init),
            Err(NoiseError::Handshake)
        ));
    }

    #[test]
    fn a_response_from_another_server_fails() {
        let client = Keypair::generate();
        let server = Keypair::generate();
        let (handshake, init) = ClientHandshake::start(&client, &server.public).unwrap();
        // Another handshake's response doesn't match this one.
        let (_, other_init) = ClientHandshake::start(&client, &server.public).unwrap();
        let other = accept(&server, &other_init).unwrap();
        accept(&server, &init).unwrap();
        assert!(matches!(
            handshake.finish(&other.response),
            Err(NoiseError::Handshake)
        ));
    }

    #[test]
    fn garbage_handshakes_fail() {
        let server = Keypair::generate();
        assert!(accept(&server, &[0; INIT_LEN]).is_err());
        assert!(accept(&server, &[1, 2, 3]).is_err());
    }

    #[test]
    fn tampered_packets_are_refused() {
        let (mut client, mut server, _) = connect(&Keypair::generate(), &Keypair::generate());
        let (counter, mut sealed) = client.seal(b"head", b"hello");
        assert!(matches!(
            server.open(b"HEAD", counter, &sealed),
            Err(NoiseError::Decrypt)
        ));
        assert!(server.open(b"head", counter + 1, &sealed).is_err());
        sealed[0] ^= 1;
        assert!(server.open(b"head", counter, &sealed).is_err());
        sealed[0] ^= 1;
        // A failed open doesn't use up the counter.
        assert_eq!(server.open(b"head", counter, &sealed).unwrap(), b"hello");
    }

    #[test]
    fn replayed_packets_are_refused() {
        let (mut client, mut server, _) = connect(&Keypair::generate(), &Keypair::generate());
        let first = client.seal(b"", b"one");
        let second = client.seal(b"", b"two");
        assert_eq!(server.open(b"", second.0, &second.1).unwrap(), b"two");
        assert_eq!(server.open(b"", first.0, &first.1).unwrap(), b"one");
        assert!(matches!(
            server.open(b"", first.0, &first.1),
            Err(NoiseError::Replay)
        ));
    }

    #[test]
    fn public_keys_parse_from_bytes() {
        let key = Keypair::generate().public;
        assert_eq!(PublicKey::from_slice(&key.0), Some(key));
        assert_eq!(PublicKey::from_slice(&[0; 31]), None);
    }

    #[test]
    fn a_key_pair_comes_back_from_its_private_key() {
        let original = Keypair::generate();
        let restored = Keypair::from_private(original.private_key());
        assert_eq!(restored.public, original.public);
        // And it still works in a handshake.
        let client = Keypair::generate();
        let (handshake, init) = ClientHandshake::start(&client, &original.public).unwrap();
        let accepted = accept(&restored, &init).unwrap();
        assert!(handshake.finish(&accepted.response).is_ok());
    }

    #[test]
    fn public_keys_print_and_parse_as_hex() {
        let key = PublicKey([0xAB; 32]);
        let text = key.to_string();
        assert_eq!(text, "ab".repeat(32));
        assert_eq!(text.parse::<PublicKey>(), Ok(key));
        assert_eq!(text.to_uppercase().parse::<PublicKey>(), Ok(key));
        assert!("ab".parse::<PublicKey>().is_err());
        assert!("zz".repeat(32).parse::<PublicKey>().is_err());
    }

    #[test]
    fn hex_round_trips_32_bytes() {
        let bytes: [u8; 32] = std::array::from_fn(|i| i as u8 * 7);
        assert_eq!(parse_hex32(&to_hex(&bytes)), Some(bytes));
        assert_eq!(parse_hex32(" 00"), None);
    }
}
