# Headless smoke test: checks that Godot loads the Rust extension.
# Run: godot --headless --path client/godot --script res://tests/smoke_test.gd
extends SceneTree


func _initialize() -> void:
	if not ClassDB.class_exists("WyrmwireInfo"):
		_fail("the Rust extension isn't loaded (class WyrmwireInfo not found)")
		return
	var info: Object = ClassDB.instantiate("WyrmwireInfo")
	if info.protocol_version() != 1:
		_fail("expected protocol version 1, got %s" % info.protocol_version())
		return
	if info.ticks_per_second() != 20:
		_fail("expected 20 ticks per second, got %s" % info.ticks_per_second())
		return
	print("SMOKE TEST PASSED: ", info.banner())
	quit(0)


func _fail(reason: String) -> void:
	printerr("SMOKE TEST FAILED: ", reason)
	quit(1)
