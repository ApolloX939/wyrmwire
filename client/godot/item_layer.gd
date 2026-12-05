# Draws the stacks of items lying on the map: a square in the item's color
# with the count in its corner, for the tiles on screen only.
extends Node2D

const TILE := 32.0
const FONT_SIZE := 12

@export var map_view: Node2D


func _process(_delta: float) -> void:
	queue_redraw()


func _draw() -> void:
	var view := get_viewport()
	var shown: Rect2 = view.get_canvas_transform().affine_inverse() * view.get_visible_rect()
	var from := Vector2i((shown.position / TILE).floor())
	var to := Vector2i((shown.end / TILE).floor())
	var font := ThemeDB.fallback_font
	for stack: Dictionary in map_view.stacks_in(from, to):
		var corner := Vector2(stack["tile"]) * TILE
		var square := Rect2(corner + Vector2(5, 5), Vector2(TILE - 10, TILE - 10))
		draw_rect(square, stack["color"])
		draw_rect(square, Color(0, 0, 0, 0.7), false, 1.5)
		var text := str(stack["count"])
		var width := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, FONT_SIZE).x
		var at := corner + Vector2(TILE - 2.0 - width, TILE - 2.0)
		draw_string_outline(font, at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, FONT_SIZE, 3,
			Color(0, 0, 0, 0.9))
		draw_string(font, at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, FONT_SIZE, Color.WHITE)
