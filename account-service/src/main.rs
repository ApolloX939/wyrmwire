#[tokio::main]
async fn main() {
    println!("{}", wyrmwire_account_service::startup_banner());
    println!("Press Ctrl+C to stop.");
    tokio::signal::ctrl_c()
        .await
        .expect("failed to listen for Ctrl+C");
    println!("Stopping.");
}
