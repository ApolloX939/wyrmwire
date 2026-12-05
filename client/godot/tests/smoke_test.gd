# Headless smoke test: checks that Godot loads the Rust extension.
# Run: godot --headless --path client/godot --script res://tests/smoke_test.gd
extends SceneTree


func _initialize() -> void:
	if not ClassDB.class_exists("WyrmwireInfo"):
		_fail("the Rust extension isn't loaded (class WyrmwireInfo not found)")
		return
	var info: Object = ClassDB.instantiate("WyrmwireInfo")
	if info.protocol_version() != 2:
		_fail("expected protocol version 2, got %s" % info.protocol_version())
		return
	if info.ticks_per_second() != 20:
		_fail("expected 20 ticks per second, got %s" % info.ticks_per_second())
		return
	if not _check_map_view():
		return
	if not _check_net_client():
		return
	if not _check_scenes():
		return
	if not await _check_work_hud():
		return
	if not _check_waiting_dots():
		return
	print("SMOKE TEST PASSED: ", info.banner())
	quit(0)


# Generates a map and checks it's drawn: one sprite per 32x32 chunk, with
# pixels in the terrain's color.
func _check_map_view() -> bool:
	if not ClassDB.class_exists("MapView"):
		_fail("class MapView not found")
		return false
	var view: Node2D = ClassDB.instantiate("MapView")
	root.add_child(view)
	view.generate(42, 70, 40)
	if view.get_child_count() != 6:
		_fail("expected 6 chunk sprites for a 70x40 map, got %s" % view.get_child_count())
		return false
	var last: Sprite2D = view.get_child(5)
	if last.position != Vector2(64 * 32, 32 * 32):
		_fail("last chunk sprite is at %s" % last.position)
		return false
	# The last chunk covers tiles 64-95 x 32-63, but the map ends at 69 x 39.
	if not last.region_enabled or last.region_rect != Rect2(0, 0, 6, 8):
		_fail("edge chunk should show only the 6x8 tiles on the map, shows %s" % last.region_rect)
		return false
	var pixel: Color = last.texture.get_image().get_pixel(5, 7)
	var expected: Color = view.tile_color_at(69, 39)
	if not pixel.is_equal_approx(expected):
		_fail("pixel color %s doesn't match the tile's color %s" % [pixel, expected])
		return false
	if not _check_colonists(view):
		return false
	if not _check_line_order(view):
		return false
	if not _check_items(view):
		return false
	if not _check_work(view):
		return false
	if not _check_hauling(view):
		return false
	if view.map_seed() != 42:
		_fail("expected seed 42, got %s" % view.map_seed())
		return false
	view.generate(7, 30, 30)
	if view.get_child_count() != 1:
		_fail("regenerating should replace the old sprites")
		return false
	view.free()
	return true


# Starting colonists exist, and walk when ordered as the sim runs.
func _check_colonists(view: Node2D) -> bool:
	var colonists: Array = view.colonists()
	if colonists.size() != 3:
		_fail("expected 3 starting colonists, got %s" % colonists.size())
		return false
	var first: Dictionary = colonists[0]
	for key in ["id", "name", "tile", "draw_tile", "path"]:
		if not first.has(key):
			_fail("colonist info is missing %s: %s" % [key, first])
			return false
	var start: Vector2i = first["tile"]
	view.order_move(PackedInt64Array([first["id"]]), start.x - 3, start.y)
	view.run_ticks(5)
	var walking: Dictionary = view.colonists()[0]
	if walking["path"].is_empty():
		_fail("ordered colonist has no path")
		return false
	if walking["draw_tile"] == Vector2(start):
		_fail("colonist should be drawn part way into its first step")
		return false
	view.run_ticks(200)
	if view.colonists()[0]["path"].size() != 0:
		_fail("colonist should have arrived after 200 ticks")
		return false
	view.set_speed(2)
	if view.speed() != 2:
		_fail("expected speed 2, got %s" % view.speed())
		return false
	return true


