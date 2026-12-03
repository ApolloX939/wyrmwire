# Client

The game client players run.

Plan: [plans/tech/client.md](../../plans/tech/client.md)

## Decided

- Godot with Rust.
- Uses the latest stable Godot 4 release when work starts, with gdext (godot-rust's GDExtension binding). The exact versions get checked and pinned at setup.
- Rust handles networking, prediction, and anything that touches the simulation, through the shared simulation crate ([architecture](architecture.md)). GDScript handles menus, UI glue, and quick scene scripts.
- Supported platforms: Windows and Linux.
- The game is 2D top-down, as in RimWorld.
- The art style is clean and illustrated: simple, flat, readable shapes, as in RimWorld.
- The world map and local maps are separate views. The world map view handles caravans, outposts, and travel; the local map view shows a colony or outpost. Players switch between them.
- A player with several maps (a colony plus outposts) sees one map at a time and switches between them with tabs or a list.

## Design

```
Godot project (godot/)
  scenes, UI, menus ............ GDScript
  GDExtension (crates/client) .. Rust (gdext)
     networking (protocol crate)
     prediction (sim crate, bevy_ecs)
     embedded server for the tutorial
```

The client is a Godot 4 game with a Rust core. The Rust extension connects to the world server, runs the shared simulation locally to predict what happens next, and hands Godot what to draw. Godot scenes and GDScript build the screens around it: menus, the HUD, the codex, and admin tools. Players look down on a clean, illustrated 2D world and switch between the world map and their colony and outposts. The same client starts an embedded server for the tutorial.

## Open questions

- Does an online player's whole holding (colony and outposts) run at full detail, or only the map they're viewing? ([architecture](architecture.md) says maps with an online player run at full detail.)
- Which UI approach: Godot's built-in Control nodes, or something else?
- Are there accessibility settings to plan for early (UI scale, colorblind modes, key rebinding)?
