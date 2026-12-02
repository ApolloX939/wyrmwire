# Core gameplay loop

What players do in a session and over the life of a colony.

Plan: [plans/game/gameplay-loop.md](../../plans/game/gameplay-loop.md)

## Decided

- Colonists act on their own, following job priorities, zones, and build and research orders the player sets. The player can take direct control of any colonist at any time, then release them back to acting on their own.
- Game time runs continuously on the server. The server host picks the speed, can change it at any time, and can pause the whole world.
- There is no final goal. Colonies grow open-ended; players set their own goals.
- Joining a world always means founding a new colony on the map. A new colony must be a minimum distance from other players' colonies.
- An invite code from a friend lowers that minimum distance, but only to that friend, so the two can be true neighbors.
- A colony is wiped out when it has no free colonists: every colonist is dead, captured, or has left. The colony is lost and the player starts a new one.
- A wiped-out colony's buildings decay into ruins over time. Its items stay where they are, and anyone can scavenge them. After a long while, nature slowly reclaims the ruins ([living environment](../world/environment.md)).
- On login, a player first sees a summary report of what happened while they were away (totals and highlights, such as resources gained or lost, injuries, and completed work), followed by the event log.

## Design

A player logs in to a colony that kept working while they were away. A summary report shows what happened, then they adjust priorities, place buildings and zones, queue research, and take direct control of colonists when they need to: in a fight, for an urgent job, or just because they want to. Then they log out and the colony carries on. There is no win condition; players set their own goals in an open-ended world.

## Open questions

None for now.
