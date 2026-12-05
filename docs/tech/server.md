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
- Game speeds are paused, 1x, 2x, and 3x (20, 40, or 60 ticks per second). Real time is turned into ticks with integer math. Pausing drops any partial tick.
- Each map runs as its own ECS world with a single-threaded schedule, so systems always run in the same order. Parallelism comes from running maps side by side on the thread pool.
- Player commands are queued and applied at the start of the next tick, in the order they arrived.
- The simulation is deterministic: the same seed and commands give the same state on every machine.
  - Math is mixed: anything that must agree between server and client (positions, stock, timers) uses integers or fixed-point. Floats are only for client-side visuals.
  - Random numbers come from a seeded PCG generator, with ranges computed in the sim crate so a library update can't change them. Each map gets its own stream from the world seed.
  - A state hash (FNV-1a) fingerprints a map's state for checking that the server and a client agree.
- Maps are tile grids of any size, stored in 32x32 chunks. Each tile has a terrain type, and at most one plant and one stack of items on top; walls and trees block movement, items don't. Marks for work (mine, chop, or haul) are kept apart from the chunks, as a sparse list by tile. Stockpile zones are a layer in the chunks, one flag per tile. The map tracks which chunks changed, so saves and network updates can send only those.
- Colonists are ECS entities with a stable colonist id (used in commands and network messages), a name, and a tile position. They can share tiles; there's no collision. Starting colonists spawn on the dry, passable tiles nearest the map's center, never in water.
- Pathfinding is A* on the tile grid: 8 directions, diagonal steps cost 1.41x, and no squeezing diagonally past an impassable corner. Terrain path costs weigh the route. If the target can't be reached, the colonist goes to the nearest reachable tile. If the way becomes blocked while walking, the colonist finds a new path.
- Work: each tick, idle colonists look for a job before searches run, and colonists next to their job work it after they walk. Looking for a job is a search by walking distance from the colonist that stops at the nearest free job of the most urgent work type it can reach. So that a colonist never searches the whole map for nothing, the map's walkable regions are labeled first (only on ticks when someone looks), and only work types with a free job next to the colonist's region are searched for. A colonist that found nothing doesn't look again until something changes that could give it a job: marks, terrain, the priority mode or its own priorities, a job freed, a job's wait for room ending, or a new colonist. A haul job is a marked stack outside a stockpile, and a region only counts it if a stockpile tile there has room for its item. Both the stack and the stockpile tile a colonist heads for are reserved. An idle colonist still carrying a load (it couldn't put it all down) takes it to stockpile room before looking for other work.
- Path searches run on a budget: all searches on a map share 5,000 explored tiles per tick (about 1 ms), oldest first, so a long search is spread over several ticks instead of stalling one. Short paths still finish in the tick they're ordered.
- Colonists path as they go: while a search runs, they walk its best guess so far (the route to the explored tile nearest the target). Every route from one search branches from the same tree, so if a newer route branches off elsewhere, the colonist walks back along its own route to the branch point. Around a big obstacle it may start the wrong way and turn back.
- Colonists walk at a speed stat (placeholder: 10 ticks per tile on normal ground, 2 tiles a second at 1x), slowed by terrain path cost and by diagonals, using integer progress per tick.
- Game data is defined in RON files in `shared/data/`, embedded in the binaries. Terrain types come first: id, name, passable, path cost, fertility, a color for drawing until there's art, and whether it's water. Saves and network messages refer to a terrain type by its position in the list, so new types go at the end. Placeholder colonist names are in `shared/data/names.ron`.
- The server saves to PostgreSQL periodically (changed state, for example every minute), and right away for important events such as trades, peace terms, and a colony being wiped out. A crash loses at most about a minute.
- Simulation threads come from a fixed pool sized to the machine's CPU, built with rayon. Maps run as work items on the pool.
- Database access uses sqlx, including its migrations.
- Saving keeps the world exactly: tiles, marks, and stockpile zones, tick, random numbers, colonists with their routes, step progress, path searches in progress, priorities, jobs, and carried loads, work done on jobs and jobs waiting for room, commands not yet applied, and the search queue. A loaded world runs tick for tick as if it had never stopped.
- The database holds one world: a `world` row (seed, size, tick, and the sim's other state), one `chunks` row per 32x32 chunk (terrain, plants, items, marks, and zones), and one `colonists` row per colonist. Chunk, colonist, and state data are postcard records that start with a format version byte, so the sim can change without SQL migrations; a deliberate format change needs a new version. A test pins the records' bytes so they can't change by accident.
- Each save writes only the chunks and colonists that changed, plus removed colonists, in one transaction. Saves happen every `save_interval_secs` (default 60) and on a clean stop. The sim thread takes the save between ticks and hands it to a writer task, so the sim never waits for the database. If a write fails, its changes go out with the next save. Immediate saves for important events come once those events exist.
- At startup, a saved world is loaded and the config's `[world]` settings are ignored (the server says so if they differ). Without a saved world, one is made from the config and saved before the server listens, so a database problem stops the start.
- During development, a change to the save format bumps its version, and a server with an older save refuses to start and says to clear the world (`cargo make world-reset` clears the dev world). Converters for old saves come once there are real players' worlds to keep.
- `[database]` is optional: without it the world is kept in memory only, and the server warns that nothing is saved. The connection retries while PostgreSQL starts up, like the account service's.
- The config file is `world-server.toml` (or `--config <path>`). Unknown settings are refused, and a missing file shows an example. Settings so far: bind address (default `0.0.0.0:9000`, UDP), key file, max players (16), simulation threads (default one less than the CPU count), the account service's ticket-signing key (`account_service_key`, 64 hex digits, required unless the dev setting is on), a dev setting that accepts any login ticket, the save interval (`save_interval_secs`, 60), the world's seed (required), map size (250x250), and speed (0 paused to 3), and the optional `[database]` (URL, connection timeout 30 s, at most 4 connections).
- On first start the server makes its Noise key pair and saves the private key as 64 hex digits in the key file (readable only by its owner on Unix). It prints the public key, which clients need to connect, until the account service lists it.
- Each Hello's login ticket is checked against the account service's key, this server's own key, and the key the connection proved in its handshake ([networking](networking.md)). With the dev setting `dev_accept_any_ticket` on, any ticket is accepted and players have no account; the server prints a warning at startup. The dev configs in `dev/` use it, since the account service's key isn't known until it first starts.
- Joining: the server checks the protocol version, then the ticket, then the player limit. If the account is already playing, the new connection takes the old one's place (and so its control of the map, if it had it), even on a full server; the old connection is told it joined elsewhere and is closed a second later. A rejected player gets the reason and is disconnected a second later, so the rejection arrives. A player who joins gets Welcome and a snapshot taken right after the next tick (at once while paused), then every tick update, so they miss none and get none twice. A client that sends a message the server can't decode is disconnected.
- Until colonies have owners, the player connected longest controls the map: only their commands go to the map, and others' are ignored and logged. Control passes on when they leave.
- The network runs in one async loop that ticks the UDP transport every 5 ms. The map runs on the rayon pool from a clock thread, with commands in over a channel and updates out over another. A server that falls behind runs at most 60 ticks at once (a second at the fastest speed) and drops the rest.
- Hosts manage the server through a TOML config file (world settings such as speed, regrowth, storyteller, sizes, and PvP limits), console commands, and in-game admin tools for the host or chosen admins.
- In-game admins can:
  - manage players: kick, ban, unban, and grant or remove admin,
  - control the world: pause, change speed, and change world settings live (regrowth, storyteller style, minimum distance),
  - manage access: invite codes, a whitelist, and whether the world is listed in the directory.
- Debug and cheat tools (spawn items or creatures, trigger events, inspect colonies) are available only to an admin who has turned on an "I am a Developer" setting and confirmed a warning message. Turning it on, and each use of the tools, is recorded in the server log for admins. Other players aren't told.
- A built-in command backs up the world. Backups also run automatically on a schedule set in the config file, keeping the last few.

## Design

```
            world server process (one world)
 +-----------------------------------------------------+
 |  Tokio async tasks                                  |
 |    client connections   account checks   database   |
 |              ^            channels            v     |
 |  simulation threads (bevy_ecs, shared sim crate)    |
 |    fixed thread pool (rayon)                        |
 |    full-detail maps (20 ticks/sec x game speed)     |
 |    coarse update for all maps not being viewed      |
 +-----------------------------------------------------+
        |                                   |
   PostgreSQL via sqlx                console / TOML config
   (Docker preferred)                 in-game admin
```

The async side handles everything that waits on the outside world: player connections, logins checked with the account service, and database saves. The simulation threads do the heavy work of running the world, full detail on maps players are viewing and the coarse model elsewhere, and exchange commands and results with the async side over channels. The server saves changed state about once a minute, and immediately after anything that must not be lost. Hosts set up the world with a TOML config file and manage it from the console or from inside the game: players, world settings, and access. Debug tools stay hidden behind a deliberate developer switch. Backups run on a schedule and on command.

## Open questions

None for now.
