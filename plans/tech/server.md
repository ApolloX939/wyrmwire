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

## Next

- Review the decisions and summary.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered runtime, worlds per process, simulation threading, ECS, tick rate, saving, and host admin. Wrote the summary.
- 2026-12-02: Answered thread assignment, database library, config format, admin powers, and backups.
- 2026-12-02: Answered thread pool library and developer mode visibility.
- 2026-12-02: Set up the world-server crate skeleton.
