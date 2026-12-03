# Architecture overview

How the pieces of the game fit together.

Plan: [plans/tech/architecture.md](../../plans/tech/architecture.md)

## Decided

- Server: Rust, async.
- Client: Godot with Rust.
- The server is authoritative: it runs the whole simulation. Clients send commands and display the state they receive, and predict locally so the game feels responsive.
- Game rules and data types live in a shared simulation crate used by both the server and the client. The client uses it for prediction.
- The single-player tutorial runs on an embedded server: the client starts the server code on the player's machine, so single-player and multiplayer share one code path.
- The repo is a monorepo: one Cargo workspace (simulation, protocol, server, and the client's Godot extension), plus the Godot project, docs, and assets.
- A central account service, which the developer runs, holds player accounts and each player's [codex](../world/story.md). World servers check logins with it.
- Worlds are hosted on a standalone, self-hosted server program that anyone can run on a PC or a VPS. The host is whoever runs it.
- Simulation detail depends on who's online:
  - Local maps with an online player run at full detail.
  - Local maps whose owners are offline, and unsettled maps, run a cheaper, coarser update and catch up in detail when visited.
- World state is stored in a PostgreSQL database. Dockerized setups are supported and preferred.

## Design

```
        +-------------------------+
        |  Account service        |  accounts, codex
        |  (central, dev-run)     |
        +-----------+-------------+
                    | login checks
   +----------------+-----------------+
   |  World server (self-hosted)      |
   |  Rust async, authoritative       |
   |  uses: sim crate, protocol crate |
   |  full sim: online players' maps  |
   |  coarse sim: everything else     |
   +------+-------------------+-------+
          |                   |
     PostgreSQL           clients (Godot + Rust)
     (world state)        uses: sim crate (prediction),
                                protocol crate
```

Repo layout (one Cargo workspace):

```
crates/
  sim/        game rules, world, data types (shared)
  protocol/   network messages (shared)
  server/     world server
  client/     Godot extension (GDExtension)
  accounts/   central account service
godot/        Godot project
docs/  plans/  assets/
```

A host runs the world server, ideally with PostgreSQL in Docker. Players log in through the central account service, connect to the world server, and send commands. The server runs everything authoritatively, at full detail where players are online and coarsely elsewhere, while clients predict locally to stay responsive. The tutorial uses the same server code, started inside the client.

The crate names and the `accounts/` crate above are a starting layout, not a decision.

## Open questions

- Offline colonies must keep working on their priorities, and the storyteller still sends them (gentler) events. What does the coarse update simulate for an offline colony, and how does catch-up produce the summary report a returning player sees ([gameplay loop](../game/gameplay-loop.md))?
- Can other players visit an offline colony's map (for example, by caravan to trade at its trade post)? If so, does their visit bring that map up to full detail?
- Does the central account service do anything besides accounts and codexes (for example, a list of public worlds, or server versions)?
- Does the embedded tutorial server use PostgreSQL too, or a lighter store such as SQLite?
- Which Godot version and Rust binding? (See [client](client.md).)
