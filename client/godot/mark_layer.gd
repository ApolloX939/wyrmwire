# Draws marked work and handles the work tools. A tile marked for mining
# or chopping gets an outline in its work type's color and, once work has
# started, a pie in the top-right corner that fills clockwise as the work
# gets done. A stack marked for hauling gets a small dot in its top-left
# corner. Pick a tool (by key or on the tool bar), then drag a rectangle
# over the map; the tool stays picked until right-click or Esc drops it.
# The keys are input actions, so they can be rebound.
extends Node2D

signal tool_changed(tool: int)

const TILE := 32.0
const NO_TOOL := -1
## The tools' input actions, by tool number: 0 mine, 1 chop, 2 cancel,
## 3 haul, 4 stockpile, 5 remove stockpile.
const TOOL_ACTIONS: Array[StringName] = [
	&"tool_mine", &"tool_chop", &"tool_cancel", &"tool_haul", &"tool_stockpile",
	&"tool_remove_stockpile",
]
const STOCKPILE := 4
const REMOVE_STOCKPILE := 5
const HAUL_WORK := 2
const DOT_RADIUS := 3.0
const PIE_RADIUS := 5.0
## Points around a whole pie.
const PIE_POINTS := 24

@export var map_view: Node2D

## The tool picked, or NO_TOOL.
var tool := NO_TOOL
var _dragging := false
var _drag_start := Vector2i.ZERO  # tile


func set_tool(new_tool: int) -> void:
	_dragging = false
	if new_tool == tool:
		return
	tool = new_tool
	tool_changed.emit(tool)


func _process(_delta: float) -> void:
	queue_redraw()


func _unhandled_input(event: InputEvent) -> void:
	for i in TOOL_ACTIONS.size():
		# Exact, so Shift+Z doesn't also count as Z.
		if event.is_action_pressed(TOOL_ACTIONS[i], false, true):
			set_tool(i)
			get_viewport().set_input_as_handled()
			return
	if tool == NO_TOOL:
		return
	if event.is_action_pressed("tool_drop"):
		set_tool(NO_TOOL)
		get_viewport().set_input_as_handled()
	elif event.is_action_pressed("select"):
		_dragging = true
		_drag_start = _mouse_tile()
		get_viewport().set_input_as_handled()
	elif event.is_action_released("select") and _dragging:
		_dragging = false
		if tool == STOCKPILE or tool == REMOVE_STOCKPILE:
			map_view.zone(_drag_start, _mouse_tile(), tool == STOCKPILE)
		else:
			map_view.mark(_drag_start, _mouse_tile(), tool)
		get_viewport().set_input_as_handled()


func _mouse_tile() -> Vector2i:
	return Vector2i((get_global_mouse_position() / TILE).floor())


func _draw() -> void:
	var view := get_viewport()
	var shown: Rect2 = view.get_canvas_transform().affine_inverse() * view.get_visible_rect()
	var from := Vector2i((shown.position / TILE).floor())
	var to := Vector2i((shown.end / TILE).floor())
	for mark: Dictionary in map_view.marks_in(from, to):
		var color := WorkColors.of(mark["work"])
		var corner := Vector2(mark["tile"]) * TILE
		if mark["work"] == HAUL_WORK:
			var center := corner + Vector2(5, 5)
			draw_circle(center, DOT_RADIUS + 1.0, Color(0, 0, 0, 0.7))
			draw_circle(center, DOT_RADIUS, color)
			continue
		draw_rect(Rect2(corner, Vector2(TILE, TILE)).grow(-2.0), color, false, 2.0)
		var done: float = mark["done"]
		if done > 0.0:
			_draw_pie(corner + Vector2(TILE - 9.0, 9.0), done, color)
	if _dragging:
		var a := Vector2(_drag_start)
		var b := Vector2(_mouse_tile())
		var box := Rect2(a.min(b) * TILE, ((a - b).abs() + Vector2.ONE) * TILE)
		var color := WorkColors.of_tool(tool)
		draw_rect(box, Color(color, 0.15))
		draw_rect(box, color, false, 2.0)


# A pie filled clockwise from 12 o'clock, `share` (0 to 1) of the way round.
func _draw_pie(center: Vector2, share: float, color: Color) -> void:
	var points := PackedVector2Array([center])
	var steps := maxi(2, ceili(PIE_POINTS * share))
	for i in steps + 1:
		var angle := -PI / 2.0 + TAU * share * i / steps
		points.append(center + Vector2(cos(angle), sin(angle)) * PIE_RADIUS)
	draw_colored_polygon(points, color)
