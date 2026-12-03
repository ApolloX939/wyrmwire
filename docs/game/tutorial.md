# Tutorial and single-player

The single-player intro that teaches the game.

Plan: [plans/game/tutorial.md](../../plans/game/tutorial.md)

## Decided

- Single-player exists only as an intro/tutorial.
- The tutorial is a guided colony: a small, scripted single-player colony with step-by-step goals that teach each system.
- It teaches colony basics (priorities, direct control, building, zones, hauling, food), magic and machines (power and mana networks, research, spells, crafting), and combat (drafting, cover, defenses, injuries).
- It has light story framing: a short intro and a few lore moments, such as finding a crash site, that add the player's first [codex](../world/story.md) entries.
- The tutorial is optional. It's offered on first launch, and players can skip it.
- Multiplayer isn't taught in the tutorial. Players learn it from in-game tips that appear the first time they meet each multiplayer feature (invite codes, trade posts, war and peace), and from help pages.

## Design

On first launch, players are offered a short guided colony. Step by step, it walks them through running a colony, using magic and machines together, and surviving a fight, with a light touch of story that starts their codex. Players who'd rather jump in can skip it. Multiplayer features are explained as players meet them, through tips and help pages.

## Open questions

- Does the tutorial run entirely on the player's machine, or start a private local server behind the scenes? (Left to the [architecture](../tech/architecture.md) topic.)
- How long should the tutorial take?
- Can a player replay the tutorial later?
