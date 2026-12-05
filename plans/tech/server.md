# Plan: Server

Design: [docs/tech/server.md](../../docs/tech/server.md)

**Status:** In progress

## Done

- Decided on Tokio.
- Decided one process runs one world, with no separate lobby service.
- Decided the simulation runs on its own threads, outside the async runtime.
- Decided on bevy_ecs for game state, in the shared simulation crate.
- Decided on 20 ticks per second at normal speed.
- Decided on periodic saves plus immediate saves for important events.
- Decided hosts use a config file, console commands, and in-game admin tools.
- Wrote the summary and diagram in the Design section.
- Decided on a fixed thread pool, sqlx, and TOML.
- Decided the admin powers, with debug tools behind an "I am a Developer" setting and warning.
- Decided on a built-in backup command with configurable scheduled backups.
- Rewrote the Design summary.
- Decided the thread pool uses rayon.
- Decided developer mode and debug tool use are logged for admins only.
- Set up the world-server crate: prints a startup banner and waits for Ctrl+C on Tokio.
- Decided game speeds, mixed integer and float math, 32x32 chunks, and RON game data in `shared/data/`.
- Built the sim core in `shared/sim`: terrain types from RON, the chunked tile map, the seeded RNG, game speed, and the per-map tick loop with commands and a state hash. Determinism tests and benchmarks included.
- Decided colonist movement: 8 directions without corner cutting, a speed stat scaled by terrain, no collision, and going as close as possible to unreachable targets.
- Built colonists and A* pathfinding in the sim, with move orders, walking, and re-routing.
- Decided starting colonists spawn on dry ground, and long searches run on a per-tick budget with colonists walking the best guess meanwhile. Built both.
- Decided how the server hosts its first map: the TOML config and its defaults, a key file made on first start, a dev setting for tickets, the longest-connected player controlling the map, snapshots after the next tick, and the rayon pool sized from the CPU count.
- Built the world server hosting one generated map: config and key file, joining and control, the map on the rayon pool, the network loop over the transport, and the binary. Tested with unit tests, in-process end-to-end tests over localhost, and tests of the real binary; benchmarked.
- Commands from the network are checked before they reach the sim (unknown terrain or colonists are refused).
- Checks login tickets: the account service's key in the config, the connection's proven key, and this server's key. An account joining again takes over its older connection's place.
- Decided how the world is saved: exactly (searches in progress included), rows per chunk and colonist with postcard records, every minute and on a clean stop, the saved world winning over the config, and the database optional.
- Built saving: the sim's save and load, the saver, the in-memory and PostgreSQL stores, saving in the server and the binary, and the dev configs. Tested with unit tests, a save-load determinism test, database tests, the binary saving and loading again, and benchmarks.
- Saves carry plants (save format version 2). Older saves are refused with a message to clear the world; `cargo make world-reset` clears the dev world.
- Saves carry stacks of items (save format version 3).
- Built work in the sim: marks, finding the nearest job by walking distance, reservations, mining and chopping, and priorities. Saves carry them (save format version 4). Benchmarked, including the worst case of idle colonists with nothing they can reach.
- Built hauling in the sim: stockpile zones, haul marks, loads, and stockpile room counted per region so colonists only look for hauls they can finish. Saves carry them (save format version 5). Benchmarked: the worst case, hauls with no room anywhere, costs no more than idle colonists without hauling.

## Next

- Review the decisions and summary.
- Get the account service's key from registration instead of the config; drop the dev setting from real deployments.
- Console commands, including a graceful stop on Windows from the console.
- Immediate saves for important events, once those events exist.
- Backups: the built-in command and scheduled backups.
- Several maps on the pool.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered runtime, worlds per process, simulation threading, ECS, tick rate, saving, and host admin. Wrote the summary.
- 2026-12-02: Answered thread assignment, database library, config format, admin powers, and backups.
- 2026-12-02: Answered thread pool library and developer mode visibility.
- 2026-12-02: Set up the world-server crate skeleton.
- 2026-12-02: Answered sim core questions and built the sim core.
- 2026-12-03: Answered colonist movement questions; built pathfinding and colonists.
- 2026-12-03: Answered hosting questions; the world server now hosts a generated map that players join over the network.
- 2026-12-03: Checked login tickets when players join.
- 2026-12-04: Answered saving questions; the world is now saved to PostgreSQL and loaded at startup.
- 2026-12-05: Built hauling and stockpiles in the sim, and benchmarked them.
