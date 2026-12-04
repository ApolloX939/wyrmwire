//! PostgreSQL store tests. They need the dev database:
//! `docker compose up -d postgres`, then `cargo make test-db`.
//! Each test gets its own fresh database with the migrations applied.

use sqlx::PgPool;
use wyrmwire_sim::map::{ChunkPos, TilePos};
use wyrmwire_sim::map_sim::{Command, MapSim};
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::save::MapSave;
use wyrmwire_sim::terrain::TerrainDefs;
use wyrmwire_world_server::saver::Saver;
use wyrmwire_world_server::store::{PgStore, WorldChanges, WorldStore};

fn changes(tick: u64) -> WorldChanges {
    WorldChanges {
        // Above i64::MAX, to check the BIGINT round trip.
        seed: u64::MAX - 5,
        width: 40,
        height: 40,
        tick,
        state: vec![1, tick as u8],
        chunks: vec![],
        colonists: vec![],
        removed: vec![],
    }
}

fn chunk(x: u32, y: u32) -> ChunkPos {
    ChunkPos { x, y }
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn a_new_database_has_no_world(pool: PgPool) {
    assert_eq!(PgStore::new(pool).load().await.unwrap(), None);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn saves_add_up_to_the_whole_world(pool: PgPool) {
    let store = PgStore::new(pool);
    let mut first = changes(10);
    first.chunks = vec![
        (chunk(0, 0), vec![1]),
        (chunk(1, 0), vec![2]),
        (chunk(0, 1), vec![4]),
    ];
    first.colonists = vec![(0, vec![10]), (1, vec![11]), (2, vec![12])];
    store.save(&first).await.unwrap();

    let mut second = changes(20);
    second.chunks = vec![(chunk(1, 0), vec![3])];
    second.colonists = vec![(1, vec![21]), (3, vec![13])];
    second.removed = vec![2];
    store.save(&second).await.unwrap();

    let saved = store.load().await.unwrap().unwrap();
    assert_eq!(saved.seed, u64::MAX - 5);
    assert_eq!(
        saved.save,
        MapSave {
            width: 40,
            height: 40,
            tick: 20,
            state: vec![1, 20],
            chunks: vec![
                (chunk(0, 0), vec![1]),
                (chunk(1, 0), vec![3]),
                (chunk(0, 1), vec![4])
            ],
            colonists: vec![(0, vec![10]), (1, vec![21]), (3, vec![13])],
        }
    );
}

/// A real map through the saver and the database comes back the same.
#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn a_map_saved_twice_loads_as_it_was(pool: PgPool) {
    let store = PgStore::new(pool);
    let defs = TerrainDefs::builtin();
    let map = MapGenerator::new(&MapGenSettings::builtin(), &defs)
        .unwrap()
        .generate(100, 70, 3)
        .unwrap();
    let mut sim = MapSim::new(map, defs, 3, 0);
    sim.spawn_starting_colonists(3);
    let mut saver = Saver::new(3);
    store.save(&saver.changes(sim.take_save())).await.unwrap();

    for colonist in sim.colonists() {
        sim.submit(Command::MoveTo {
            colonist: colonist.id,
            target: TilePos::new(90, 60),
        });
    }
    sim.run(30);
    store.save(&saver.changes(sim.take_save())).await.unwrap();

    let saved = store.load().await.unwrap().unwrap();
    assert_eq!(saved.seed, 3);
    let mut loaded = MapSim::load(&saved.save, TerrainDefs::builtin()).unwrap();
    assert_eq!(loaded.state_hash(), sim.state_hash());
    sim.run(50);
    loaded.run(50);
    assert_eq!(loaded.state_hash(), sim.state_hash());
}
