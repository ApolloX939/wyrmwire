# Plan: Map generation

Design: [docs/world/map-generation.md](../../docs/world/map-generation.md)

**Status:** In progress

## Done

- Decided maps are procedurally generated.
- Decided on a world map plus local maps, with caravans between them.
- Decided the host can set size, biome mix, resources, and danger.
- Decided local maps are generated on demand.
- Decided invited friends settle on adjacent tiles.
- Decided colonies can found outposts on other tiles.
- Wrote the summary in the Design section.
- Decided outposts are shielded like the main colony.
- Decided the minimum distance is 7 world tiles by default.
- Decided the world map can't be extended after creation.
- Decided the host picks the world and local map sizes.
- Rewrote the Design summary.
- Decided the host can change the minimum distance.
- Deferred the size presets to prototyping.

- Built local map generation in the sim (elevation and moisture noise, rules in `shared/data/mapgen.ron`), with a recorded-map test and a benchmark (about 19 ms for 250x250).
- Decided on mountains of rock walls and trees, both from noise, with the starting area kept clear.
- Built mountains (rock walls with rock floor around them), trees from their own noise, and a clear starting area. Trees are plants, on a layer over the terrain.

## Next

- Review the decisions and summary.
- During prototyping: set the world and local map size presets.
- Tune the generation numbers; add biomes and the world map.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered map source, structure, host settings, neighbors, outposts, and when local maps are generated. Wrote the summary.
- 2026-12-02: Answered outpost shielding, minimum distance, extending the map, and map sizes.
- 2026-12-02: Answered whether the host can change the minimum distance; deferred size presets.
- 2026-12-03: Answered local map generation questions and built it.
- 2026-12-04: Answered mountains and trees.
