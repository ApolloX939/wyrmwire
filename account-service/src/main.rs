use std::process::ExitCode;

use wyrmwire_account_service::config::{Config, config_path};
use wyrmwire_account_service::startup::open_store;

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

    let _store = open_store(&config.database).await?;
    println!("Database connected; schema up to date.");

    println!("Press Ctrl+C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopping.");
    Ok(())
}
