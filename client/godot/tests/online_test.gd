# Headless online test: signs up a new account on the dev services, joins
# the first world in client.toml, and checks that MapView draws and plays
# it. Needs the account service and a world server running (cargo make
# run-account and cargo make run-world, or cargo make dev-up).
# Run: godot --headless --path client/godot --script res://tests/online_test.gd
extends SceneTree

const WAIT_MSEC := 10_000
## The whole test's limit, so a script error fails it instead of hanging.
const LIMIT_SEC := 90.0
## How long colonists get to walk to a line order.
const WALK_MSEC := 30_000

var _net: Node
var _map: Node2D
## Signals received, oldest first: [name, text].
var _heard: Array = []


func _initialize() -> void:
	create_timer(LIMIT_SEC).timeout.connect(func() -> void: _fail("took over %d s" % LIMIT_SEC))
	_net = ClassDB.instantiate("NetClient")
	root.add_child(_net)
	_net.signed_up.connect(func(_name: String, _codes: PackedStringArray) -> void: _hear("signed_up"))
	_net.joined.connect(func() -> void: _hear("joined"))
	_net.refused.connect(func(text: String) -> void: _hear("refused", text))
	_net.account_closed.connect(func(text: String) -> void: _hear("account_closed", text))
	_net.left.connect(func(text: String) -> void: _hear("left", text))
	_map = ClassDB.instantiate("MapView")
	root.add_child(_map)
	_run()


func _hear(sig: String, text := "") -> void:
	_heard.append([sig, text])


func _run() -> void:
	var username := "smoke%d" % (randi() % 1_000_000_000)
	_net.sign_up(username, "dragon fire")
	if not await _wait_for("signed_up"):
		return
	_net.join(0)
	if not await _wait_for("joined"):
		return
	_map.follow(_net)
	await process_frame
	await process_frame

	var size: Vector2 = _map.map_pixel_size()
	if size == Vector2.ZERO:
		return _fail("the map has no size")
	var chunks := ceili(size.x / 1024.0) * ceili(size.y / 1024.0)
	if _map.get_child_count() != chunks:
		return _fail("expected %d chunk sprites, got %d" % [chunks, _map.get_child_count()])
	var colonists: Array = _map.colonists()
	if colonists.is_empty():
		return _fail("the world shows no colonists")

	var start_tick: int = _map.tick()
	var first: Dictionary = colonists[0]
	var start: Vector2i = first["tile"]
	var target := Vector2i(start.x + 3, start.y) if start.x < 10 else Vector2i(start.x - 3, start.y)
	_map.order_move(PackedInt64Array([first["id"]]), target.x, target.y)
	var deadline := Time.get_ticks_msec() + WAIT_MSEC
	while Time.get_ticks_msec() < deadline:
		await process_frame
		var now: Dictionary = _colonist(first["id"])
		if now and (now["tile"] != start or not now["path"].is_empty()):
			break
	var moved: Dictionary = _colonist(first["id"])
	if moved["tile"] == start and moved["path"].is_empty():
		return _fail("the ordered colonist didn't move")
	if _map.tick() <= start_tick:
		return _fail("the world's tick didn't advance")
	if not await _check_line_order(start):
		return
	if not await _check_work(start):
		return

	_net.leave()
	await process_frame
	if _map.get_child_count() != 0:
		return _fail("leaving should clear the map")
	_net.log_out()
	if not await _play_through_the_screens(username):
		return
	print("ONLINE TEST PASSED as ", username)
	quit(0)


# Orders every colonist along a row through `start` and checks they end up
# on their own tiles, each at or near a slot of the line (the server moves
# a slot to the nearest free tile if it's blocked).
func _check_line_order(start: Vector2i) -> bool:
	var ids := PackedInt64Array()
	for colonist: Dictionary in _map.colonists():
		ids.append(colonist["id"])
	var from := start - Vector2i(4, 0)
	var to := start + Vector2i(4, 0)
	var slots: Array = _map.line_slots(from, to, ids.size())
	_map.order_line(ids, from, to)
	var ordered_at: int = _map.tick()
	var deadline := Time.get_ticks_msec() + WALK_MSEC
	var tiles := {}
	while Time.get_ticks_msec() < deadline:
		await process_frame
		tiles.clear()
		var walking := false
		for colonist: Dictionary in _map.colonists():
			walking = walking or not colonist["path"].is_empty()
			tiles[colonist["tile"]] = true
		if _map.tick() > ordered_at + 2 and not walking and tiles.size() == ids.size() and _near_slots(tiles.keys(), slots):
			return true
	_fail("the line order left colonists on %s; slots %s" % [tiles.keys(), slots])
	return false