# A line order spreads the colonists along it, one per tile; the preview
# shows where they'll stand.
func _check_line_order(view: Node2D) -> bool:
	var slots: Array = view.line_slots(Vector2i(10, 30), Vector2i(18, 30), 3)
	if slots != [Vector2i(10, 30), Vector2i(14, 30), Vector2i(18, 30)]:
		_fail("expected 3 evenly spaced slots, got %s" % [slots])
		return false
	var ids := PackedInt64Array()
	for colonist: Dictionary in view.colonists():
		ids.append(colonist["id"])
	var start: Vector2i = view.colonists()[0]["tile"]
	view.order_line(ids, start + Vector2i(-4, 2), start + Vector2i(4, 2))
	view.run_ticks(400)
	var tiles := {}
	for colonist: Dictionary in view.colonists():
		if not colonist["path"].is_empty():
			_fail("colonist %s should have arrived after 400 ticks" % colonist["name"])
			return false
		tiles[colonist["tile"]] = true
	if tiles.size() != 3:
		_fail("line order put colonists on the same tile: %s" % [tiles.keys()])
		return false
	return true


# Dropped items fill a tile up to its limit, then spill to the nearest
# ones; a drop that can't fit nearby leaves nothing.
func _check_items(view: Node2D) -> bool:
	var start: Vector2i = view.colonists()[0]["tile"]
	if not view.drop_items(start.x, start.y, "stone", 100):
		_fail("100 stone should fit near %s" % start)
		return false
	var stacks: Array = view.stacks_in(Vector2i.ZERO, Vector2i(200, 200))
	var total := 0
	for stack: Dictionary in stacks:
		total += stack["count"]
		if stack["name"] != "Stone":
			_fail("expected stone, got %s" % stack["name"])
			return false
	if total != 100 or stacks.size() != 2:
		_fail("expected 100 stone in 2 stacks, got %s" % [stacks])
		return false
	if view.drop_items(start.x, start.y, "wood", 1_000_000):
		_fail("a million wood can't fit nearby")
		return false
	if view.stacks_in(Vector2i.ZERO, Vector2i(200, 200)).size() != 2:
		_fail("a drop that didn't fit should leave nothing")
		return false
	return true


# Marks go on walls and trees, colonists take the jobs and work them, and
# priorities and the numbered mode can be set.
func _check_work(view: Node2D) -> bool:
	if view.work_types() != PackedStringArray(["Mining", "Chopping", "Hauling"]):
		_fail("unexpected work types %s" % view.work_types())
		return false
	var first: Dictionary = view.colonists()[0]
	if first["priorities"] != PackedInt32Array([3, 3, 3]) or first["job_work"] != -1:
		_fail("a new colonist should have every work checked and no job: %s" % first)
		return false
	view.mark(Vector2i(0, 0), Vector2i(69, 39), 0)
	view.mark(Vector2i(0, 0), Vector2i(69, 39), 1)
	view.run_ticks(1)
	var marks: Array = view.marks_in(Vector2i(0, 0), Vector2i(69, 39))
	if marks.is_empty():
		_fail("marking the whole map should mark its walls and trees")
		return false
	for mark: Dictionary in marks:
		if not mark["work"] in [0, 1] or mark["done"] != 0.0:
			_fail("unexpected mark %s" % mark)
			return false
	view.run_ticks(60)
	var working := 0
	for colonist: Dictionary in view.colonists():
		if colonist["job_work"] >= 0:
			working += 1
	if working == 0:
		_fail("colonists should have taken jobs")
		return false
	var started := 0
	for mark: Dictionary in view.marks_in(Vector2i(0, 0), Vector2i(69, 39)):
		if mark["done"] > 0.0:
			started += 1
	if started == 0:
		_fail("work should have started on some marks after 60 ticks")
		return false
	view.mark(Vector2i(0, 0), Vector2i(69, 39), 2)
	view.set_priority(first["id"], 1, 0)
	view.set_numbered_priorities(true)
	view.run_ticks(1)
	if not view.marks_in(Vector2i(0, 0), Vector2i(69, 39)).is_empty():
		_fail("cancel should clear every mark")
		return false
	if view.colonists()[0]["priorities"][1] != 0 or not view.numbered_priorities():
		_fail("the priority and the numbered mode should be set")
		return false
	return true


