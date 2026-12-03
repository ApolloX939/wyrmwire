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
- Local maps are drawn with one texture per 32x32 chunk, one pixel per tile in its terrain's color, scaled up (the `MapView` node in the Rust extension). A changed chunk means one texture to redo. Art tiles will replace the colors later.
- A tile is 32 pixels across at 1x zoom.
- The map camera pans with WASD or the arrow keys and with middle-mouse drag, and zooms with the mouse wheel (or = and -) toward the cursor. These are input actions in the project settings, so they can be rebound.
- Colonists are drawn as colored circles with their names, moving smoothly between tiles; selected ones get a ring and show their path.
- Selecting and ordering work as in RimWorld: click selects a colonist, Shift-click adds or removes one, dragging a box selects several, and right-click sends the selection to a tile.
- Space pauses and 1, 2, and 3 set the speed. Like the camera controls, these are input actions that can be rebound.
- For now the client opens a dev view: a generated 250x250 map with 3 colonists, running the sim locally, with a small panel to see or type the seed, make a new map, see the terrain under the mouse, and see the speed and tick. It's temporary, until menus and networking exist.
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
