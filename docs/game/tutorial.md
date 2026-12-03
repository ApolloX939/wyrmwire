# Tutorial and single-player

The single-player intro that teaches the game.

Plan: [plans/game/tutorial.md](../../plans/game/tutorial.md)

## Decided

- Single-player exists only as an intro/tutorial.
- The tutorial is a guided colony: a small, scripted single-player colony with step-by-step goals that teach each system.
- It's split into three short chapters of about 15 to 20 minutes each:
  1. Colony basics: priorities, direct control, building, zones, hauling, food.
  2. Magic and machines: power and mana networks, research, spells, crafting.
  3. Combat: drafting, cover, defenses, injuries.
- The first chapter comes first. After that, the other chapters can be played in any order.
- Any chapter can be replayed later.
- It has light story framing: a short intro and a few lore moments, such as finding a crash site, that add the player's first [codex](../world/story.md) entries.
- The tutorial is optional. It's offered on first launch, and players can skip it.
- Multiplayer isn't taught in the tutorial. Players learn it from in-game tips that appear the first time they meet each multiplayer feature (invite codes, trade posts, war and peace), and from help pages.

## Design

On first launch, players are offered a short guided colony in three chapters. Step by step, they learn to run a colony, then use magic and machines together and survive a fight, in either order, with a light touch of story that starts their codex. Players who'd rather jump in can skip it, and anyone can come back to replay a chapter. Multiplayer features are explained as players meet them, through tips and help pages.

## Open questions

- Does the tutorial run entirely on the player's machine, or start a private local server behind the scenes? (Left to the [architecture](../tech/architecture.md) topic.)
