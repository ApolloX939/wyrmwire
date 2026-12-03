# Plan: Build, tooling, and CI

Design: [docs/tech/tooling.md](../../docs/tech/tooling.md)

**Status:** In progress

## Done

- Decided on GitHub Actions.
- Decided CI runs format, lint, tests, and a dependency audit, with no builds for now.
- Decided on four kinds of tests, with depth chosen per topic or milestone.
- Decided hosts build the server and account service from source for now.
- Decided on a docker-compose dev stack and pre-commit checks.
- Wrote the summary in the Design section.
- Decided CI runs on Windows and Linux.
- Decided pre-commit checks are a hook script in the repo.
- Decided to pin the Rust toolchain and the Godot version.
- Decided on cargo-make as the task runner.
- Rewrote the Design summary.
- Added the pre-commit hook (`.githooks/pre-commit`) with a cSpell check of staged files, and `.vscode/settings.json` with US English and the project word list.
- Added database tests: `cargo make test-db` locally, and a Linux CI job with a PostgreSQL service.
- Pinned Rust 1.100.1 and Godot 4.7.2.
- Added cargo-make tasks, the docker-compose dev stack (PostgreSQL 19), fmt and clippy in the pre-commit hook, the CI workflow, and cargo-deny.

## Next

- Review the decisions and summary.
- Later: decide how client builds are distributed, then revisit CI builds.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered CI service, CI checks, testing approach, server distribution, client distribution (deferred), and local tooling. Wrote the summary.
- 2026-12-02: Answered CI OSes, pre-commit setup, version pinning, and task runner.
- 2026-12-02: Added the pre-commit spell check and the workspace cSpell settings.
- 2026-12-02: Set up the toolchain pin, cargo-make tasks, dev stack, CI workflow, and dependency audit.
- 2026-12-02: Added database tests: the `test-db` task and a CI job with PostgreSQL. Allowed Zlib for `foldhash` only.
- 2026-12-02: Allowed Zlib for all crates (bevy_ecs uses slotmap). Added sim determinism tests and criterion benchmarks (`cargo make bench`).
