# Economy and resources

What colonies gather, make, use, and trade.

Plan: [plans/game/economy.md](../../plans/game/economy.md)

## Decided

- Resources are physical items, as in RimWorld. They're hauled, stored in stockpiles, crafted into other things, and can spoil or be stolen.
- Four resource groups: basic materials (wood, stone, metal ores, cloth, leather), food (crops, meat, foraged food, cooked meals), magical materials (mana crystals, enchanted herbs, dragon scales, other reagents), and tech materials (components, salvaged scrap, wire, fuel).
- Magical and tech materials come mostly from matching regions: mana crystals and reagents are richest in magical regions, scrap and components in tech-blighted regions, and dragon materials in dragon lands. Small amounts turn up elsewhere. See the [living environment](../world/environment.md).
- Power and mana are two separate networks. Machines run on power through wires; magic runs on mana through ley lines or conduits. Special buildings convert one into the other, at a loss.
- Power comes from fuel generators (burning wood, coal, or fuel) and natural sources (wind, water, solar, geothermal), whose output varies with weather and season.
- Mana comes from wells built on ley lines or nexuses, whose output depends on location and time (night, moons), and from consuming mana crystals or other reagents.
- Colonies trade with AI factions (visiting traders, and caravans to settlements) and with each other.
- There is one world currency, used everywhere, as well as barter. It's the skybit, a tiny cube of sky-metal minted from metal salvaged from the crash ([setting](../world/setting.md)).
- Players can trade live when both are online. A player can also set up a trade post that others can trade with any time, even while its owner is offline.
- Players can never attack trade posts. AI raiders and events can.
- Production chains start short (RimWorld depth: raw, processed, finished) and grow deeper with research, with intermediate parts in the style of Factorio or Oxygen Not Included. See the [research tree](research-tree.md).
- Items lie on the ground in stacks: each tile holds at most one stack of one item type, up to a stack limit (75 for now). Work drops its items on the nearest tile with room: an empty one, or a stack of the same item below its limit. Items land on any tile colonists can walk on, shallow water included. A drop looks within 10 tiles; if everything won't fit there, nothing is dropped, and the work that would drop it waits until there's room. Stone and wood are the first items.
- Stockpile zones are painted on the map and accept any item for now. Filters come later, when there are more items. They go only on dry tiles colonists can walk on, not in shallow water. A stack inside a stockpile counts as stored and isn't hauled.

## Design

Everything a colony owns is a real object in the world: chopped wood waiting to be hauled, steel in a stockpile, a meal that will spoil if left out. Colonists turn raw materials into goods through production chains that start simple and grow longer as research unlocks better items. Where a colony settles matters: magical, tech-blighted, and dragon regions each yield their own rare materials, which encourages trade. Two energy networks run the colony: power from fuel, wind, water, sun, or heat, carried by wire to machines; and mana from ley-line wells or consumed reagents, carried to enchantments. Converters let a colony turn one into the other at a cost. Colonies buy and sell with skybits or barter, with AI traders and with each other, live or through trade posts that stay open while their owners are away. Trade posts are safe from players, but not from raiders.

## Open questions

None for now.