# A stockpile goes down with its edges, stacks get haul marks, and
# colonists carry them into the stockpile.
func _check_hauling(view: Node2D) -> bool:
	var start: Vector2i = view.colonists()[0]["tile"]
	view.zone(start - Vector2i(1, 1), start + Vector2i(1, 1), true)
	view.mark(Vector2i(0, 0), Vector2i(69, 39), 3)
	view.run_ticks(1)
	var zones: Array = view.zones_in(Vector2i(0, 0), Vector2i(69, 39))
	if zones.is_empty():
		_fail("the stockpile should have tiles")
		return false
	var edged := 0
	for zone: Dictionary in zones:
		if zone["edges"] != 0:
			edged += 1
	# Water or walls may leave tiles out; a full 3 by 3 has an edgeless middle.
	if edged == 0 or zones.size() == 9 and edged != 8:
		_fail("a stockpile's outer tiles should have edges, its middle none: %s" % [zones])
		return false
	var haul_marks := 0
	for mark: Dictionary in view.marks_in(Vector2i(0, 0), Vector2i(69, 39)):
		if mark["work"] == 2:
			haul_marks += 1
	if haul_marks == 0:
		_fail("the Haul tool should mark the stacks on the map")
		return false
	var carried := false
	for i in 600:
		view.run_ticks(1)
		for colonist: Dictionary in view.colonists():
			if colonist["carry_count"] > 0:
				carried = carried or colonist["carry_color"].a == 1.0
	if not carried:
		_fail("a colonist should have carried a load, in the item's color")
		return false
	var stored := 0
	for zone: Dictionary in view.zones_in(Vector2i(0, 0), Vector2i(69, 39)):
		var tile: Vector2i = zone["tile"]
		stored += view.stacks_in(tile, tile).size()
	if stored == 0:
		_fail("hauled items should be in the stockpile")
		return false
	view.zone(Vector2i(0, 0), Vector2i(69, 39), false)
	view.run_ticks(1)
	if not view.zones_in(Vector2i(0, 0), Vector2i(69, 39)).is_empty():
		_fail("removing stockpiles should leave none")
		return false
	return true


# The sandbox's tool bar follows the tool keys, and the work window's grid
# sets priorities, as checkboxes and then as numbers. Waits a frame first:
# the root only joins the tree after _initialize, and the sandbox needs
# to be in it.
func _check_work_hud() -> bool:
	await process_frame
	var sandbox: Node = (load("res://sandbox.tscn") as PackedScene).instantiate()
	root.add_child(sandbox)
	var view: Node2D = sandbox.get_node("MapView")
	var marks: Node2D = sandbox.get_node("Marks")
	var hud: CanvasLayer = sandbox.get_node("WorkHud")
	var chop_button: Button = hud.get_node("%ChopButton")
	marks._unhandled_input(_action("tool_chop"))
	if marks.tool != 1 or not chop_button.button_pressed:
		_fail("the chop key should pick the chop tool and press its button")
		return false
	marks._unhandled_input(_action("tool_drop"))
	if marks.tool != -1 or chop_button.button_pressed:
		_fail("dropping the tool should leave no tool picked")
		return false
	(hud.get_node("%MineButton") as Button).button_pressed = true
	if marks.tool != 0:
		_fail("the Mine button should pick the mine tool")
		return false
	(hud.get_node("%HaulButton") as Button).button_pressed = true
	if marks.tool != 3:
		_fail("the Haul button should pick the haul tool")
		return false
	marks._unhandled_input(_key(KEY_Z, false))
	if marks.tool != 4 or not (hud.get_node("%StockpileButton") as Button).button_pressed:
		_fail("Z should pick the stockpile tool and press its button")
		return false
	marks._unhandled_input(_key(KEY_Z, true))
	if marks.tool != 5:
		_fail("Shift+Z should pick the remove stockpile tool, not the stockpile tool")
		return false
	(hud.get_node("%MineButton") as Button).button_pressed = true
	(hud.get_node("%WorkButton") as Button).button_pressed = true
	hud._process(0.0)
	var grid: GridContainer = hud.get_node("%Grid")
	# A header row and one row per colonist, each a name and 3 cells.
	if grid.get_child_count() != 16:
		_fail("expected a 4 by 4 work grid, got %s cells" % grid.get_child_count())
		return false
	var chopping := grid.get_child(4 + 2) as CheckBox
	if chopping == null or not chopping.button_pressed:
		_fail("the first colonist's chopping cell should be a checked checkbox")
		return false
	chopping.button_pressed = false
	view.run_ticks(1)
	if view.colonists()[0]["priorities"][1] != 0:
		_fail("unchecking a cell should turn that work off")
		return false
	(hud.get_node("%NumberedCheck") as CheckBox).button_pressed = true
	hud._process(0.0)
	var numbered := grid.get_child(4 + 2) as Button
	if numbered == null or numbered is CheckBox or numbered.text != "-":
		_fail("in numbered mode, an off cell should be a button showing -")
		return false
	numbered.pressed.emit()
	view.run_ticks(1)
	if not view.numbered_priorities() or view.colonists()[0]["priorities"][1] != 1:
		_fail("clicking an off cell should give it priority 1 in numbered mode")
		return false
	sandbox.free()
	return true


