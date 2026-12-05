# Plan: Networking

Design: [docs/tech/networking.md](../../docs/tech/networking.md)

**Status:** In progress

## Done

- Decided on UDP with Noise (snow), using the IK pattern.
- Decided reliability comes from an existing library.
- Decided on snapshot plus deltas, for the viewed map and the world map only.
- Decided on postcard, with bincode for messages that exceed postcard's size.
- Decided the account service uses the same protocol.
- Wrote the summary and diagram in the Design section.
- Decided server keys come from the account service.
- Decided on renet's core channels for reliability.
- Decided on a size threshold for postcard versus bincode.
- Decided on signed login tickets.
- Decided on a one-minute disconnect grace period.
- Decided on client prediction with smooth correction and a connection-quality indicator.
- Rewrote the Design section.
- Decided tickets are only checked at connect time.
- Decided world servers register their address and key on startup, with heartbeats.
- Decided tickets last about 5 minutes and are fetched fresh for each connection.
- Decided account-service bans are pushed to world servers over the heartbeat link.
- Dropped bincode (unmaintained); postcard for everything, with a format byte.
- Built the world server and client messages, Hello and rejection reasons, and the version check.
- Built run-length encoded chunks.
- Built the sim conversions: snapshots, tick updates from ECS change flags, command checks, and rebuilding a client's map.
- Measured message sizes and speed; split colonist motion from routes to shrink tick updates.
- Set the size threshold: zstd (ruzstd) for messages over 8 KB.
- Added recorded-bytes tests.
- Confirmed renet 2's core has no built-in transport and works with ours (packets in and out).
- Decided the transport details: its own crate with a sans-IO core and a tokio UDP wrapper; Noise_IK_25519_ChaChaPoly_BLAKE2s; per-account client keys; tickets in Hello after the handshake; one reliable ordered channel; rate limits and timeouts.
- Built the transport: Noise sessions with replay checks, client and server cores, renet messages, disconnects, and the tokio UDP wrapper. Tested with unit tests, a lossy network simulation, and localhost UDP; benchmarked.
- Decided login tickets: Ed25519, naming the account, its key and one world server, 5 minutes with 30 s clock allowance; new rejection reasons; a second join by the same account replaces the first.
- Built tickets in the protocol crate: issuing, checking, and recorded bytes.
- Built the account service messages, and world servers checking tickets, with Closing sent to a connection replaced by the same account.
- Wired the transport into the client: a sans-IO connection driven from a non-blocking UDP socket on Godot's frame.
- Built the line move command (protocol version 2).
- Chunks carry a plant layer as well as terrain.
- Chunks list their stacks of items.
- Chunks list their work marks; colonists carry their priorities and job; commands mark work and set priorities.
- Snapshots and tick updates carry the work done on tiles, for progress pies.

## Next

- Review the decisions and summary.
- Consider cookies (like WireGuard's) if handshake floods from forged addresses become a problem.
- Remove colonists in tick updates once colonists can leave a map.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered transport, encryption, handshake pattern, state sync, message format, and account service protocol. Wrote the summary.
- 2026-12-02: Answered server keys, reliability library, format rule, login checks, disconnects, and lag.
- 2026-12-02: Answered ticket checking and world server registration.
- 2026-12-02: Answered ticket lifetime and how bans reach connected players.
- 2026-12-03: Built the world messages and their encoding. Switched to postcard only, set the compression threshold at 8 KB, and recorded the measured sizes.
- 2026-12-03: Built the transport: Noise over UDP with renet channels, tested and benchmarked.
- 2026-12-03: Answered login tickets; built them, the account service messages, and ticket checks in the world server.
- 2026-12-04: The client now uses the transport (built with the client's connection milestone).
