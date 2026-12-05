# Draws stockpile zones under the items: a faint tint in the hauling
# color over each tile, and a thin line along the zone's outside edges.
extends Node2D

const TILE := 32.0
const TINT_ALPHA := 0.15
const EDGE_ALPHA := 0.7
const EDGE_WIDTH := 1.5
## Edge bits, as MapView.zones_in gives them.
const EDGE_UP := 1
const EDGE_RIGHT := 2
const EDGE_DOWN := 4
const EDGE_LEFT := 8

@export var map_view: Node2D


func _process(_delta: float) -> void:
	queue_redraw()


func _draw() -> void:
	var view := get_viewport()
	var shown: Rect2 = view.get_canvas_transform().affine_inverse() * view.get_visible_rect()
	var from := Vector2i((shown.position / TILE).floor())
	var to := Vector2i((shown.end / TILE).floor())
	var tint := Color(WorkColors.HAULING, TINT_ALPHA)
	var edge := Color(WorkColors.HAULING, EDGE_ALPHA)
	# Lines sit just inside the zone and run on into the next tile's, so
	# they join without gaps.
	var inset := EDGE_WIDTH / 2.0
	for zone: Dictionary in map_view.zones_in(from, to):
		var corner := Vector2(zone["tile"]) * TILE
		draw_rect(Rect2(corner, Vector2(TILE, TILE)), tint)
		var edges: int = zone["edges"]
		var left := corner.x + (inset if edges & EDGE_LEFT else 0.0)
		var right := corner.x + TILE - (inset if edges & EDGE_RIGHT else 0.0)
		var top := corner.y + (inset if edges & EDGE_UP else 0.0)
		var bottom := corner.y + TILE - (inset if edges & EDGE_DOWN else 0.0)
		if edges & EDGE_UP:
			draw_line(Vector2(left, top), Vector2(right, top), edge, EDGE_WIDTH)
		if edges & EDGE_RIGHT:
			draw_line(Vector2(right, top), Vector2(right, bottom), edge, EDGE_WIDTH)
		if edges & EDGE_DOWN:
			draw_line(Vector2(left, bottom), Vector2(right, bottom), edge, EDGE_WIDTH)
		if edges & EDGE_LEFT:
			draw_line(Vector2(left, top), Vector2(left, bottom), edge, EDGE_WIDTH)
