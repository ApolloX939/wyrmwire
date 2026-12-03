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

## Next

- Review the decisions and summary.
- Run maps on the rayon pool in the world server.
- Check command contents (such as terrain ids) before they reach the sim, once commands come from the network.
- Make long pathfinding cheaper: a long path on a 250x250 map takes about 14 ms and an unreachable target on 400x400 about 47 ms, against a 16.7 ms tick at 3x.
- Decide where starting colonists may spawn (they can start in shallow water now).

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered runtime, worlds per process, simulation threading, ECS, tick rate, saving, and host admin. Wrote the summary.
- 2026-12-02: Answered thread assignment, database library, config format, admin powers, and backups.
- 2026-12-02: Answered thread pool library and developer mode visibility.
- 2026-12-02: Set up the world-server crate skeleton.
- 2026-12-02: Answered sim core questions and built the sim core.
- 2026-12-03: Answered colonist movement questions; built pathfinding and colonists.
