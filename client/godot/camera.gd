# Map camera: pan with keys or middle-mouse drag, zoom with the wheel
# toward the cursor. Every control is an input action (Project Settings >
# Input Map), so it can be rebound.
extends Camera2D

## Pan speed in screen pixels per second.
@export var pan_speed: float = 900.0
## Each zoom step multiplies or divides the zoom by this.
@export var zoom_step: float = 1.15
@export var min_zoom: float = 0.05
@export var max_zoom: float = 4.0


func _process(delta: float) -> void:
	var direction := Input.get_vector(
		"camera_pan_left", "camera_pan_right", "camera_pan_up", "camera_pan_down"
	)
	position += direction * pan_speed * delta / zoom.x


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion and Input.is_action_pressed("camera_drag"):
		position -= event.relative / zoom.x
	elif event.is_action_pressed("camera_zoom_in"):
		_zoom_by(zoom_step, event)
	elif event.is_action_pressed("camera_zoom_out"):
		_zoom_by(1.0 / zoom_step, event)


## Shows the whole rectangle (in world pixels), centered.
func fit(rect: Rect2) -> void:
	var view := get_viewport_rect().size
	var fit_zoom := minf(view.x / rect.size.x, view.y / rect.size.y) * 0.95
	zoom = Vector2.ONE * clampf(fit_zoom, min_zoom, max_zoom)
	position = rect.get_center()


# Zooms, keeping the point under the mouse in place (or the screen center
# for keys).
func _zoom_by(factor: float, event: InputEvent) -> void:
	var view := get_viewport_rect().size
	var anchor := view / 2.0
	if event is InputEventMouse:
		anchor = event.position
	var offset := anchor - view / 2.0
	var world_point := position + offset / zoom.x
	var new_zoom := clampf(zoom.x * factor, min_zoom, max_zoom)
	zoom = Vector2.ONE * new_zoom
	position = world_point - offset / new_zoom