# Marks a tree to chop and clears the mark, and changes a priority and
# puts it back, waiting for the server to show each change. Leaves the
# shared dev world as it was.
func _check_work(start: Vector2i) -> bool:
	var tree := Vector2i(-1, -1)
	for y in range(start.y - 30, start.y + 31):
		for x in range(start.x - 30, start.x + 31):
			if tree.x < 0 and String(_map.tile_name_at(x, y)).ends_with(", Tree"):
				tree = Vector2i(x, y)
	if tree.x < 0:
		_fail("no tree within 30 tiles of %s" % start)
		return false
	_map.mark(tree, tree, 1)
	if not await _until(func() -> bool: return _map.marks_in(tree, tree).size() == 1, "the chop mark"):
		return false
	_map.mark(tree, tree, 2)
	if not await _until(func() -> bool: return _map.marks_in(tree, tree).is_empty(), "the mark to clear"):
		return false
	# A stockpile tile on open grass, then gone again, leaving the shared
	# dev world as it was.
	var grass := Vector2i(-1, -1)
	for y in range(start.y - 10, start.y + 11):
		for x in range(start.x - 10, start.x + 11):
			if grass.x < 0 and String(_map.tile_name_at(x, y)) == "Grass":
				grass = Vector2i(x, y)
	if grass.x < 0:
		_fail("no grass within 10 tiles of %s" % start)
		return false
	_map.zone(grass, grass, true)
	if not await _until(func() -> bool: return _map.zones_in(grass, grass).size() == 1, "the stockpile"):
		return false
	_map.zone(grass, grass, false)
	if not await _until(func() -> bool: return _map.zones_in(grass, grass).is_empty(), "the stockpile to go"):
		return false
	# A priority changes and changes back.
	var id: int = _map.colonists()[0]["id"]
	var was: int = _colonist(id)["priorities"][2]
	var other := 0 if was > 0 else 3
	_map.set_priority(id, 2, other)
	if not await _until(func() -> bool: return _colonist(id)["priorities"][2] == other, "the new priority"):
		return false
	_map.set_priority(id, 2, was)
	return await _until(func() -> bool: return _colonist(id)["priorities"][2] == was, "the priority back")


## Whether every tile is within 3 tiles of a slot.
func _near_slots(tiles: Array, slots: Array) -> bool:
	for tile: Vector2i in tiles:
		var near := false
		for slot: Vector2i in slots:
			near = near or (tile - slot).length() <= 3.0
		if not near:
			return false
	return true


# Logs in through the menu with the Net autoload, joins from the world
# list, and leaves from the world screen, pressing buttons as a player
# would.
func _play_through_the_screens(username: String) -> bool:
	change_scene_to_file("res://menu.tscn")
	if not await _until(func() -> bool: return _on("res://menu.tscn"), "the menu to open"):
		return false
	var menu: Node = current_scene
	menu.get_node("%UsernameField").text = username
	menu.get_node("%PasswordField").text = "dragon fire"
	menu.get_node("%LogInButton").pressed.emit()
	if not await _until(func() -> bool: return menu.get_node("%Worlds").visible, "the world list"):
		return false
	menu.get_node("%JoinButton").pressed.emit()
	if not await _until(func() -> bool: return _on("res://world.tscn"), "the world screen"):
		return false
	var world: Node = current_scene
	if not await _until(
		func() -> bool: return world.get_node("%StateLabel").text.begins_with("Tick"),
		"the world's tick in the bar"
	):
		return false
	if world.get_node("MapView").get_child_count() == 0:
		_fail("the world screen draws no map")
		return false
	world.get_node("%LeaveButton").pressed.emit()
	if not await _until(func() -> bool: return _on("res://menu.tscn"), "the menu after leaving"):
		return false
	if not current_scene.get_node("%Worlds").visible:
		_fail("leaving should go back to the world list")
		return false
	return true


## Whether the scene at `path` is showing. (By path: the test compiles
## before the Net autoload exists, so it can't name the screens' classes.)
func _on(path: String) -> bool:
	return current_scene != null and current_scene.scene_file_path == path


## Waits until `check` is true, or fails the test.
func _until(check: Callable, what: String) -> bool:
	var deadline := Time.get_ticks_msec() + WAIT_MSEC
	while Time.get_ticks_msec() < deadline:
		await process_frame
		if check.call():
			return true
	var status: Label = current_scene.get_node_or_null("%Status") if current_scene else null
	_fail("waited for %s%s" % [what, ": " + status.text if status and status.text else ""])
	return false


func _colonist(id: int) -> Dictionary:
	for colonist: Dictionary in _map.colonists():
		if colonist["id"] == id:
			return colonist
	return {}


## Waits for a signal by name. Fails the test on a refusal, a drop, or a
## timeout.
func _wait_for(sig: String) -> bool:
	var deadline := Time.get_ticks_msec() + WAIT_MSEC
	while Time.get_ticks_msec() < deadline:
		await process_frame
		while not _heard.is_empty():
			var got: Array = _heard.pop_front()
			if got[0] == sig:
				return true
			if got[0] in ["refused", "account_closed", "left"]:
				_fail("waiting for %s, got %s: %s" % [sig, got[0], got[1]])
				return false
	_fail("no %s within %d ms (are the dev services running?)" % [sig, WAIT_MSEC])
	return false


func _fail(reason: String) -> void:
	printerr("ONLINE TEST FAILED: ", reason)
	quit(1)
