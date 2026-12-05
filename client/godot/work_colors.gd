# The colors of the work types and tools, shared by everything that draws
# work: marked tiles, their progress pies, tool rectangles, jobs, and
# stockpiles (which take the hauling color).
class_name WorkColors

const MINING := Color(0.96, 0.58, 0.16)
const CHOPPING := Color(0.33, 0.8, 0.3)
const HAULING := Color(0.3, 0.6, 0.95)
const CANCEL := Color(0.9, 0.9, 0.9)


## A work type's color, by its number (0 mining, 1 chopping, 2 hauling).
static func of(work: int) -> Color:
	return [MINING, CHOPPING, HAULING][work]


## A tool's color, by its number (0 mine, 1 chop, 2 cancel, 3 haul,
## 4 stockpile, 5 remove stockpile).
static func of_tool(tool: int) -> Color:
	return [MINING, CHOPPING, CANCEL, HAULING, HAULING, CANCEL][tool]
