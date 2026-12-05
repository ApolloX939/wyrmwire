# The work tool bar along the bottom (Work, then the Mine, Chop, Cancel,
# and Haul tools, then Stockpile and Remove stockpile) and the work window
# it opens: a grid of colonists by work types. By default each cell is a
# checkbox, and colonists do their checked work in the fixed order. With
# Numbered on, each cell is a priority, 1 (first) to 4, or off: click for
# the next one, right-click for the one before.
extends CanvasLayer

## How long a cell keeps what the player set before showing the map's
## value again, in seconds: online, a change takes a server tick or two
## to come back.
const PENDING_SECONDS := 1.0
## The priority a checked cell gets.
const CHECKED := 3
## Numbered cells step through these; 0 is off.
const CYCLE: Array[int] = [1, 2, 3, 4, 0]

@export var map_view: Node2D
@export var marks: Node2D

var _tool_buttons: Array[Button] = []
var _shown_ids := PackedInt64Array()
var _shown_numbered := false
var _built := false
var _cells := {}  # Vector2i(colonist id, work) -> CheckBox or Button
var _pending := {}  # Vector2i(colonist id, work) -> [priority, seconds it ends]
var _pending_mode := []  # [numbered, seconds it ends], or empty

@onready var _window: Control = %WorkWindow
@onready var _grid: GridContainer = %Grid
@onready var _numbered: CheckBox = %NumberedCheck
@onready var _help: Label = %Help


func _ready() -> void:
	# By tool number.
	_tool_buttons = [
		%MineButton, %ChopButton, %CancelButton, %HaulButton, %StockpileButton,
		%RemoveStockpileButton,
	]
	for i in _tool_buttons.size():
		var tool := i
		_tool_buttons[i].toggled.connect(func(on: bool) -> void: _on_tool_toggled(tool, on))
	marks.tool_changed.connect(_on_tool_changed)
	%WorkButton.toggled.connect(func(on: bool) -> void: _window.visible = on)
	%CloseButton.pressed.connect(func() -> void: %WorkButton.button_pressed = false)
	_numbered.toggled.connect(_on_numbered_toggled)
	_window.visible = false


func _process(_delta: float) -> void:
	if not _window.visible:
		return
	var colonists: Array = map_view.colonists()
	var numbered := _numbered_now()
	var ids := PackedInt64Array()
	for colonist: Dictionary in colonists:
		ids.append(colonist["id"])
	if not _built or ids != _shown_ids or numbered != _shown_numbered:
		_build(colonists, numbered)
	_numbered.set_pressed_no_signal(numbered)
	_help.visible = numbered
	for colonist: Dictionary in colonists:
		var priorities: PackedInt32Array = colonist["priorities"]
		for work in priorities.size():
			var key := Vector2i(colonist["id"], work)
			var value := _value(key, priorities[work])
			var cell: Control = _cells[key]
			if cell is CheckBox:
				(cell as CheckBox).set_pressed_no_signal(value > 0)
			else:
				(cell as Button).text = str(value) if value > 0 else "-"


func _on_tool_toggled(tool: int, on: bool) -> void:
	if on:
		marks.set_tool(tool)
	elif marks.tool == tool:
		marks.set_tool(marks.NO_TOOL)


func _on_tool_changed(tool: int) -> void:
	for i in _tool_buttons.size():
		_tool_buttons[i].set_pressed_no_signal(i == tool)


func _on_numbered_toggled(on: bool) -> void:
	map_view.set_numbered_priorities(on)
	_pending_mode = [on, _now() + PENDING_SECONDS]


func _numbered_now() -> bool:
	if not _pending_mode.is_empty() and _now() < _pending_mode[1]:
		return _pending_mode[0]
	_pending_mode = []
	return map_view.numbered_priorities()


# What a cell shows: what the player just set, or else the map's value.
func _value(key: Vector2i, from_map: int) -> int:
	if _pending.has(key):
		if _now() < _pending[key][1]:
			return _pending[key][0]
		_pending.erase(key)
	return from_map


func _set_priority(key: Vector2i, priority: int) -> void:
	map_view.set_priority(key.x, key.y, priority)
	_pending[key] = [priority, _now() + PENDING_SECONDS]


# Steps a numbered cell to the next priority (1) or the one before (-1).
func _step(key: Vector2i, direction: int, from_map: int) -> void:
	var at := CYCLE.find(_value(key, from_map))
	_set_priority(key, CYCLE[posmod(at + direction, CYCLE.size())])


func _build(colonists: Array, numbered: bool) -> void:
	for child in _grid.get_children():
		_grid.remove_child(child)
		child.queue_free()
	_cells.clear()
	var work_types: PackedStringArray = map_view.work_types()
	_grid.columns = 1 + work_types.size()
	_grid.add_child(Label.new())
	for work in work_types.size():
		var header := Label.new()
		header.text = work_types[work]
		header.add_theme_color_override("font_color", WorkColors.of(work))
		header.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		_grid.add_child(header)
	for colonist: Dictionary in colonists:
		var name_label := Label.new()
		name_label.text = colonist["name"]
		_grid.add_child(name_label)
		for work in work_types.size():
			var key := Vector2i(colonist["id"], work)
			var cell := _numbered_cell(key) if numbered else _checkbox_cell(key)
			cell.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
			cell.tooltip_text = "%s: %s" % [colonist["name"], work_types[work]]
			_cells[key] = cell
			_grid.add_child(cell)
	_shown_ids = PackedInt64Array()
	for colonist: Dictionary in colonists:
		_shown_ids.append(colonist["id"])
	_shown_numbered = numbered
	_built = true


func _checkbox_cell(key: Vector2i) -> Control:
	var box := CheckBox.new()
	box.toggled.connect(func(on: bool) -> void: _set_priority(key, CHECKED if on else 0))
	return box


func _numbered_cell(key: Vector2i) -> Control:
	var button := Button.new()
	button.custom_minimum_size = Vector2(36, 0)
	button.pressed.connect(func() -> void: _step(key, 1, _map_value(key)))
	button.gui_input.connect(func(event: InputEvent) -> void:
		var mouse := event as InputEventMouseButton
		if mouse and mouse.pressed and mouse.button_index == MOUSE_BUTTON_RIGHT:
			_step(key, -1, _map_value(key))
			button.accept_event())
	return button


# The map's priority for a cell's colonist and work type.
func _map_value(key: Vector2i) -> int:
	for colonist: Dictionary in map_view.colonists():
		if colonist["id"] == key.x:
			return colonist["priorities"][key.y]
	return 0


func _now() -> float:
	return Time.get_ticks_msec() / 1000.0
