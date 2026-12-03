# Architecture overview

How the pieces of the game fit together.

Plan: [plans/tech/architecture.md](../../plans/tech/architecture.md)

## Decided

- Server: Rust, async.
- Client: Godot with Rust.
- The server is authoritative: it runs the whole simulation. Clients send commands and display the state they receive, and predict locally so the game feels responsive.
- Game rules and data types live in a shared simulation crate used by both the server and the client. The client uses it for prediction.
- The single-player tutorial runs on an embedded server: the client starts the server code on the player's machine, so single-player and multiplayer share one code path. The tutorial keeps its state in memory only, with no database.
- The repo is a monorepo: one Cargo workspace at the root, with each program in its own top-level folder (world server, account service, client) and the shared crates under `shared/`. Crates are named `wyrmwire-*`.
- A central account service ([details](account-service.md)), which the developer runs, holds player accounts and each player's [codex](../world/story.md). World servers check logins with it. It also provides:
  - a world directory, where hosts list their worlds (public or by invite) so players can find them,
  - version checks, telling clients and servers which game versions are current or compatible,
  - a friends list, showing which worlds friends are in.
- Worlds are hosted on a standalone, self-hosted server program that anyone can run on a PC or a VPS. The host is whoever runs it.
- Simulation detail depends on who's looking:
  - A local map runs at full detail while a player is viewing it. An online player's other maps (for example, outposts they aren't viewing) use the coarse update, and catch up when the player switches to them ([client](client.md)).
  - Local maps whose owners are offline, and unsettled maps, also run a cheaper, coarser update and catch up in detail when visited.
  - The coarse update is an aggregate model with no individual pathfinding. Every batch of time, it computes totals from priorities, colonists' skills, and stock: work done, resources produced and used, needs, mood and health trends, and regrowth. Events are resolved with simplified rules (for example, defense strength against event strength). Results and events are logged.
  - On catch-up, the coarse results are applied to the detailed map (items placed in stockpiles, buildings progressed, injuries applied), then full detail resumes. The returning player's summary report ([gameplay loop](../game/gameplay-loop.md)) comes from the coarse log.
  - Other players can visit an offline colony's map, for example to trade at its trade post. The map catches up and switches to full detail while they're there. The colony stays shielded from them ([concept](../game/concept.md)).
  - After the last visitor leaves, the map stays at full detail until any fight or event in progress is over, then drops back to the coarse update.
  - How often the coarse update runs will be a server setting, tuned during prototyping.
- World state is stored in a PostgreSQL database. Dockerized setups are supported and preferred.

## Design

```
        +-------------------------+
        |  Account service        |  accounts, codex, world
        |                         |  directory, versions, friends
        |  (central, dev-run)     |
        +-----------+-------------+
                    | login checks
   +----------------+-----------------+
   |  World server (self-hosted)      |
   |  Rust async, authoritative       |
   |  uses: sim crate, protocol crate |
   |  full sim: maps being viewed     |
   |  coarse sim: everything else     |
   +------+-------------------+-------+
          |                   |
     PostgreSQL           clients (Godot + Rust)
     (world state)        uses: sim crate (prediction),
                                protocol crate
```

Repo layout (one Cargo workspace, set up 2026-12-02):

```
Cargo.toml            workspace
world-server/         wyrmwire-world-server     (binary)
account-service/      wyrmwire-account-service  (binary)
client/
  extension/          wyrmwire-client           (Rust GDExtension)
  godot/              Godot project
shared/
  sim/                wyrmwire-sim       game rules, world, data types
  protocol/           wyrmwire-protocol  network messages
  transport/          wyrmwire-transport UDP + Noise + renet
dev/                  dev stack files (PostgreSQL init)
docs/  plans/  assets/
```

A host runs the world server, ideally with PostgreSQL in Docker. Players log in through the central account service, connect to the world server, and send commands. The server runs everything authoritatively, at full detail on maps players are viewing and coarsely elsewhere, while clients predict locally to stay responsive. Offline colonies run on an aggregate model that logs what happened; when anyone arrives, the results are applied to the map and full detail resumes. The tutorial uses the same server code, started inside the client and kept in memory.

## Open questions

None for now. The coarse update rate is deferred to prototyping, and the Godot version and Rust binding are in [client](client.md).
