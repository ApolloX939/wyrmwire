# The menu: log in (or sign up, or recover with a code), see new recovery
# codes once, and pick a world. Talks to the account service through the
# Net autoload; joining a world opens the world scene.
class_name Menu
extends Control

## Text to show when the menu opens, such as why the player left a world.
static var notice := ""

@onready var _status: Label = %Status
@onready var _login: Control = %Login
@onready var _codes: Control = %Codes
@onready var _worlds: Control = %Worlds
@onready var _username: LineEdit = %UsernameField
@onready var _password: LineEdit = %PasswordField
@onready var _recover_rows: Control = %RecoverRows
@onready var _code: LineEdit = %CodeField
@onready var _new_password: LineEdit = %NewPasswordField
@onready var _codes_text: Label = %CodesText
@onready var _saved: CheckBox = %SavedCheck
@onready var _codes_done: Button = %CodesDoneButton
@onready var _welcome: Label = %Welcome
@onready var _world_list: ItemList = %WorldList


func _ready() -> void:
	Net.signed_up.connect(_on_signed_up)
	Net.logged_in.connect(_on_logged_in)
	Net.refused.connect(_on_refused)
	Net.recovery_codes.connect(_show_codes)
	Net.account_closed.connect(_on_account_closed)
	Net.joined.connect(_on_joined)
	Net.left.connect(_on_refused)

	%LogInButton.pressed.connect(_on_log_in_pressed)
	%SignUpButton.pressed.connect(_on_sign_up_pressed)
	%ForgotButton.pressed.connect(func() -> void: _recover_rows.visible = not _recover_rows.visible)
	%RecoverButton.pressed.connect(_on_recover_pressed)
	%OfflineButton.pressed.connect(func() -> void: get_tree().change_scene_to_file("res://sandbox.tscn"))
	_password.text_submitted.connect(func(_text: String) -> void: _on_log_in_pressed())
	%CopyButton.pressed.connect(func() -> void: DisplayServer.clipboard_set(_codes_text.text))
	_saved.toggled.connect(func(on: bool) -> void: _codes_done.disabled = not on)
	_codes_done.pressed.connect(_show_worlds)
	%JoinButton.pressed.connect(_on_join_pressed)
	_world_list.item_activated.connect(func(_index: int) -> void: _on_join_pressed())
	%NewCodesButton.pressed.connect(_on_new_codes_pressed)
	%LogOutButton.pressed.connect(_on_log_out_pressed)

	for world_name in Net.world_names():
		_world_list.add_item(world_name)
	if _world_list.item_count > 0:
		_world_list.select(0)

	if Net.username() != "":
		_show_worlds()
	else:
		_show_login()
	_say(Net.setup_problem() if Net.setup_problem() != "" else notice)
	notice = ""


func _show_login() -> void:
	_show(_login)
	_username.text = _username.text if _username.text else Net.last_username()
	_password.text = ""
	_recover_rows.visible = false
	(_password if _username.text else _username).grab_focus()


func _show_codes(codes: PackedStringArray) -> void:
	_show(_codes)
	_codes_text.text = "\n".join(codes)
	_saved.button_pressed = false
	_codes_done.disabled = true


func _show_worlds() -> void:
	_show(_worlds)
	_welcome.text = "Logged in as %s" % Net.username()


func _show(panel: Control) -> void:
	for each in [_login, _codes, _worlds]:
		each.visible = each == panel
	_busy(false)
	_say("")


## Greys out the buttons while waiting for an answer.
func _busy(waiting: bool) -> void:
	for button in get_tree().get_nodes_in_group("menu_buttons"):
		button.disabled = waiting


func _say(text: String) -> void:
	_status.text = text
	_status.visible = text != ""


func _on_log_in_pressed() -> void:
	_busy(true)
	_say("Logging in...")
	Net.log_in(_username.text.strip_edges(), _password.text)


func _on_sign_up_pressed() -> void:
	_busy(true)
	_say("Signing up...")
	Net.sign_up(_username.text.strip_edges(), _password.text)


func _on_recover_pressed() -> void:
	_busy(true)
	_say("Recovering...")
	Net.recover(_username.text.strip_edges(), _code.text.strip_edges(), _new_password.text)


func _on_join_pressed() -> void:
	var picked := _world_list.get_selected_items()
	if picked.is_empty():
		_say("Pick a world.")
		return
	WorldScreen.world_name = _world_list.get_item_text(picked[0])
	_busy(true)
	_say("Joining %s..." % WorldScreen.world_name)
	Net.join(picked[0])


func _on_new_codes_pressed() -> void:
	_busy(true)
	_say("Making new recovery codes...")
	Net.new_recovery_codes()


func _on_log_out_pressed() -> void:
	Net.log_out()
	_show_login()


func _on_signed_up(_username_text: String, codes: PackedStringArray) -> void:
	_show_codes(codes)


func _on_logged_in(_username_text: String) -> void:
	_code.text = ""
	_new_password.text = ""
	_show_worlds()


func _on_refused(text: String) -> void:
	_busy(false)
	_say(text)


func _on_account_closed(text: String) -> void:
	_show_login()
	_say(text)


func _on_joined() -> void:
	get_tree().change_scene_to_file("res://world.tscn")