func _key(key: Key, shift: bool) -> InputEventKey:
	var event := InputEventKey.new()
	event.physical_keycode = key
	event.shift_pressed = shift
	event.pressed = true
	return event


# The waiting animation steps through its frames and starts over.
func _check_waiting_dots() -> bool:
	var dots := WaitingDots.new()
	root.add_child(dots)
	if WaitingDots.FRAMES.size() != 6 or dots.frame != 0:
		_fail("the waiting animation should have 6 frames and start on the first")
		return false
	dots._process(dots.frame_seconds * 2.5)
	if dots.frame != 2:
		_fail("after 2.5 frames' time, the animation should show frame 2, shows %s" % dots.frame)
		return false
	dots._process(dots.frame_seconds * 4.0)
	if dots.frame != 0:
		_fail("the animation should start over after its last frame, shows %s" % dots.frame)
		return false
	dots.free()
	return true


func _action(action: StringName) -> InputEventAction:
	var event := InputEventAction.new()
	event.action = action
	event.pressed = true
	return event


# The network node reads client.toml and offers its worlds. Nothing here
# needs a server, so nothing is sent.
func _check_net_client() -> bool:
	if not ClassDB.class_exists("NetClient"):
		_fail("class NetClient not found")
		return false
	var net: Node = ClassDB.instantiate("NetClient")
	root.add_child(net)
	if net.setup_problem() != "":
		_fail("NetClient couldn't start: %s" % net.setup_problem())
		return false
	if net.world_names() != PackedStringArray(["Dev world"]):
		_fail("expected the dev world from client.toml, got %s" % net.world_names())
		return false
	if net.username() != "" or net.in_world():
		_fail("a new NetClient should be logged out and in no world")
		return false
	var said: Array[String] = []
	net.left.connect(func(text: String) -> void: said.append(text))
	net.join(5)
	if said != ["There's no world 5."]:
		_fail("joining a missing world should say so, said %s" % [said])
		return false
	net.free()
	return true


# The game opens on the menu, and every screen's scene loads with its
# scripts.
func _check_scenes() -> bool:
	var main: String = ProjectSettings.get_setting("application/run/main_scene")
	if main != "res://menu.tscn":
		_fail("the game should open on the menu, opens %s" % main)
		return false
	if ProjectSettings.get_setting("autoload/Net", "") != "*res://net.tscn":
		_fail("NetClient should be the autoload Net")
		return false
	for path in ["res://menu.tscn", "res://world.tscn", "res://sandbox.tscn", "res://net.tscn"]:
		var scene := load(path) as PackedScene
		if scene == null or not scene.can_instantiate():
			_fail("%s doesn't load" % path)
			return false
		scene.instantiate().free()
	return true


func _fail(reason: String) -> void:
	printerr("SMOKE TEST FAILED: ", reason)
	quit(1)
