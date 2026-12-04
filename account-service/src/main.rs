use std::future::Future;
use std::process::ExitCode;

use wyrmwire_account_service::accounts::Accounts;
use wyrmwire_account_service::clock::SystemClock;
use wyrmwire_account_service::config::{Config, config_path};
use wyrmwire_account_service::hash::Hasher;
use wyrmwire_account_service::server::AccountServer;
use wyrmwire_account_service::startup::open_store;
use wyrmwire_account_service::tickets::TicketIssuer;
use wyrmwire_transport::Keypair;
use wyrmwire_transport::key_file::load_or_create;
use wyrmwire_transport::noise::to_hex;

#[tokio::main]
async fn main() -> ExitCode {
    println!("{}", wyrmwire_account_service::startup_banner());
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let path = config_path(std::env::args().skip(1))?;
    let config = Config::load(&path)?;
    println!("Config: {}", path.display());

    let (noise_secret, created) =
        load_or_create(&config.noise_key_file, || Keypair::generate().private_key())?;
    if created {
        println!(
            "Made a new Noise key in {}",
            config.noise_key_file.display()
        );
    }
    let (signing_secret, created) = load_or_create(&config.signing_key_file, rand::random)?;
    if created {
        println!(
            "Made a new signing key in {}",
            config.signing_key_file.display()
        );
    }
    let noise_keys = Keypair::from_private(noise_secret);
    let issuer = TicketIssuer::new(signing_secret);
    println!("Noise public key: {}", noise_keys.public);
    println!(
        "Ticket signing key: {}",
        to_hex(&issuer.public_key().to_bytes())
    );

    let store = open_store(&config.database).await?;
    println!("Database connected; schema up to date.");
    let accounts = Accounts::new(store, SystemClock, Hasher::default());

    let server = AccountServer::start(config.bind, noise_keys, issuer, accounts).await?;
    println!("Listening on {}", server.local_addr()?);
    let stop = ctrl_c()?;
    println!("Press Ctrl+C to stop.");
    server.run(stop).await?;
    println!("Stopped.");
    Ok(())
}

/// Starts listening for Ctrl+C (SIGINT on Unix) right away, so one pressed
/// any time after this stops the service cleanly instead of killing it.
/// The future finishes when it's pressed.
fn ctrl_c() -> std::io::Result<impl Future<Output = ()>> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut interrupt = signal(SignalKind::interrupt())?;
        Ok(async move {
            interrupt.recv().await;
        })
    }
    #[cfg(windows)]
    {
        let mut ctrl_c = tokio::signal::windows::ctrl_c()?;
        Ok(async move {
            ctrl_c.recv().await;
        })
    }
}
