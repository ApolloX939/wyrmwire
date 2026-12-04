//! Runs maps on a fixed rayon thread pool, driven by a clock thread, and
//! talks to the async side over channels.

use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rayon::ThreadPool;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

pub use crate::map_host::{ClientId, FromMap, ToMap};
use crate::map_host::{MapHost, MapHostError, WorldSettings};

/// How long the clock thread waits for messages between turns.
const TURN: Duration = Duration::from_millis(5);

/// Why the simulation couldn't start.
#[derive(Debug, thiserror::Error)]
pub enum SimError {
    #[error(transparent)]
    Map(#[from] MapHostError),
    #[error("couldn't start the simulation threads: {0}")]
    Pool(#[from] rayon::ThreadPoolBuildError),
    #[error("couldn't start the clock thread: {0}")]
    Thread(#[from] std::io::Error),
}

/// The running simulation: a clock thread steps the maps on a rayon pool.
pub struct SimThread {
    to_map: Option<mpsc::Sender<ToMap>>,
    from_map: UnboundedReceiver<FromMap>,
    thread: Option<JoinHandle<()>>,
    pool_threads: usize,
}

impl SimThread {
    /// Makes the map and starts running it on a pool of `threads` threads.
    pub fn spawn(settings: &WorldSettings, threads: usize) -> Result<Self, SimError> {
        let host = MapHost::new(settings)?;
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("sim-{i}"))
            .build()?;
        let (to_map, inbox) = mpsc::channel();
        let (outbox, from_map) = unbounded_channel();
        let thread = std::thread::Builder::new()
            .name("sim-clock".to_owned())
            .spawn(move || run(host, &pool, &inbox, &outbox))?;
        Ok(Self {
            to_map: Some(to_map),
            from_map,
            thread: Some(thread),
            pool_threads: threads,
        })
    }

    pub fn pool_threads(&self) -> usize {
        self.pool_threads
    }

    /// Sends a message to the map. Ignored if the simulation has stopped.
    pub fn send(&self, message: ToMap) {
        if let Some(to_map) = &self.to_map {
            let _ = to_map.send(message);
        }
    }

    /// The next message from the map; `None` once it has stopped.
    pub async fn receive(&mut self) -> Option<FromMap> {
        self.from_map.recv().await
    }

    /// The next message from the map if one is waiting.
    pub fn try_receive(&mut self) -> Option<FromMap> {
        self.from_map.try_recv().ok()
    }

    /// Stops the simulation and waits for its thread to finish.
    pub fn stop(mut self) {
        self.to_map = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The clock thread: waits a turn for messages, then runs the ticks the
/// time passed is worth. Ends when the `SimThread` is stopped or dropped.
fn run(
    mut host: MapHost,
    pool: &ThreadPool,
    inbox: &mpsc::Receiver<ToMap>,
    outbox: &UnboundedSender<FromMap>,
) {
    let mut last = Instant::now();
    loop {
        match inbox.recv_timeout(TURN) {
            Ok(message) => host.handle(message),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        loop {
            match inbox.try_recv() {
                Ok(message) => host.handle(message),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let now = Instant::now();
        let out = pool.install(|| host.advance(now - last));
        last = now;
        for message in out {
            if outbox.send(message).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_host::WorldSettings;
    use std::time::Duration;
    use wyrmwire_sim::speed::GameSpeed;

    fn settings() -> WorldSettings {
        WorldSettings {
            seed: 1,
            map_width: 64,
            map_height: 64,
            speed: GameSpeed::Normal,
        }
    }

    #[tokio::test]
    async fn the_map_ticks_and_answers_joins() {
        let mut sim = SimThread::spawn(&settings(), 2).unwrap();
        sim.send(ToMap::Join(ClientId(5)));
        let joined = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match sim.receive().await {
                    Some(FromMap::Joined { client, .. }) => return client,
                    Some(_) => {}
                    None => panic!("sim thread stopped"),
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(joined, ClientId(5));
        let update = tokio::time::timeout(Duration::from_secs(5), sim.receive())
            .await
            .unwrap();
        assert!(matches!(update, Some(FromMap::Update(_))));
        sim.stop();
    }

    #[test]
    fn a_pool_of_the_asked_size_runs_the_maps() {
        let sim = SimThread::spawn(&settings(), 3).unwrap();
        assert_eq!(sim.pool_threads(), 3);
        sim.stop();
    }
}
