# Factions and units

The people, beings, and groups in the world: player colonists and AI factions.

Plan: [plans/game/factions-and-units.md](../../plans/game/factions-and-units.md)

## Decided

### Player colonies

- Players don't pick a faction. Everyone shares the same core, but picks a starting background when founding a colony (like RimWorld's scenarios). The background changes the starting colonists, gear, and a few bonuses.
- Magic and machines mix freely. Any colony can use any combination, and combining them is encouraged.
- Colonist control follows the [gameplay loop](gameplay-loop.md): colonists act on priorities, and the player can take direct control of any colonist at any time.

### Colonists

- Colonists can be humans, fantasy races, or constructs (golems, automatons, robots). Constructs have different needs, such as power and repair instead of food and sleep.
- Tamed creatures can work or fight for the colony. They aren't full colonists, but they're part of the colony.
- Fantasy races are classic ones, given a Wyrmwire twist: elves, dwarves, orcs, gnomes, and halflings.
- Colonists do all the fighting, as in RimWorld: they're drafted when needed, helped by tamed creatures, constructs, summons, and defenses. There are no dedicated soldier units.
- Young dragons (hatchlings and juveniles) can be tamed and raised. Adult dragons can never be tamed. Taming needs a discovery plus a fusion project in the [research tree](research-tree.md).
- Colonists have skills that improve with use, personality traits, needs and mood (low mood can cause breakdowns), and health tracked by body part (injuries, illness, and magic or mechanical prosthetics).

### Gaining colonists

- Wanderers arrive and ask to join.
- Prisoners can be recruited.
- Colonists can have children, who grow up.
- Constructs can be built.
- Beings can be summoned by magic, but only for a while. How long depends on the spell's level: a minor spell's summon lasts only that day, and higher-level spells summon longer-lasting beings. This makes summoning a ritual rather than a way to grow the colony permanently. No spell, however powerful, makes a summon permanent.

### AI factions

- Peaceful settlements: towns and traders to trade with, ally with, or anger.
- Raiders: hostile groups that attack colonies.
- Magic orders: mage guilds, cults, or druid circles with their own goals.
- Machine collectives: rogue automatons, old AI systems, or tech guilds.
- Each AI faction has a standing with each colony, from hostile to allied, changed by trade, gifts, raids, and quests. AI factions have fixed relations with each other.

## Design

There are no fixed player factions. Every colony starts from the same core plus a chosen background, and freely mixes magic and machines. Colonists are RimWorld-style people (humans; elves, dwarves, orcs, gnomes, and halflings; and constructs), each with skills, traits, needs, mood, and detailed health. Colonists do all the fighting, backed up by tamed creatures (even young dragons), constructs, summons, and defenses. A colony grows through wanderers, recruited prisoners, births, and built constructs. Magic can summon extra help for a time, longer for more powerful spells, but never permanently. Around the colonies, AI settlements, raiders, magic orders, and machine collectives each keep a standing with every colony that rises and falls with how the colony treats them.

## Open questions

- What is each race's Wyrmwire twist? (Belongs in [setting](../world/setting.md).)
- Which starting backgrounds exist? (Content list, deferred until races, research, and economy are designed.)
