# Draws colonists over the map and handles selecting and ordering them:
# click to select, Shift-click to add or remove, drag a box to select
# several, right-click a tile to send the selection there, or right-drag
# a line to spread them along it. A selected colonist with a job shows
# the work under its name and outlines the job's tile. A colonist carrying
# a load shows a small square in the item's color, with the count, at its
# top right. All controls are input actions, so they can be rebound.
extends Node2D

const TILE := 32.0
const RADIUS := 11.0
## Drags shorter than this (in screen pixels) count as clicks.
const CLICK_SLOP := 6.0
const LOAD_SIZE := 12.0
const LOAD_FONT_SIZE := 11
const COLORS: Array[Color] = [
	Color(0.95, 0.55, 0.25), Color(0.35, 0.7, 0.95), Color(0.9, 0.35, 0.6),
	Color(0.95, 0.85, 0.3), Color(0.6, 0.45, 0.9), Color(0.4, 0.85, 0.55),
]

@export var map_view: Node2D

var _selected := {}  # colonist id -> true
var _dragging := false
var _drag_start := Vector2.ZERO  # world position
var _drag_start_screen := Vector2.ZERO
var _lining := false  # right button held after ordering
var _line_start := Vector2i.ZERO  # tile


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
		_lining = true
		_line_start = _mouse_tile()
		get_viewport().set_input_as_handled()
	elif event.is_action_released("order_move") and _lining:
		_lining = false
		var ids := PackedInt64Array(_selected.keys())
		var end := _mouse_tile()
		if end == _line_start:
			map_view.order_move(ids, end.x, end.y)
		else:
			map_view.order_line(ids, _line_start, end)
		get_viewport().set_input_as_handled()


func _mouse_tile() -> Vector2i:
	return Vector2i((get_global_mouse_position() / TILE).floor())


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
	var work_types: PackedStringArray = map_view.work_types()
	for colonist: Dictionary in map_view.colonists():
		var id: int = colonist["id"]
		var center := _center(colonist)
		var job_work: int = colonist["job_work"]
		if _selected.has(id) and job_work >= 0:
			var target := Vector2(colonist["job_target"]) * TILE
			draw_rect(Rect2(target, Vector2(TILE, TILE)).grow(-5.0), Color.WHITE, false, 1.5)
			_draw_label(font, center + Vector2(0, RADIUS + 30.0), work_types[job_work], 12,
				WorkColors.of(job_work))
		if _selected.has(id):
			var points := PackedVector2Array([center])
			for tile: Vector2 in colonist["path"]:
				points.append((tile + Vector2(0.5, 0.5)) * TILE)
			if points.size() > 1:
				draw_polyline(points, Color(1, 1, 1, 0.6), 2.0)
			draw_arc(center, RADIUS + 4.0, 0.0, TAU, 32, Color.WHITE, 2.0)
		draw_circle(center, RADIUS, COLORS[id % COLORS.size()])
		draw_arc(center, RADIUS, 0.0, TAU, 32, Color(0, 0, 0, 0.7), 1.5)
		if colonist["carry_count"] > 0:
			_draw_load(font, center, colonist["carry_count"], colonist["carry_color"])
		_draw_label(font, center + Vector2(0, RADIUS + 16.0), colonist["name"], 14, Color.WHITE)
	if _lining and not _selected.is_empty() and _mouse_tile() != _line_start:
		var slots: Array = map_view.line_slots(_line_start, _mouse_tile(), _selected.size())
		var ends := PackedVector2Array([
			(Vector2(_line_start) + Vector2(0.5, 0.5)) * TILE,
			(Vector2(_mouse_tile()) + Vector2(0.5, 0.5)) * TILE,
		])
		draw_polyline(ends, Color(1, 1, 1, 0.35), 2.0)
		for slot: Vector2i in slots:
			draw_rect(Rect2(Vector2(slot) * TILE, Vector2(TILE, TILE)).grow(-4.0),
				Color(1, 1, 1, 0.8), false, 2.0)
	if _dragging and get_viewport().get_mouse_position().distance_to(_drag_start_screen) >= CLICK_SLOP:
		var box := _drag_rect()
		draw_rect(box, Color(1, 1, 1, 0.12))
		draw_rect(box, Color(1, 1, 1, 0.7), false, 1.0)


# A carried load: the item's color and count, at the colonist's top right.
func _draw_load(font: Font, center: Vector2, count: int, color: Color) -> void:
	var square := Rect2(center + Vector2(RADIUS - 6.0, -RADIUS - 4.0), Vector2(LOAD_SIZE, LOAD_SIZE))
	draw_rect(square, color)
	draw_rect(square, Color(0, 0, 0, 0.8), false, 1.5)
	var at := square.position + Vector2(LOAD_SIZE + 2.0, LOAD_SIZE - 1.0)
	var text := str(count)
	draw_string_outline(font, at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, LOAD_FONT_SIZE, 3,
		Color(0, 0, 0, 0.9))
	draw_string(font, at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, LOAD_FONT_SIZE, Color.WHITE)


# Text centered on `at`, with a dark outline.
func _draw_label(font: Font, at: Vector2, text: String, size: int, color: Color) -> void:
	var width := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, size).x
	var start := at + Vector2(-width / 2.0, 0)
	draw_string_outline(font, start, text, HORIZONTAL_ALIGNMENT_LEFT, -1, size, 4,
		Color(0, 0, 0, 0.8))
	draw_string(font, start, text, HORIZONTAL_ALIGNMENT_LEFT, -1, size, color)
