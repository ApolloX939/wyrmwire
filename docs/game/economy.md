# Economy and resources

What colonies gather, make, use, and trade.

Plan: [plans/game/economy.md](../../plans/game/economy.md)

## Decided

- Resources are physical items, as in RimWorld. They're hauled, stored in stockpiles, crafted into other things, and can spoil or be stolen.
- Four resource groups: basic materials (wood, stone, metal ores, cloth, leather), food (crops, meat, foraged food, cooked meals), magical materials (mana crystals, enchanted herbs, dragon scales, other reagents), and tech materials (components, salvaged scrap, wire, fuel).
- Power and mana are two separate networks. Machines run on power through wires; magic runs on mana through ley lines or conduits. Special buildings convert one into the other, at a loss.
- Colonies trade with AI factions (visiting traders, and caravans to settlements) and with each other.
- There is a currency as well as barter.
- Players can trade live when both are online. A player can also set up a trade post that others can trade with any time, even while its owner is offline.
- Production chains sit between RimWorld depth (raw, processed, finished) and something deeper, with intermediate parts in the style of Factorio or Oxygen Not Included.

## Design

Everything a colony owns is a real object in the world: chopped wood waiting to be hauled, steel in a stockpile, a meal that will spoil if left out. Colonists turn raw materials into goods through production chains, some short and some with several intermediate steps. Two energy networks run the colony, power through wires for machines and mana through ley lines for magic, and converters let a colony trade one for the other at a cost. Colonies buy and sell with coin or barter, with AI traders and with each other, live or through trade posts that stay open while their owners are away.

## Open questions

- Which production chains are short (RimWorld depth) and which are deeper? For example, are high-end magic-machine items the deep ones?
- What is the currency, and does each AI faction use the same one?
- Can trade posts be raided? (Offline colonies are shielded from players, per the [concept](concept.md).)
- How do magical and tech materials link to the [living environment](../world/environment.md) (for example, mana crystals growing in magical regions, scrap found in tech-blighted regions)?
- How do power and mana get generated (generators, fuel, mana wells, ley-line nexuses)?
