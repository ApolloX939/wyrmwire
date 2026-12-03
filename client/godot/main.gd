# Dev view: a generated map with a camera, and a small panel to pick the
# seed. Temporary, until menus and networking exist.
extends Node2D

const MAP_SIZE := Vector2i(250, 250)

@onready var _map: Node2D = $MapView
@onready var _camera: Camera2D = $Camera
@onready var _banner: Label = %Banner
@onready var _seed_field: LineEdit = %SeedField
@onready var _tile_label: Label = %TileLabel


func _ready() -> void:
	var info: Object = ClassDB.instantiate("WyrmwireInfo")
	_banner.text = info.banner()
	%GenerateButton.pressed.connect(_on_generate_pressed)
	%NewMapButton.pressed.connect(_on_new_map_pressed)
	_seed_field.text_submitted.connect(func(_text: String) -> void: _on_generate_pressed())
	_on_new_map_pressed()


func _process(_delta: float) -> void:
	var tile := Vector2i((get_global_mouse_position() / 32.0).floor())
	var terrain: String = _map.terrain_name_at(tile.x, tile.y)
	_tile_label.text = "Tile %d, %d: %s" % [tile.x, tile.y, terrain] if terrain else ""


func _on_generate_pressed() -> void:
	var text := _seed_field.text.strip_edges()
	if not text.is_valid_int():
		_seed_field.text = str(_map.map_seed())
		return
	_generate(text.to_int())


func _on_new_map_pressed() -> void:
	_generate(randi())


func _generate(map_seed: int) -> void:
	_map.generate(map_seed, MAP_SIZE.x, MAP_SIZE.y)
	_seed_field.text = str(map_seed)
	_camera.fit(Rect2(Vector2.ZERO, _map.map_pixel_size()))
