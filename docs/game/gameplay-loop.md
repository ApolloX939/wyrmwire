# Core gameplay loop

What players do in a session and over the life of a colony.

Plan: [plans/game/gameplay-loop.md](../../plans/game/gameplay-loop.md)

## Decided

- Colonists act on their own, following job priorities, zones, and build and research orders the player sets. The player can take direct control of any colonist at any time, then release them back to acting on their own.
- Game time runs continuously on the server. The server host picks the speed.
- There is no final goal. Colonies grow open-ended; players set their own goals.
- Joining a world always means founding a new colony on the map. A new colony must be a minimum distance from other players' colonies.
- An invite code from a friend lets a new player found their colony near that friend.
- If a colony is wiped out, it's lost and the player starts a new colony.

## Design

A player logs in to a colony that kept working while they were away. They see what happened, adjust priorities, place buildings and zones, queue research, and take direct control of colonists when they need to: in a fight, for an urgent job, or just because they want to. Then they log out and the colony carries on. There is no win condition; players set their own goals in an open-ended world.

## Open questions

- Can the host change the speed while the world is running, and can the world be paused (for example, when everyone agrees)?
- Does an invite code place the new colony closer than the usual minimum distance, or just choose a spot near the friend that still respects it?
- When a colony is wiped out, does anything remain in the world (ruins, items, surviving creatures)?
- Is "wiped out" only when every colonist is dead, or also when they've all left or been captured?
- What does a player see on login to catch up on what happened while they were away?
