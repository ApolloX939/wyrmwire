# Server

The world server: the program a host runs for one persistent world.

Plan: [plans/tech/server.md](../../plans/tech/server.md)

## Decided

- Written in Rust, async, on the Tokio runtime.
- One server process runs one world. A host who wants more worlds runs more processes.
- There's no separate lobby or matchmaking service. Players find worlds through the account service's world directory ([architecture](architecture.md)).
- Networking, database access, and account checks run as async tasks. The simulation runs on its own threads, outside the async runtime, and talks to the async tasks over channels, because the simulation is CPU-heavy.
- Game state is organized as an ECS (Entity-Component-System), using bevy_ecs on its own, without the Bevy engine. It lives in the shared simulation crate, so the client uses the same ECS for prediction.
- The full-detail simulation runs at 20 ticks per second at normal speed, scaled by the host's game speed setting.
- The server saves to PostgreSQL periodically (changed state, for example every minute), and right away for important events such as trades, peace terms, and a colony being wiped out. A crash loses at most about a minute.
- Hosts manage the server through a config file (world settings such as speed, regrowth, storyteller, sizes, and PvP limits), console commands, and in-game admin tools for the host or chosen admins.

## Design

```
            world server process (one world)
 +-----------------------------------------------------+
 |  Tokio async tasks                                  |
 |    client connections   account checks   database   |
 |              ^            channels            v     |
 |  simulation threads (bevy_ecs, shared sim crate)    |
 |    full-detail maps (20 ticks/sec x game speed)     |
 |    coarse update for offline and unsettled maps     |
 +-----------------------------------------------------+
        |                                   |
   PostgreSQL (Docker preferred)      console / config file
```

The async side handles everything that waits on the outside world: player connections, logins checked with the account service, and database saves. The simulation threads do the heavy work of running the world, full detail where players are online and the coarse model elsewhere, and exchange commands and results with the async side over channels. The server saves changed state about once a minute, and immediately after anything that must not be lost. Hosts set up the world with a config file and manage it from the console or from inside the game.

## Open questions

- How are simulation threads assigned: one per full-detail map, a fixed pool, or something else? (May be best decided in prototyping.)
- Which PostgreSQL library (for example, sqlx or tokio-postgres)?
- Which config file format (for example, TOML)?
- Which in-game admin powers exist (kick, ban, pause, change settings, give items)?
- How are world backups made (PostgreSQL dumps, a built-in backup command)?
