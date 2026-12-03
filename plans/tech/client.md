# Plan: Client

Design: [docs/tech/client.md](../../docs/tech/client.md)

**Status:** In progress

## Done

- Decided on the latest stable Godot 4 with gdext.
- Decided Rust handles logic and GDScript handles UI.
- Decided on Windows and Linux.
- Decided on a 2D top-down view with a clean, illustrated art style.
- Decided on separate world map and local map views.
- Decided players switch between their maps one at a time.
- Wrote the summary and diagram in the Design section.
- Decided only the viewed map runs at full detail (updated the architecture and server docs to match).
- Decided on Godot Control nodes for UI.
- Decided to plan UI scale, colorblind modes, and key rebinding from the start.

## Next

- Review the decisions and summary.
- At setup: check and pin the current Godot 4 and gdext versions.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered view, Godot version and binding, Rust and GDScript split, platforms, map views, multiple maps, and art style. Wrote the summary.
- 2026-12-02: Answered full-detail scope, UI approach, and accessibility.
