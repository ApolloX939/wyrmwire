# Architecture overview

How the pieces of the game fit together.

Plan: [plans/tech/architecture.md](../../plans/tech/architecture.md)

## Decided

- Server: Rust, async.
- Client: Godot with Rust.

## Design

_Not written yet._

## Open questions

- Does the single-player [tutorial](../game/tutorial.md) run entirely on the player's machine, or start a private local server behind the scenes?
- Is the server authoritative, or is the game simulated in lockstep on every client?
- What code is shared between the server and the client?
- How is the repo laid out (one Cargo workspace, separate crates)?
