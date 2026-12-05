use std::future::Future;
use std::process::ExitCode;

use wyrmwire_transport::Keypair;
use wyrmwire_transport::key_file::load_or_create;
use wyrmwire_world_server::config::{Config, config_path};
use wyrmwire_world_server::server::{WorldOrigin, WorldServer};
use wyrmwire_world_server::startup::open_store;

#[tokio::main]
async fn main() -> ExitCode {
    println!("{}", wyrmwire_world_server::startup_banner());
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

    let (private, created) =
        load_or_create(&config.key_file, || Keypair::generate().private_key())?;
    let keys = Keypair::from_private(private);
    if created {
        println!("Made a new key pair in {}", config.key_file.display());
    }
    println!("Public key: {}", keys.public);
    if config.dev_accept_any_ticket {
        println!(
            "WARNING: dev_accept_any_ticket is on: anyone can join without a login ticket. For development only."
        );
    }

    let world = &config.world;
    let server = match &config.database {
        Some(database) => {
            let store = open_store(database).await?;
            println!("Database connected; schema up to date.");
            let (server, origin) = WorldServer::start_saved(&config, keys, store).await?;
            match origin {
                WorldOrigin::Made => println!(
                    "Made a new world: seed {}, {}x{}.",
                    world.seed, world.map_width, world.map_height
                ),
                WorldOrigin::Loaded {
                    seed,
                    width,
                    height,
                    tick,
                } => {
                    println!("Loaded the saved world: seed {seed}, {width}x{height}, tick {tick}.");
                    if (seed, width, height) != (world.seed, world.map_width, world.map_height) {
                        println!(
                            "The config's [world] settings differ from the saved world's; they're only used to make a new world."
                        );
                    }
                }
            }
            println!("Saving every {} s.", config.save_interval_secs);
            server
        }
        None => {
            println!(
                "WARNING: no [database] in the config: the world is kept in memory only, and lost when the server stops."
            );
            let server = WorldServer::start(&config, keys).await?;
            println!(
                "Made a new world: seed {}, {}x{}.",
                world.seed, world.map_width, world.map_height
            );
            server
        }
    };
    println!("{} simulation threads", config.sim_threads());
    println!("Listening on {}", server.local_addr()?);
    let stop = ctrl_c()?;
    println!("Press Ctrl+C to stop.");
    server.run(stop).await?;
    println!("Stopped.");
    Ok(())
}

/// Starts listening for Ctrl+C (SIGINT on Unix) right away, so one pressed
/// any time after this stops the server cleanly instead of killing it. The
/// future finishes when it's pressed.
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
