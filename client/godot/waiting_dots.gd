# A waiting animation: three marks in a row that each show as a dot or a
# tall bar, stepping through FRAMES and starting over. Add it to any
# Control layout; it fills its rectangle, keeping the marks centered.
# Nothing uses it yet.
class_name WaitingDots
extends Control

## For each frame, whether each mark (left, middle, right) is a bar.
const FRAMES: Array = [
	[false, false, false],
	[false, true, false],
	[true, false, true],
	[true, true, false],
	[false, true, true],
	[true, true, true],
]

@export var color := Color.WHITE
## How long each frame shows, in seconds.
@export var frame_seconds := 0.15

## The frame showing, an index into FRAMES.
var frame := 0
var _elapsed := 0.0


func _init() -> void:
	custom_minimum_size = Vector2(24, 16)


func _process(delta: float) -> void:
	if not is_visible_in_tree():
		return
	_elapsed += delta
	if _elapsed < frame_seconds:
		return
	var steps := int(_elapsed / frame_seconds)
	_elapsed -= steps * frame_seconds
	frame = (frame + steps) % FRAMES.size()
	queue_redraw()


func _draw() -> void:
	# A mark is a dot, or a bar as tall as the rectangle with round ends.
	var radius := minf(size.x / 9.0, size.y / 6.0)
	var gap := size.x / 3.0
	var middle := size.y / 2.0
	var half_bar := size.y / 2.0 - radius
	var shapes: Array = FRAMES[frame]
	for i in shapes.size():
		var x := gap * (i + 0.5)
		if shapes[i]:
			var top := Vector2(x, middle - half_bar)
			var bottom := Vector2(x, middle + half_bar)
			draw_rect(Rect2(top - Vector2(radius, 0), Vector2(radius * 2.0, bottom.y - top.y)), color)
			draw_circle(top, radius, color)
			draw_circle(bottom, radius, color)
		else:
			draw_circle(Vector2(x, middle), radius, color)
