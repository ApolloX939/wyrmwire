# Headless online test: signs up a new account on the dev services, joins
# the first world in client.toml, and checks that MapView draws and plays
# it. Needs the account service and a world server running (cargo make
# run-account and cargo make run-world, or cargo make dev-up).
# Run: godot --headless --path client/godot --script res://tests/online_test.gd
extends SceneTree

const WAIT_MSEC := 10_000
## The whole test's limit, so a script error fails it instead of hanging.
const LIMIT_SEC := 60.0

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

	_net.leave()
	await process_frame
	if _map.get_child_count() != 0:
		return _fail("leaving should clear the map")
	_net.log_out()
	print("ONLINE TEST PASSED as ", username)
	quit(0)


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
