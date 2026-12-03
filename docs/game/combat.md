# Combat

How fights work.

Plan: [plans/game/combat.md](../../plans/game/combat.md)

## Decided

### Style

- Combat is RimWorld-style: real time, small numbers, cover, line of sight, hit chances per shot, and injuries by body part. Drafted colonists take direct orders.
- Colonists do all the fighting, backed up by tamed creatures, constructs, summons, and defenses ([factions and units](factions-and-units.md)).

### Magic and machines

- Colonists cast combat spells, such as fire, shields, and healing.
- Weapons range from melee and bows to guns and energy weapons.
- Turrets (machine) and wards (magic) defend the colony on their own.
- Magic and machines counter each other. For example, an EMP-like spell can disable machines, and machines can disrupt spells.
- Spell power comes from two sources: each caster's own energy pool for small spells, and the colony's mana network or carried reagents for big ones. A caster's personal pool recovers faster near home. This gives defenders an edge and keeps attacking costly.

### Player-vs-player

- PvP needs mutual agreement: both players must agree to be at war with each other. No one can be forced into PvP.
- Fights happen only while both players are online ([concept](concept.md)).
- If a player logs out during a fight, the fight continues with their colonists acting on their own. The colony's offline shield goes up only once the fight ends.
- A winning attacker can loot items and resources, capture colonists, damage or destroy buildings, and wipe out the colony if every colonist falls.

## Design

Fights are small and tactical, in the RimWorld style: colonists take cover, trade shots and spells, and suffer real injuries. Swords, guns, spells, turrets, and wards all share the field, and each side's magic and machines can be turned against the other's. Casters recover faster on home ground, so defending is easier than attacking. Player-vs-player fights happen only between players who have both agreed to war and are both online. Logging out doesn't stop a fight already underway. The stakes are real: an attacker can loot, take prisoners, wreck buildings, or end a colony entirely.

## Open questions

- How does a war end? Can either player end it, or must both agree to peace?
- Is there a warning period between agreeing to war and the first attack?
- When a fight continues after the owner logs out, when does it count as over (attackers leave, a time limit, one side defeated)?
- What can be done with captured colonists (recruit, ransom, release, trade)?
