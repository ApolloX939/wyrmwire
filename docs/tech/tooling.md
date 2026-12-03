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
  - a dependency audit (for example, `cargo audit` or `cargo deny`) for security advisories and licenses.
- CI doesn't build or export anything for now. That will be revisited once distribution is decided.

### Testing

- The project uses four kinds of tests:
  - unit tests per crate, especially for the simulation rules,
  - determinism tests, checking that the simulation gives identical results for the same inputs, so client prediction matches the server,
  - integration tests that start a world server and the account service (with PostgreSQL in Docker) and connect test clients,
  - coarse-versus-full checks, comparing the coarse model's results against full simulation over the same period to keep them close.
- How much testing each topic or milestone gets is decided case by case, to fit the developer's schedule. Ask before each one.

### Distribution

- The world server and account service are built from source by whoever hosts them, for now.
- How client builds are distributed isn't decided yet.

### Local development

- A docker-compose dev stack starts PostgreSQL, the account service, and a world server locally with one command.
- Pre-commit checks run format and lint before each commit. They're a hook script kept in the repo, `.githooks/pre-commit`, enabled once per clone with `git config core.hooksPath .githooks`.
- The pre-commit hook also spell-checks the staged files with cSpell (version 10.7.0, through npx, so it needs Node.js). Unknown words block the commit and are listed with file and line. The fix is to correct the spelling or add the word to `cSpell.words` in `.vscode/settings.json`.
- The project uses US English. `.vscode/settings.json` sets cSpell to `en-US` and holds the project's word list, which both the editor and the hook use.
- The Rust toolchain is pinned with `rust-toolchain.toml`. The Godot version is recorded in the repo and checked by tooling.
- cargo-make is the task runner for common commands, such as building the client extension, running the server, and running tests.

## Design

GitHub Actions keeps the code tidy and tested on Windows and Linux: formatting, clippy, tests, and a dependency audit on every push. Builds stay local for now. Locally, pinned Rust and Godot versions keep builds consistent, cargo-make wraps the common commands, one docker-compose command brings up the whole server side, and a repo hook script catches formatting and lint problems before they reach a commit. Hosts build the server and account service from source. Testing covers rules, determinism, the full server stack, and how closely the coarse model tracks the real one, with the depth chosen per milestone.

## Open questions

- How will client builds be distributed (GitHub Releases, itch.io, Steam later)? Deferred.
