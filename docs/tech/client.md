# Client

The game client players run.

Plan: [plans/tech/client.md](../../plans/tech/client.md)

## Decided

- Godot with Rust.
- Uses Godot 4.7.2 (pinned in `client/godot/GODOT_VERSION`) with gdext, the `godot` crate 0.5.6 built against the Godot 4.7 API (`api-4-7` feature).
- The Rust extension is `client/extension` (crate `wyrmwire-client`); the Godot project is `client/godot`, which loads it through `wyrmwire.gdextension`.
- Rust handles networking, prediction, and anything that touches the simulation, through the shared simulation crate ([architecture](architecture.md)). GDScript handles menus, UI glue, and quick scene scripts.
- Supported platforms: Windows and Linux.
- The game is 2D top-down, as in RimWorld.
- The art style is clean and illustrated: simple, flat, readable shapes, as in RimWorld.
- The world map and local maps are separate views. The world map view handles caravans, outposts, and travel; the local map view shows a colony or outpost. Players switch between them.
- A player with several maps (a colony plus outposts) sees one map at a time and switches between them with tabs or a list.
- Only the map a player is viewing runs at full detail on the server. Their other maps use the coarse update, and catch up when the player switches to them ([architecture](architecture.md)).
- The UI uses Godot's built-in Control nodes, with themes.
- Accessibility settings planned from the start: UI scale, colorblind modes (and never relying on color alone), and key rebinding for every action.

## Design

```
Godot project (client/godot/)
  scenes, UI, menus ............... GDScript
  GDExtension (client/extension) .. Rust (gdext)
     networking (protocol crate)
     prediction (sim crate, bevy_ecs)
     embedded server for the tutorial
```

The client is a Godot 4 game with a Rust core. The Rust extension connects to the world server, runs the shared simulation locally to predict what happens next, and hands Godot what to draw. Godot scenes and GDScript build the screens around it: menus, the HUD, the codex, and admin tools. Players look down on a clean, illustrated 2D world and switch between the world map and their colony and outposts. The same client starts an embedded server for the tutorial.

## Open questions

None for now.
