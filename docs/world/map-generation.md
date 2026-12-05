# Map generation

How the world's maps are made and structured.

Plan: [plans/world/map-generation.md](../../plans/world/map-generation.md)

## Decided

- Maps are procedurally generated when the host creates the world.
- The world has two levels, as in RimWorld: a world map of tiles or regions, and a detailed local map for each place that is settled or visited. Colonies travel between local maps by caravan.
- When generating a world, the host can set its size, the biome mix (ordinary, magical, tech-blighted, and dragon lands), how rich or scarce resources are, and how dangerous it is (creatures, AI factions, and hostility).
- The world map is generated up front. Each local map is generated in detail when it's first visited or settled.
- The host picks the world map size and the local map size when creating the world. The world map can't be extended afterward.
- Each colony has its own local map.
- Colonies must be at least 7 world tiles apart by default. The host can change this distance as a world setting.
- The size presets (world map in tiles, local maps in cells) will be set during prototyping, once performance is measured. A friend invited with an invite code settles on an adjacent world tile, so the two are true neighbors ([gameplay loop](../game/gameplay-loop.md)).
- Local maps are made from two noise fields, elevation and moisture (fractal Perlin noise from the `noise` crate). Elevation bands give deep water, shallow water, sand shores, land, rock floor, and rock walls on the highest ground; on land, moisture picks grass or soil. A third noise field places trees: on grass and soil, each tile gets a tree by chance, a small chance outside forests and a larger one inside them. The starting area, a circle in the middle of the map where the first colonists arrive, gets no trees, and its rock walls become rock floor. The bands and noise settings are in `shared/data/mapgen.ron`, with placeholder numbers until prototyping.
- The noise uses floats. Local maps are generated once, on the server, and saved, so they don't need to match bit for bit across machines. A test records the map for one seed, which shows in CI whether Windows and Linux agree anyway.
- Colonies can found outposts (mines, farms, trade posts) on other tiles. Outposts follow the same rules as the main colony, including the offline shield.
- Local maps have mountains: rock walls, which block movement, on the highest ground, with rock floor around them. Trees grow on grass and soil, placed by their own noise and denser in forests; they block movement until chopped. Trees are plants, which sit on top of the ground (`shared/data/plants.ron`), not terrain, so the ground under them stays. The starting area is kept clear of both.

## Design

The host creates a world by choosing its size, local map size, biome mix, resource richness, and danger, and the game generates a world map to match. Players settle on tiles of that map, each colony on its own detailed local map, generated the first time someone goes there. Colonies start at least 7 tiles apart (the host can change this), but friends who join by invite settle on the tile next door. As colonies grow, they send caravans across the world map and found outposts on other tiles for mining, farming, or trade, protected by the same rules as the colony itself. The world's size is fixed once created.

## Open questions

None for now. The size presets are deferred to prototyping.
