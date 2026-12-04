# A world server's world: the map and colonists from the Net autoload, the
# camera, and a bar with the world's name, its tick, and Leave. Speed keys
# do nothing here: the server sets the pace. Back to the menu on leaving,
# being dropped, or being logged out, saying why.
class_name WorldScreen
extends Node2D

## The world's name for the bar, set by the menu before joining.
static var world_name := ""

@onready var _map: Node2D = $MapView
@onready var _camera: Camera2D = $Camera
@onready var _state: Label = %StateLabel
@onready var _tile_label: Label = %TileLabel


func _ready() -> void:
	%WorldLabel.text = world_name
	%LeaveButton.pressed.connect(_on_leave_pressed)
	Net.left.connect(_back_to_menu)
	Net.account_closed.connect(_back_to_menu)
	_map.follow(Net)
	_camera.fit(Rect2(Vector2.ZERO, _map.map_pixel_size()))


func _process(_delta: float) -> void:
	_state.text = "Tick %d" % _map.tick() if Net.in_world() else "Not connected"
	var tile := Vector2i((get_global_mouse_position() / 32.0).floor())
	var terrain: String = _map.terrain_name_at(tile.x, tile.y)
	_tile_label.text = "Tile %d, %d: %s" % [tile.x, tile.y, terrain] if terrain else ""


func _on_leave_pressed() -> void:
	Net.leave()
	_back_to_menu("")


func _back_to_menu(text: String) -> void:
	Menu.notice = text
	get_tree().change_scene_to_file("res://menu.tscn")
