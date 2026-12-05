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
