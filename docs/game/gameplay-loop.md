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
- The first work types are Mining, Chopping, and Hauling, in that fixed order. Mining a marked rock wall turns it into rock floor and drops stone; chopping a marked tree removes it and drops wood; hauling carries a stack to the nearest stockpile tile with room.
- Work is marked on the map: Mine marks rock walls, Chop marks trees, Haul marks stacks of items outside stockpiles, and Cancel clears marks. A mark only goes on something it fits.
- Only stacks marked for hauling get hauled. Items dropped by work are marked for hauling where they land, unless they land in a stockpile. When work drops items onto a stack, the whole stack gets the mark.
- A hauling colonist picks up a stack, then tops up from other stacks of the same item within 5 steps of the first, carrying up to 75 items. It takes the load to the nearest stockpile tile with room; if the load doesn't all fit, it fills that tile and goes on to the next one. With no stockpile room anywhere, or if a move order interrupts it, it puts the load down where it stands, marked for hauling again.
- An idle colonist takes the nearest job, by walking distance, of its most urgent work type it can reach, and works it from any of the 8 tiles around it. A job is reserved while one colonist works on it, so two never take the same one.
- Amounts are placeholders in the data files, to tune later: a wall takes 10 seconds to mine and gives 20 stone; a tree takes 8 seconds to chop and gives 25 wood.
- Work done on a job stays with the job, not the colonist. If the finished work's items have no room nearby, the job is left for later with its work kept, and any colonist tries it again about 5 seconds later.
- Work priorities are set in a work tab: a grid of colonists by work types. By default each cell is a checkbox, and a colonist does its checked work types in the fixed order. A separate checkbox switches the grid to numbered priorities, 1 to 4 (1 first), where checked cells start at 3; switching back keeps the numbers. New colonists have every work type checked.
- A move order interrupts a colonist's work; once it arrives, it goes back to working on its own. Holding a colonist in place comes with direct control.
- Ordered colonists don't stack up: each gets its own tile, the target or the nearest free one. Dragging at the destination draws a line, and the selected colonists spread evenly along it, one per tile, matched so their paths don't cross.

## Design

A player logs in to a colony that kept working while they were away. A summary report shows what happened, then they adjust priorities, place buildings and zones, queue research, and take direct control of colonists when they need to: in a fight, for an urgent job, or just because they want to. Then they log out and the colony carries on. There is no win condition; players set their own goals in an open-ended world.

## Open questions

None for now.
