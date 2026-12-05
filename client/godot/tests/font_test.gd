# Headless font test: checks the game's font (built by tools/make_font.py) loads,
# covers every printable ASCII character, and is the font all game text uses.
# Run: godot --headless --path client/godot --script res://tests/font_test.gd
extends SceneTree

const FONT_PATH := "res://assets/fonts/wyrmwire.ttf"


func _initialize() -> void:
	var font: Font = load(FONT_PATH)
	if font == null:
		_fail("the font doesn't load from %s" % FONT_PATH)
		return
	var missing := ""
	for c in range(32, 127):
		if not font.has_char(c):
			missing += char(c)
	if missing != "":
		_fail("the font is missing these characters: '%s'" % missing)
		return
	var i_width := font.get_string_size("i", HORIZONTAL_ALIGNMENT_LEFT, -1, 40).x
	var m_width := font.get_string_size("m", HORIZONTAL_ALIGNMENT_LEFT, -1, 40).x
	if not (i_width > 0.0 and i_width < m_width):
		_fail("expected an i narrower than an m, got %s and %s" % [i_width, m_width])
		return

	# Every label uses it without being told.
	var label := Label.new()
	root.add_child(label)
	var used := label.get_theme_default_font()
	var used_path := used.resource_path if used != null else "nothing"
	label.queue_free()
	if not used_path.ends_with("wyrmwire.ttf"):
		_fail("labels don't use the font by default (got '%s')" % used_path)
		return
	print("FONT TEST PASSED")
	quit(0)


func _fail(message: String) -> void:
	printerr("FONT TEST FAILED: ", message)
	quit(1)
