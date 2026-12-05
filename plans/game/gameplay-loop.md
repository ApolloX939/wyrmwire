# Plan: Core gameplay loop

Design: [docs/game/gameplay-loop.md](../../docs/game/gameplay-loop.md)

**Status:** In progress

## Done

- Decided colonist control: priorities, plus direct control of any colonist at any time.
- Decided time runs continuously at a speed the host picks.
- Decided progression is open-ended, with no final goal.
- Decided joining: always a new colony, a minimum distance from others; an invite code places it near a friend.
- Decided a wiped-out colony is lost and the player starts over.
- Wrote the loop summary in the Design section.
- Decided the host can change speed and pause at any time.
- Decided invite codes lower the minimum distance to the inviting friend only.
- Decided "wiped out" means no free colonists, and that ruins and loot remain.
- Decided the login catch-up is a summary report followed by the event log.
- Decided the first jobs (mining, chopping, hauling), work priorities (checkboxes, with numbered priorities as an option), how move orders and work interact, and how ordered colonists spread out.
- Decided chopping times and yields, where a colonist stands to work, what happens when items have no room, and that the nearest job is by walking distance. Built marks, jobs with reservations, and priorities in the sim, on the network, and in saves.
- Decided how hauling works: only marked stacks (work drops mark themselves), loads of up to 75 topped up within 5 steps, filling one stockpile tile then the next, and putting the load down when interrupted. Built it in the sim, on the network, and in saves.
- Built colonists working on their own: they mine, chop, and haul marked work by their priorities, and players mark work, set stockpiles, and set priorities in the client, alone or online.

## Next

- Review the decisions and summary.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered control, time, goals, joining, and losing. Wrote the summary.
- 2026-12-02: Answered invite distance, speed and pause, ruins, wipe-out rule, and login catch-up.
- 2026-12-04: Answered the first jobs, priorities, and move-order spreading.
- 2026-12-04: Answered the work details; colonists now mine and chop marked work on their own (no client tools yet).
- 2026-12-04: Players can now mark work and set priorities in the client.
- 2026-12-05: Answered how hauling works; colonists now haul marked stacks to stockpiles (no client tools yet).
- 2026-12-05: Players can now haul and set up stockpiles in the client. Colonists working on their own is done.
