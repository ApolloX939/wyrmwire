//! Runs the real account service binary with a temporary config. Needs the
//! dev database (`DATABASE_URL`); see `tests/postgres_store.rs`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use ed25519_dalek::VerifyingKey;
use wyrmwire_protocol::{
    AccountReply, AccountRequest, PROTOCOL_VERSION, check_ticket, decode, encode,
};
use wyrmwire_transport::noise::parse_hex32;
use wyrmwire_transport::{Config as TransportConfig, Keypair, PublicKey, UdpClient};

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wyrmwire-account-binary-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_config(dir: &Path) -> PathBuf {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL for the dev database");
    let config = dir.join("account-service.toml");
    let text = format!(
        "bind = \"127.0.0.1:0\"\nnoise_key_file = {:?}\nsigning_key_file = {:?}\n[database]\nurl = {url:?}\nconnect_timeout_secs = 5\n",
        dir.join("noise.key").to_str().unwrap(),
        dir.join("signing.key").to_str().unwrap(),
    );
    std::fs::write(&config, text).unwrap();
    config
}

/// The service process and the lines it prints. Killed if dropped, so a
/// failing test leaves nothing running.
struct Running {
    child: Child,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
}

impl Running {
    fn start(config: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_wyrmwire-account-service"))
            .args(["--config", config.to_str().unwrap()])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            seen: Vec::new(),
        }
    }

    /// Waits for a printed line starting with `prefix`; returns the rest.
    fn wait_for(&mut self, prefix: &str) -> String {
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(20))
                .unwrap_or_else(|_| panic!("no line starting {prefix:?}; saw {:?}", self.seen));
            self.seen.push(line.clone());
            if let Some(rest) = line.strip_prefix(prefix) {
                return rest.trim().to_owned();
            }
        }
    }

    /// Stops the service: Ctrl+C's signal on Unix (and checks it stops
    /// cleanly); on Windows a signal can't be sent to one process, so it's
    /// killed.
    fn stop(mut self) {
        #[cfg(unix)]
        {
            let status = Command::new("kill")
                .args(["-INT", &self.child.id().to_string()])
                .status()
                .unwrap();
            assert!(status.success());
            self.wait_for("Stopped.");
            assert!(self.child.wait().unwrap().success());
        }
        #[cfg(windows)]
        {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the service printed about itself.
struct Started {
    addr: std::net::SocketAddr,
    noise_key: PublicKey,
    signing_key: VerifyingKey,
}

fn started(running: &mut Running) -> Started {
    let noise_key = running.wait_for("Noise public key:").parse().unwrap();
    let signing = parse_hex32(&running.wait_for("Ticket signing key:")).unwrap();
    let addr = running.wait_for("Listening on").parse().unwrap();
    running.wait_for("Press Ctrl+C to stop.");
    Started {
        addr,
        noise_key,
        signing_key: VerifyingKey::from_bytes(&signing).unwrap(),
    }
}

/// A username nobody has used, since the dev database keeps its accounts.
fn new_username() -> String {
    format!("bin{}", rand::random::<u32>())
}

async fn next(udp: &mut UdpClient) -> AccountReply {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        if let Some(bytes) = udp.client().receive_message() {
            return decode(&bytes).unwrap();
        }
        udp.tick(Duration::from_millis(5)).await.unwrap();
    }
    panic!("no reply from the service");
}

#[tokio::test]
#[ignore = "needs PostgreSQL"]
async fn the_binary_signs_up_players_and_keeps_its_keys() {
    let dir = temp_dir();
    let config = write_config(&dir);

    let mut running = Running::start(&config);
    running.wait_for("Made a new Noise key");
    running.wait_for("Made a new signing key");
    let first = started(&mut running);

    let keys = Keypair::generate();
    let mut udp = UdpClient::connect(
        first.addr,
        keys.clone(),
        first.noise_key,
        TransportConfig::default(),
    )
    .await
    .unwrap();
    udp.client().send(encode(&AccountRequest::SignUp {
        protocol_version: PROTOCOL_VERSION,
        username: new_username(),
        password: "dragon fire".to_owned(),
    }));
    let reply = next(&mut udp).await;
    assert!(matches!(reply, AccountReply::SignedUp { .. }), "{reply:?}");
    let world = [4; 32];
    udp.client()
        .send(encode(&AccountRequest::Ticket { world_key: world }));
    let AccountReply::Ticket(ticket) = next(&mut udp).await else {
        panic!("expected a ticket");
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    check_ticket(&ticket, &first.signing_key, &world, &keys.public.0, now).unwrap();
    running.stop();

    // Started again, it loads the same keys.
    let mut running = Running::start(&config);
    let second = started(&mut running);
    assert_eq!(second.noise_key, first.noise_key);
    assert_eq!(second.signing_key, first.signing_key);
    assert!(
        !running
            .seen
            .iter()
            .any(|line| line.starts_with("Made a new")),
        "{:?}",
        running.seen
    );
    running.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}
