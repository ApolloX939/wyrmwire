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
- Set up the client: Godot 4.7.2 project in client/godot, Rust extension (godot 0.5.6, api-4-7) in client/extension, with a headless smoke test.

- Decided chunk textures for drawing, 32-pixel tiles, camera controls, and a dev view at startup.
- Built the dev view: `MapView` generates and draws a map, with a pan-and-zoom camera and a seed panel. The smoke test checks the map is drawn.

- Decided RimWorld-style selection and orders, and speed keys.
- Built colonists in the dev view: drawn with names and paths, selected by click, Shift-click, or box, ordered by right-click, with speed keys. The smoke test checks they spawn and walk.

- Decided how the client connects: login to playing in one milestone, client.toml in the user folder then the project, one device key, the network polled on Godot's frame, back to the world list on a refusal or drop, speed keys off online, and checked-in dev keys.
- Added client.toml and the dev keys; the dev world now checks real tickets.
- Built connecting and playing online: the sans-IO `Connection` and the UDP `Driver`, the client's copy of the world (`WorldState`), the `NetClient` node, `MapView`'s online mode, and the menu, world, and sandbox screens. Tests: Rust unit tests, in-process end-to-end tests against the real services, the headless smoke test, a headless online test against the dev services (`cargo make godot-online`), and benchmarks.
- Decided line moves by right-dragging, the work tool bar, and the work tab.
- Built line moves: right-drag shows where each colonist will stand and sends the order. The smoke and online tests check them.
- Trees are drawn in their color, and the tile readout names a tile's plant too.
- Stacks of items are drawn with their counts; the sandbox can drop stone and wood.
- Decided the tool keys (M, C, X), the bottom tool bar and work window, showing jobs only for selected colonists, and how marks look (outlines and progress pies in each work type's color).
- Built the work tools, mark and progress drawing, jobs on selected colonists, and the work window, in the sandbox and online. The smoke test drives the tool bar and the grid; the online test marks, clears, and sets a priority on the dev world.
- Decided the hauling and stockpile keys (H, Z, Shift+Z), the stockpile look (a faint blue tint with a thin edge), haul marks as a small blue corner dot, and loads shown on colonists. Took the dots-and-bars sketch as a waiting animation for later.
- Built the Haul, Stockpile, and Remove stockpile tools, stockpile and haul-mark drawing, carried loads, and the `WaitingDots` node. The smoke test hauls into a stockpile and checks the keys and the animation; the online test adds and removes a stockpile tile.

## Next

- Review the decisions and summary.
- Prediction, so the online map moves smoothly between ticks.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered view, Godot version and binding, Rust and GDScript split, platforms, map views, multiple maps, and art style. Wrote the summary.
- 2026-12-02: Answered full-detail scope, UI approach, and accessibility.
- 2026-12-02: Set up the Godot project and Rust extension; pinned Godot 4.7.2 and godot 0.5.6.
- 2026-12-03: Answered map drawing questions; built the map view, camera, and dev panel.
- 2026-12-03: Answered colonist control questions; built colonist drawing, selection, orders, and speed keys.
- 2026-12-03: Answered how the client connects; added client.toml and the dev keys.
- 2026-12-03: Built connecting and playing online, with the menu and world screens.
- 2026-12-04: Answered the work tools, the work tab, and line moves.
- 2026-12-04: Answered tool keys, layout, job display, and the look of marks; built the work tools and the work window.
- 2026-12-05: Answered hauling and stockpile tools and their look; built them and the waiting animation.
