# Build, tooling, and CI

How the project is built, tested, checked, and shared.

Plan: [plans/tech/tooling.md](../../plans/tech/tooling.md)

## Decided

### CI

- CI runs on GitHub Actions.
- CI runs on both Windows and Linux, the two client platforms.
- On each push and pull request, CI runs:
  - format and lint checks: `cargo fmt --check` and `cargo clippy` with warnings treated as errors,
  - tests for the workspace,
  - on Linux, the database tests too, against a PostgreSQL service,
  - a dependency audit (for example, `cargo audit` or `cargo deny`) for security advisories and licenses.
- CI doesn't build or export anything for now. That will be revisited once distribution is decided.

### Testing

- The project uses four kinds of tests:
  - unit tests per crate, especially for the simulation rules,
  - determinism tests, checking that the simulation gives identical results for the same inputs, so client prediction matches the server,
  - integration tests that start a world server and the account service (with PostgreSQL in Docker) and connect test clients,
  - coarse-versus-full checks, comparing the coarse model's results against full simulation over the same period to keep them close.
- The sim has determinism tests (`shared/sim/tests/determinism.rs`): a seeded script of commands (terrain changes, move orders, work and haul marks, priorities, and stockpiles, on a map with trees and stacks of items) runs for 1,000 ticks, and the state hash must match between runs, between maps run side by side, and against a recorded value. CI runs them on Windows and Linux, so they also catch platforms disagreeing. The random generator has a similar recorded-values test.
- Benchmarks use criterion, covering the sim's tick, state hash, tile map, map generation, item drops, pathfinding and region labeling, walking, working, and hauling colonists, network messages, and random numbers, mostly on 250x250 and 400x400 maps, the transport's handshakes, packet encryption, and message throughput, the world server's work per tick for 1, 8, and 16 players and per snapshot sent, and the account service's ticket signing and checking and a login at the production Argon2 cost. They run locally with `cargo make bench`, not in CI.
- Tests that need PostgreSQL are marked `#[ignore]`, so a plain `cargo test` skips them. `cargo make test-db` runs them against the dev database (`docker compose up -d postgres` first). Each one gets its own throwaway database.
- How much testing each topic or milestone gets is decided case by case, to fit the developer's schedule. Ask before each one.

### Distribution

- The world server and account service are built from source by whoever hosts them, for now.
- How client builds are distributed isn't decided yet.

### Local development

- A docker-compose dev stack starts PostgreSQL, the account service, and a world server locally with one command.
- Pre-commit checks run format and lint before each commit. They're a hook script kept in the repo, `.githooks/pre-commit`, enabled once per clone with `git config core.hooksPath .githooks`.
- The pre-commit hook also spell-checks the staged files with cSpell (version 10.7.0, through npx, so it needs Node.js). Unknown words block the commit and are listed with file and line. The fix is to correct the spelling or add the word to `cSpell.words` in `.vscode/settings.json`.
- The project uses US English. `.vscode/settings.json` sets cSpell to `en-US` and holds the project's word list, which both the editor and the hook use.
- The Rust toolchain is pinned to 1.100.1 with `rust-toolchain.toml`. The Godot version (4.7.2) is in `client/godot/GODOT_VERSION`, and `cargo make godot-version-check` compares it with the installed Godot.
- cargo-make is the task runner (`Makefile.toml`). Godot tasks find Godot through the `GODOT` environment variable (the path to the Godot executable; default `godot` on the PATH). Main tasks:
  - `test-all`: format check, clippy, Rust tests, and the Godot smoke test,
  - `godot-smoke`: builds the extension and checks, in headless mode, that Godot loads it and its scenes,
  - `godot-online`: in headless mode, signs up a new account on the running dev services, joins the dev world, and plays it, then logs in, joins, and leaves again through the screens (start `run-account` and `run-world`, or `dev-up`, first; each run adds an account),
  - `run-world`, `run-account`, `run-client` (`run-account` uses `dev/account-service.local.toml`, which points at the dev stack's PostgreSQL and keeps its keys in git-ignored files in `dev/`; `run-world` uses `dev/world-server.local.toml`, which saves the world to the dev stack's `wyrmwire_world` database; both use the checked-in dev keys in `dev/keys/`, so the dev world checks real tickets),
  - `dev-up` and `dev-down`: the Docker dev stack,
  - `world-reset`: clears the saved dev world, so the world server makes a new one (needed after a save format change; stop the world server first),
  - `deny`: the dependency audit,
  - `test-db`: all Rust tests, including the database tests,
  - `bench`: the sim, transport, world server, account service, and client benchmarks (criterion), with reports in `target/criterion/`,
  - `godot-font`: checks, in headless mode, that Godot loads the game's font, that it covers printable ASCII, and that labels use it by default,
  - `make-font`, `make-logos`, `test-font`: rebuild the font, redraw the logos, and test the font generator (Python scripts in `tools/`; they need Python with fontTools and pytest).
- The game's font, `client/godot/assets/fonts/wyrmwire.ttf`, is generated by `tools/make_font.py`, which holds every glyph as strokes on a 4 by 6 grid (the style comes from the Space Construct project's font). It covers printable ASCII only. `client/godot/project.godot` makes it the default for all text. The logos in `assets/branding/` draw their text with the same glyphs, as paths, through `tools/make_logos.py`; the icon in them is copied from `assets/branding/icon.svg`. After changing a glyph, run `make-font` and `make-logos` and commit the results.
- The pre-commit hook runs `cargo fmt --check` and clippy when Rust or Cargo files are staged, then the spell check.
- The dev stack (`docker-compose.yml`) runs PostgreSQL 19 with two databases (`wyrmwire_accounts` and `wyrmwire_world`), the account service, and a world server. Its password is for local development only. The account service there reads `dev/account-service.toml`, mounted into the container, and listens on UDP port 9100. The world server reads `dev/world-server.toml` and listens on UDP port 9000. Both mount the dev keys from `dev/keys/`.
- The dependency audit uses cargo-deny with `deny.toml`, in CI and through `cargo make deny`. Allowed licenses are Apache-2.0, BSD-2-Clause, BSD-3-Clause, MIT, MPL-2.0, Unicode-3.0, and Zlib.

## Design

GitHub Actions keeps the code tidy and tested on Windows and Linux: formatting, clippy, tests, and a dependency audit on every push. Builds stay local for now. Locally, pinned Rust and Godot versions keep builds consistent, cargo-make wraps the common commands, one docker-compose command brings up the whole server side, and a repo hook script catches formatting and lint problems before they reach a commit. Hosts build the server and account service from source. Testing covers rules, determinism, the full server stack, and how closely the coarse model tracks the real one, with the depth chosen per milestone.

## Open questions

- How will client builds be distributed (GitHub Releases, itch.io, Steam later)? Deferred.
