# Offline sandbox: a generated map with colonists, a camera, speed keys
# (Space pauses, 1 to 3 pick the speed), and a small panel to pick the
# seed and drop items in the middle of the screen. Opened from the menu;
# nothing here touches the network.
extends Node2D

const MAP_SIZE := Vector2i(250, 250)

@onready var _map: Node2D = $MapView
@onready var _camera: Camera2D = $Camera
@onready var _colonists: Node2D = $Colonists
@onready var _banner: Label = %Banner
@onready var _seed_field: LineEdit = %SeedField
@onready var _tile_label: Label = %TileLabel
@onready var _speed_label: Label = %SpeedLabel

## The speed to go back to when unpausing.
var _last_speed := 1


func _ready() -> void:
	var info: Object = ClassDB.instantiate("WyrmwireInfo")
	_banner.text = info.banner()
	%GenerateButton.pressed.connect(_on_generate_pressed)
	%NewMapButton.pressed.connect(_on_new_map_pressed)
	%DropStoneButton.pressed.connect(func() -> void: _drop("stone"))
	%DropWoodButton.pressed.connect(func() -> void: _drop("wood"))
	%BackButton.pressed.connect(func() -> void: get_tree().change_scene_to_file("res://menu.tscn"))
	_seed_field.text_submitted.connect(func(_text: String) -> void: _on_generate_pressed())
	_on_new_map_pressed()


func _process(_delta: float) -> void:
	var tile := Vector2i((get_global_mouse_position() / 32.0).floor())
	var what: String = _map.tile_name_at(tile.x, tile.y)
	_tile_label.text = "Tile %d, %d: %s" % [tile.x, tile.y, what] if what else ""
	var speed: int = _map.speed()
	var speed_text := "Paused" if speed == 0 else "Speed %dx" % speed
	_speed_label.text = "%s, tick %d" % [speed_text, _map.tick()]


# Drops 100 of an item at the tile in the middle of the screen.
func _drop(item: String) -> void:
	var tile := Vector2i((_camera.get_screen_center_position() / 32.0).floor())
	if not _map.drop_items(tile.x, tile.y, item, 100):
		_tile_label.text = "No room nearby for 100 %s." % item


func _unhandled_input(event: InputEvent) -> void:
	if event.is_action_pressed("game_pause"):
		var speed: int = _map.speed()
		if speed == 0:
			_map.set_speed(_last_speed)
		else:
			_last_speed = speed
			_map.set_speed(0)
	else:
		for speed in [1, 2, 3]:
			if event.is_action_pressed("game_speed_%d" % speed):
				_last_speed = speed
				_map.set_speed(speed)


func _on_generate_pressed() -> void:
	var text := _seed_field.text.strip_edges()
	if not text.is_valid_int():
		_seed_field.text = str(_map.map_seed())
		return
	_generate(text.to_int())


func _on_new_map_pressed() -> void:
	_generate(randi())


func _generate(map_seed: int) -> void:
	_colonists.clear_selection()
	_map.generate(map_seed, MAP_SIZE.x, MAP_SIZE.y)
	_seed_field.text = str(map_seed)
	_camera.fit(Rect2(Vector2.ZERO, _map.map_pixel_size()))
