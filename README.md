<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/logo-dark-bg.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/branding/logo-light-bg.svg">
    <img alt="Wyrmwire: Old magic. New machines. A living world." src="assets/branding/logo-light-bg.svg" width="560">
  </picture>
</h1>

## Layout

| Folder | What it is |
| ------ | ---------- |
| `world-server/` | World server (`wyrmwire-world-server`): runs one persistent world |
| `account-service/` | Account service (`wyrmwire-account-service`): accounts, codexes, world directory |
| `client/extension/` | Client's Rust GDExtension (`wyrmwire-client`) |
| `client/godot/` | Godot project |
| `shared/sim/` | Game rules and simulation (`wyrmwire-sim`) |
| `shared/protocol/` | Network messages (`wyrmwire-protocol`) |
| `shared/transport/` | Network transport: UDP encrypted with Noise, renet channels (`wyrmwire-transport`) |
| `assets/branding/` | Icon and logos |
| `tools/` | Python scripts that build the game's font and the logos |
| `docs/`, `plans/` | Design docs and per-topic progress |

## Development

Requirements: Rust (rustup installs the pinned version from `rust-toolchain.toml`), Godot 4.7.2, Node.js (for the spell check), Python with fontTools and pytest (only to rebuild the font or logos), Docker (for the dev stack), and [cargo-make](https://github.com/sagiegurari/cargo-make).

```sh
git config core.hooksPath .githooks   # once per clone: format, lint, and spell checks
export GODOT=/path/to/godot           # the Godot 4.7.2 executable

cargo make test-all     # fmt, clippy, Rust tests, Godot smoke test
cargo make run-client   # open the game: log in, or try the offline sandbox
cargo make dev-up       # PostgreSQL, account service, and world server in Docker
cargo make godot-online # with the services running: play the dev world headless
```

The project uses US English.
