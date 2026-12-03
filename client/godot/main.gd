extends Control

@onready var _label: Label = $Label


func _ready() -> void:
	var info: Object = ClassDB.instantiate("WyrmwireInfo")
	_label.text = "%s\nOld magic. New machines. A living world." % info.banner()
