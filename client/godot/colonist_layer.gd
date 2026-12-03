# Draws colonists over the map and handles selecting and ordering them:
# click to select, Shift-click to add or remove, drag a box to select
# several, right-click a tile to send the selection there. All controls
# are input actions, so they can be rebound.
extends Node2D

const TILE := 32.0
const RADIUS := 11.0
## Drags shorter than this (in screen pixels) count as clicks.
const CLICK_SLOP := 6.0
const COLORS: Array[Color] = [
	Color(0.95, 0.55, 0.25), Color(0.35, 0.7, 0.95), Color(0.9, 0.35, 0.6),
	Color(0.95, 0.85, 0.3), Color(0.6, 0.45, 0.9), Color(0.4, 0.85, 0.55),
]

@export var map_view: Node2D

var _selected := {}  # colonist id -> true
var _dragging := false
var _drag_start := Vector2.ZERO  # world position
var _drag_start_screen := Vector2.ZERO


func clear_selection() -> void:
	_selected.clear()


func _process(_delta: float) -> void:
	queue_redraw()


func _unhandled_input(event: InputEvent) -> void:
	if event.is_action_pressed("select"):
		_dragging = true
		_drag_start = get_global_mouse_position()
		_drag_start_screen = get_viewport().get_mouse_position()
		get_viewport().set_input_as_handled()
	elif event.is_action_released("select") and _dragging:
		_dragging = false
		_finish_selection()
		get_viewport().set_input_as_handled()
	elif event.is_action_pressed("order_move") and not _selected.is_empty():
		var tile := Vector2i((get_global_mouse_position() / TILE).floor())
		map_view.order_move(PackedInt64Array(_selected.keys()), tile.x, tile.y)
		get_viewport().set_input_as_handled()


func _finish_selection() -> void:
	var adding := Input.is_action_pressed("select_add")
	var dragged := get_viewport().get_mouse_position().distance_to(_drag_start_screen)
	if dragged < CLICK_SLOP:
		var id: int = _colonist_at(get_global_mouse_position())
		if adding:
			if id >= 0:
				if _selected.has(id):
					_selected.erase(id)
				else:
					_selected[id] = true
		else:
			_selected.clear()
			if id >= 0:
				_selected[id] = true
		return
	if not adding:
		_selected.clear()
	var box := _drag_rect()
	for colonist: Dictionary in map_view.colonists():
		if box.has_point(_center(colonist)):
			_selected[colonist["id"]] = true


# The colonist under a world point, or -1.
func _colonist_at(point: Vector2) -> int:
	var best := -1
	var best_distance := RADIUS * 1.5
	for colonist: Dictionary in map_view.colonists():
		var distance := point.distance_to(_center(colonist))
		if distance <= best_distance:
			best = colonist["id"]
			best_distance = distance
	return best


func _center(colonist: Dictionary) -> Vector2:
	return (colonist["draw_tile"] + Vector2(0.5, 0.5)) * TILE


func _drag_rect() -> Rect2:
	return Rect2(_drag_start, get_global_mouse_position() - _drag_start).abs()


func _draw() -> void:
	var font := ThemeDB.fallback_font
	for colonist: Dictionary in map_view.colonists():
		var id: int = colonist["id"]
		var center := _center(colonist)
		if _selected.has(id):
			var points := PackedVector2Array([center])
			for tile: Vector2 in colonist["path"]:
				points.append((tile + Vector2(0.5, 0.5)) * TILE)
			if points.size() > 1:
				draw_polyline(points, Color(1, 1, 1, 0.6), 2.0)
			draw_arc(center, RADIUS + 4.0, 0.0, TAU, 32, Color.WHITE, 2.0)
		draw_circle(center, RADIUS, COLORS[id % COLORS.size()])
		draw_arc(center, RADIUS, 0.0, TAU, 32, Color(0, 0, 0, 0.7), 1.5)
		var name_text: String = colonist["name"]
		var width := font.get_string_size(name_text, HORIZONTAL_ALIGNMENT_LEFT, -1, 14).x
		draw_string_outline(font, center + Vector2(-width / 2.0, RADIUS + 16.0), name_text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, 14, 4, Color(0, 0, 0, 0.8))
		draw_string(font, center + Vector2(-width / 2.0, RADIUS + 16.0), name_text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, 14, Color.WHITE)
	if _dragging and get_viewport().get_mouse_position().distance_to(_drag_start_screen) >= CLICK_SLOP:
		var box := _drag_rect()
		draw_rect(box, Color(1, 1, 1, 0.12))
		draw_rect(box, Color(1, 1, 1, 0.7), false, 1.0)
