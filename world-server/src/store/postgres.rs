//! The PostgreSQL store. Queries are checked when they run, and the
//! integration tests in `tests/postgres_store.rs` run every one of them.

use sqlx::PgPool;
use wyrmwire_sim::map::ChunkPos;
use wyrmwire_sim::save::MapSave;

use super::{SavedWorld, StoreError, WorldChanges, WorldStore};

/// Keeps the world in PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Brings the database schema up to date.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .map_err(backend)
    }
}

impl WorldStore for PgStore {
    async fn load(&self) -> Result<Option<SavedWorld>, StoreError> {
        let mut tx = self.pool.begin().await.map_err(backend)?;
        let Some(world): Option<WorldRow> =
            sqlx::query_as("SELECT seed, width, height, tick, state FROM world")
                .fetch_optional(&mut *tx)
                .await
                .map_err(backend)?
        else {
            return Ok(None);
        };
        let chunks: Vec<(i32, i32, Vec<u8>)> =
            sqlx::query_as("SELECT x, y, tiles FROM chunks ORDER BY y, x")
                .fetch_all(&mut *tx)
                .await
                .map_err(backend)?;
        let colonists: Vec<(i64, Vec<u8>)> =
            sqlx::query_as("SELECT id, record FROM colonists ORDER BY id")
                .fetch_all(&mut *tx)
                .await
                .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        Ok(Some(SavedWorld {
            seed: world.seed as u64,
            save: MapSave {
                width: world.width as u32,
                height: world.height as u32,
                tick: world.tick as u64,
                state: world.state,
                chunks: chunks
                    .into_iter()
                    .map(|(x, y, tiles)| {
                        let pos = ChunkPos {
                            x: x as u32,
                            y: y as u32,
                        };
                        (pos, tiles)
                    })
                    .collect(),
                colonists: colonists
                    .into_iter()
                    .map(|(id, record)| (id as u32, record))
                    .collect(),
            },
        }))
    }

    async fn save(&self, changes: &WorldChanges) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(backend)?;
        sqlx::query(
            "INSERT INTO world (seed, width, height, tick, state) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (id) DO UPDATE SET seed = EXCLUDED.seed, width = EXCLUDED.width,
                 height = EXCLUDED.height, tick = EXCLUDED.tick, state = EXCLUDED.state",
        )
        .bind(changes.seed as i64)
        .bind(changes.width as i32)
        .bind(changes.height as i32)
        .bind(changes.tick as i64)
        .bind(&changes.state)
        .execute(&mut *tx)
        .await
        .map_err(backend)?;

        if !changes.chunks.is_empty() {
            let xs: Vec<i32> = changes.chunks.iter().map(|(p, _)| p.x as i32).collect();
            let ys: Vec<i32> = changes.chunks.iter().map(|(p, _)| p.y as i32).collect();
            let tiles: Vec<&[u8]> = changes.chunks.iter().map(|(_, t)| t.as_slice()).collect();
            sqlx::query(
                "INSERT INTO chunks (x, y, tiles) SELECT * FROM UNNEST($1::INTEGER[], $2::INTEGER[], $3::BYTEA[])
                 ON CONFLICT (x, y) DO UPDATE SET tiles = EXCLUDED.tiles",
            )
            .bind(xs)
            .bind(ys)
            .bind(tiles)
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        }

        if !changes.colonists.is_empty() {
            let ids: Vec<i64> = changes
                .colonists
                .iter()
                .map(|(id, _)| i64::from(*id))
                .collect();
            let records: Vec<&[u8]> = changes
                .colonists
                .iter()
                .map(|(_, r)| r.as_slice())
                .collect();
            sqlx::query(
                "INSERT INTO colonists (id, record) SELECT * FROM UNNEST($1::BIGINT[], $2::BYTEA[])
                 ON CONFLICT (id) DO UPDATE SET record = EXCLUDED.record",
            )
            .bind(ids)
            .bind(records)
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        }

        if !changes.removed.is_empty() {
            let removed: Vec<i64> = changes.removed.iter().map(|&id| i64::from(id)).collect();
            sqlx::query("DELETE FROM colonists WHERE id = ANY($1)")
                .bind(removed)
                .execute(&mut *tx)
                .await
                .map_err(backend)?;
        }

        tx.commit().await.map_err(backend)
    }
}

#[derive(sqlx::FromRow)]
struct WorldRow {
    seed: i64,
    width: i32,
    height: i32,
    tick: i64,
    state: Vec<u8>,
}

fn backend(err: impl std::error::Error + Send + Sync + 'static) -> StoreError {
    StoreError::Backend(Box::new(err))
}
