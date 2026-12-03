# Map generation

How the world's maps are made and structured.

Plan: [plans/world/map-generation.md](../../plans/world/map-generation.md)

## Decided

- Maps are procedurally generated when the host creates the world.
- The world has two levels, as in RimWorld: a world map of tiles or regions, and a detailed local map for each place that is settled or visited. Colonies travel between local maps by caravan.
- When generating a world, the host can set its size, the biome mix (ordinary, magical, tech-blighted, and dragon lands), how rich or scarce resources are, and how dangerous it is (creatures, AI factions, and hostility).
- The world map is generated up front. Each local map is generated in detail when it's first visited or settled.
- Each colony has its own local map. A friend invited with an invite code settles on an adjacent world tile, so the two are true neighbors ([gameplay loop](../game/gameplay-loop.md)).
- Colonies can found outposts (mines, farms, trade posts) on other tiles.

## Design

The host creates a world by choosing its size, biome mix, resource richness, and danger, and the game generates a world map to match. Players settle on tiles of that map, each colony on its own detailed local map, generated the first time someone goes there. Friends who join by invite settle on the tile next door. As colonies grow, they send caravans across the world map and found outposts on other tiles for mining, farming, or trade.

## Open questions

- Are outposts shielded from players while their owner is offline, like the main colony?
- How big is a world map (in tiles) for 2 to 8 players, and how big is a local map?
- Is the minimum distance between colonies measured in world tiles?
- Can the host regenerate or extend the world map after creation?
