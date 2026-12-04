use std::process::ExitCode;

use wyrmwire_world_server::config::{Config, config_path};
use wyrmwire_world_server::key_file::load_or_create;
use wyrmwire_world_server::server::WorldServer;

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

    let (keys, created) = load_or_create(&config.key_file)?;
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
    let server = WorldServer::start(&config, keys).await?;
    println!(
        "Map: {}x{}, seed {}, {} simulation threads",
        world.map_width,
        world.map_height,
        world.seed,
        config.sim_threads()
    );
    println!("Listening on {}", server.local_addr()?);
    println!("Press Ctrl+C to stop.");
    server
        .run(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    println!("Stopped.");
    Ok(())
}
