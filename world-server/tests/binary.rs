//! Runs the real world server binary with a temporary config.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use wyrmwire_protocol::{ClientMessage, Hello, PROTOCOL_VERSION, ServerMessage, decode, encode};
use wyrmwire_transport::{Config as TransportConfig, Keypair, PublicKey, UdpClient};

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wyrmwire-binary-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_config(dir: &Path) -> PathBuf {
    let key = dir.join("world.key");
    let config = dir.join("world-server.toml");
    let text = format!(
        "bind = \"127.0.0.1:0\"\nkey_file = {:?}\nsim_threads = 1\ndev_accept_any_ticket = true\n[world]\nseed = 3\nmap_width = 64\nmap_height = 64\n",
        key.to_str().unwrap()
    );
    std::fs::write(&config, text).unwrap();
    config
}

/// The server process and the lines it prints. Killed if dropped, so a
/// failing test leaves nothing running.
struct Running {
    child: Child,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
}

impl Running {
    fn start(config: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_wyrmwire-world-server"))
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

    /// Stops the server: Ctrl+C's signal on Unix (and checks it stops
    /// cleanly); on Windows a signal can't be sent to one process, so it's
    /// killed.
    fn stop(mut self) {
        #[cfg(unix)]
        {
            let pid = self.child.id().to_string();
            Command::new("kill").args(["-INT", &pid]).status().unwrap();
            self.wait_for("Stopped.");
            assert!(self.child.wait().unwrap().success());
        }
        #[cfg(not(unix))]
        {
            self.child.kill().unwrap();
            self.child.wait().unwrap();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
async fn the_binary_serves_a_world_and_keeps_its_key() {
    let dir = temp_dir();
    let config = write_config(&dir);

    let mut server = Running::start(&config);
    assert!(
        server
            .wait_for("Made a new key pair in")
            .contains("world.key")
    );
    let key: PublicKey = server.wait_for("Public key:").parse().unwrap();
    server.wait_for("WARNING: dev_accept_any_ticket is on");
    let addr = server.wait_for("Listening on").parse().unwrap();
    server.wait_for("Press Ctrl+C to stop.");

    let mut client = UdpClient::connect(addr, Keypair::generate(), key, TransportConfig::default())
        .await
        .unwrap();
    client.client().send(encode(&ClientMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        ticket: Vec::new(),
    })));
    let mut welcome = None;
    for _ in 0..1_000 {
        client.tick(Duration::from_millis(5)).await.unwrap();
        if let Some(bytes) = client.client().receive_message() {
            welcome = Some(decode::<ServerMessage>(&bytes).unwrap());
            break;
        }
    }
    assert!(
        matches!(welcome, Some(ServerMessage::Welcome(_))),
        "{welcome:?}"
    );
    server.stop();

    // A second start loads the same key.
    let mut again = Running::start(&config);
    let same: PublicKey = again.wait_for("Public key:").parse().unwrap();
    assert_eq!(same, key);
    // Ctrl+C works from this line on.
    again.wait_for("Press Ctrl+C to stop.");
    assert!(!again.seen.iter().any(|l| l.starts_with("Made a new key")));
    again.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_config_shows_an_example_and_fails() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wyrmwire-world-server"))
        .args(["--config", "no/such/world-server.toml"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut status = None;
    for _ in 0..200 {
        status = child.try_wait().unwrap();
        if status.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(status) = status else {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("the server kept running without a config");
    };
    assert!(!status.success());
    let mut errors = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut errors).unwrap();
    assert!(errors.contains("[world]"), "{errors}");
}
