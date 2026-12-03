# Plan: Architecture overview

Design: [docs/tech/architecture.md](../../docs/tech/architecture.md)

**Status:** In progress

## Done

- Decided on an authoritative server with client-side prediction.
- Decided on a shared simulation crate.
- Decided the tutorial runs on an embedded server.
- Decided on a monorepo with one Cargo workspace.
- Decided on a central account service for accounts and codexes.
- Decided worlds run on a standalone, self-hosted server.
- Decided full-detail simulation for online players' maps, coarse simulation with catch-up for everything else.
- Decided world state is stored in PostgreSQL, with dockerized setups preferred.
- Wrote the summary and diagrams in the Design section.
- Decided the coarse update is an aggregate model, and catch-up applies its results.
- Decided visitors can enter an offline colony's map, which switches it to full detail.
- Decided the tutorial keeps state in memory only.
- Decided the account service also provides a world directory, version checks, and a friends list.
- Decided a visited map drops back to coarse once activity settles after the last visitor leaves.
- Deferred the coarse update rate to prototyping (as a server setting).
- Set up the workspace with the by-role layout (world-server, account-service, client, shared).

## Next

- Review the decisions and summary.
- During prototyping: tune the coarse update rate.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered authority, shared code, tutorial hosting, repo layout, accounts, hosting, simulation scope, and storage. Wrote the summary.
- 2026-12-02: Answered coarse update, catch-up, visiting offline colonies, tutorial storage, and account service features.
- 2026-12-02: Answered when a visited map drops back to coarse; deferred the coarse update rate.
- 2026-12-02: Client topic changed full detail to the viewed map only; updated this doc.
- 2026-12-03: Set up the Cargo workspace and Godot project in the by-role layout; updated the repo layout in the doc.
