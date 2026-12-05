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
- Local maps are drawn with one texture per 32x32 chunk, one pixel per tile in its plant's color if it has one, otherwise its terrain's, scaled up (the `MapView` node in the Rust extension). A changed chunk means one texture to redo. Art tiles will replace the colors later.
- A tile is 32 pixels across at 1x zoom.
- The map camera pans with WASD or the arrow keys and with middle-mouse drag, and zooms with the mouse wheel (or = and -) toward the cursor. These are input actions in the project settings, so they can be rebound.
- Colonists are drawn as colored circles with their names, moving smoothly between tiles; selected ones get a ring and show their path.
- Selecting and ordering work as in RimWorld: click selects a colonist, Shift-click adds or removes one, dragging a box selects several, and right-click sends the selection to a tile. Right-dragging at the destination draws a line to spread them along, showing the tile each will stand on.
- Stacks of items are drawn as squares in the item's color, with the count in the corner.
- Work is marked with a tool bar along the bottom (Mine, Chop, Cancel, Haul, then Stockpile and Remove stockpile): pick a tool, then drag a rectangle. The tool stays picked until right-click or Esc drops it. M, C, X, H, Z, and Shift+Z pick the tools; like the other keys, they're input actions that can be rebound. Tool keys match exactly, so Shift+Z doesn't also pick Stockpile. The map shows rock walls, trees, items with their counts, marked work, and stockpile zones.
- Each work type has a color: orange for mining, green for chopping, and blue for hauling. A tile marked for mining or chopping gets an outline in its color, and once work has started, a pie in its top-right corner, filling clockwise from 12 o'clock in the same color, with no outline. A stack marked for hauling gets a small blue dot in its top-left corner instead. Clutter is kept to a minimum.
- Stockpiles are drawn under the items: a faint blue tint over each tile, with a thin blue line along the zone's outside edges.
- A colonist carrying a load shows a small square in the item's color, with the count, at its top right.
- A waiting animation (`WaitingDots`) is ready for when something needs one: three marks in a row, each a dot or a tall bar, stepping through six frames. Nothing uses it yet.
- A selected colonist with a job shows the work under its name, in the work's color, and outlines the job's tile.
- The Work button opens the work window: a grid of colonists by work types. Cells are checkboxes, or with Numbered on, buttons showing the priority (1 to 4, or - for off): click for the next number, right-click for the one before. Online, a cell keeps what the player set for a moment, until the server's update shows it.
- Space pauses and 1, 2, and 3 set the speed. Like the camera controls, these are input actions that can be rebound.
- The Offline sandbox is the old dev view: a generated 250x250 map with 3 colonists, running the sim locally, with a small panel to see or type the seed, make a new map, drop 100 stone or wood in the middle of the screen, see what's under the mouse, and see the speed and tick.
- Connecting: the client signs in to the account service, gets a ticket, and joins a world server, then draws the map and colonists from the server's snapshot and tick updates and sends move orders, marks, and priorities. Without prediction yet, the online map shows the server's state as updates arrive, at the tick rate.
- Screens, built from Control nodes in GDScript: Login (username and password; log in, sign up, or recover with a code and a new password; an Offline sandbox button opens the local dev view), Recovery codes after sign-up (shown once, with a copy button and an "I've saved them" box to continue), World list (join, new recovery codes, log out), and Map (the server's map, with the world's name, tick, and connection state, and Leave).
- `client.toml` says where the account service is (address and Noise key) and lists worlds (name, address, key), until the world directory exists. It's read from the user folder (`user://client.toml`) first, then from the project (`res://client.toml`, set up for the dev services). A bad file shows its error on the login screen.
- The device has one Noise key pair, in a key file in the user folder, made on first run and used for whichever account logs in there (login makes it the account's key).
- The client runs the network on Godot's frame: a non-blocking UDP socket is polled in `_process` and drives the transport's sans-IO core, with no tokio and no extra threads. A `Connection` core in Rust handles the account and world links and hands events to a Godot node, which emits signals for the screens.
- If a world refuses the player or the connection drops, the client shows why and goes back to the world list. A ticket refused as expired is fetched again and retried once.
- Online, the pause and speed keys do nothing; the world's speed comes from the server's config until host admin tools exist.
- The last username is remembered in the user folder; passwords never are.
- The `NetClient` node (Rust) is the autoload `Net`, so the connection lasts across screens. It reads `client.toml`, makes the device key file (`user://device.key`) and the sockets on the first request, polls the connection each frame, and turns its events into signals. Signals carry the text to show; that text (for refusals, lockouts, and dropped connections) is written in Rust, where it's unit tested.
- `MapView` draws either a local map (the sandbox) or the world a `NetClient` is in (`follow`). Online, it keeps one sprite per chunk and redraws only the chunks a tick update changed, and sends move orders to the server.
- The scenes are `menu.tscn` (login, recovery codes, and the world list), `world.tscn` (the online map and its bar), and `sandbox.tscn`. The game opens on the menu. Being logged out (for example, by a login on another device) goes back to the login screen.
- The dev setup uses checked-in, dev-only keys (`dev/keys/`), so `res://client.toml` works with the dev services out of the box and the dev world checks real tickets.
- Accessibility settings planned from the start: UI scale, colorblind modes (and never relying on color alone), and key rebinding for every action.

## Design

```
Godot project (client/godot/)
  menu, world, sandbox scenes ..... GDScript
  GDExtension (client/extension) .. Rust (gdext)
     NetClient node (autoload Net)
       Driver: non-blocking UDP, polled each frame
         Connection: account and world links, sans-IO
           WorldState: the server's map, changed chunks
     MapView node: draws local or online maps
     prediction (sim crate, bevy_ecs), later
     embedded server for the tutorial, later
```

The client is a Godot 4 game with a Rust core. The Rust extension connects to the world server, runs the shared simulation locally to predict what happens next, and hands Godot what to draw. Godot scenes and GDScript build the screens around it: menus, the HUD, the codex, and admin tools. Players look down on a clean, illustrated 2D world and switch between the world map and their colony and outposts. The same client starts an embedded server for the tutorial.

## Open questions

None for now.
