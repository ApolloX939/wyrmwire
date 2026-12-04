//! The world server saving its world: made and saved at the first start,
//! saved every interval and on a clean stop, and loaded at the next start.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;
use wyrmwire_transport::Keypair;
use wyrmwire_world_server::config::Config;
use wyrmwire_world_server::server::{StartError, WorldOrigin, WorldServer};
use wyrmwire_world_server::store::{
    InMemoryStore, SavedWorld, StoreError, WorldChanges, WorldStore,
};

fn config(seed: u64, side: u32, interval_secs: u64) -> Config {
    Config::from_toml(&format!(
        "bind = \"127.0.0.1:0\"\nsim_threads = 1\ndev_accept_any_ticket = true\nsave_interval_secs = {interval_secs}\n[world]\nseed = {seed}\nmap_width = {side}\nmap_height = {side}\n"
    ))
    .unwrap()
}

/// A server running until stopped.
struct Running {
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl Running {
    fn start(server: WorldServer) -> Self {
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            server
                .run(async {
                    let _ = stopped.await;
                })
                .await
                .unwrap();
        });
        Self { stop, task }
    }

    async fn stop(self) {
        let _ = self.stop.send(());
        self.task.await.unwrap();
    }
}

async fn saved(store: &InMemoryStore) -> SavedWorld {
    store.load().await.unwrap().expect("a saved world")
}

#[tokio::test]
async fn a_new_world_is_saved_before_the_server_listens() {
    let store = Arc::new(InMemoryStore::default());
    let (server, origin) =
        WorldServer::start_saved(&config(9, 64, 60), Keypair::generate(), store.clone())
            .await
            .unwrap();
    assert_eq!(origin, WorldOrigin::Made);
    let world = saved(&store).await;
    assert_eq!(world.seed, 9);
    assert_eq!(
        (world.save.width, world.save.height, world.save.tick),
        (64, 64, 0)
    );
    assert_eq!(world.save.chunks.len(), 4);
    assert_eq!(world.save.colonists.len(), 3);
    drop(server);
}

#[tokio::test]
async fn the_world_is_saved_on_stop_and_loaded_on_start() {
    let store = Arc::new(InMemoryStore::default());
    let (server, _) =
        WorldServer::start_saved(&config(9, 64, 60), Keypair::generate(), store.clone())
            .await
            .unwrap();
    let running = Running::start(server);
    tokio::time::sleep(Duration::from_millis(400)).await;
    running.stop().await;
    let stopped_at = saved(&store).await.save.tick;
    assert!(stopped_at > 0, "the stop should save the ticks run");

    // A different seed and size in the config don't matter now.
    let (server, origin) =
        WorldServer::start_saved(&config(10, 32, 60), Keypair::generate(), store.clone())
            .await
            .unwrap();
    assert_eq!(
        origin,
        WorldOrigin::Loaded {
            seed: 9,
            width: 64,
            height: 64,
            tick: stopped_at,
        }
    );
    drop(server);
}

#[tokio::test]
async fn the_world_is_saved_every_interval() {
    let store = Arc::new(InMemoryStore::default());
    let (server, _) =
        WorldServer::start_saved(&config(9, 64, 1), Keypair::generate(), store.clone())
            .await
            .unwrap();
    let running = Running::start(server);
    let deadline = Instant::now() + Duration::from_secs(5);
    while saved(&store).await.save.tick == 0 {
        assert!(Instant::now() < deadline, "no save while running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    running.stop().await;
}

/// A store that can't write.
struct BrokenStore;

impl WorldStore for BrokenStore {
    async fn load(&self) -> Result<Option<SavedWorld>, StoreError> {
        Ok(None)
    }

    async fn save(&self, _changes: &WorldChanges) -> Result<(), StoreError> {
        Err(StoreError::Backend("the disk is full".into()))
    }
}

#[tokio::test]
async fn a_world_that_can_t_be_saved_stops_the_start() {
    let err = WorldServer::start_saved(&config(9, 64, 60), Keypair::generate(), BrokenStore)
        .await
        .err()
        .expect("the start should fail");
    assert!(matches!(err, StartError::Store(_)), "{err}");
    assert!(err.to_string().contains("the disk is full"), "{err}");
}
