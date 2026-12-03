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

## Next

- Review the decisions and summary.
- At setup: confirm renet's core still works with a custom transport.
- During prototyping: set the postcard/bincode size threshold.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered transport, encryption, handshake pattern, state sync, message format, and account service protocol. Wrote the summary.
- 2026-12-02: Answered server keys, reliability library, format rule, login checks, disconnects, and lag.
- 2026-12-02: Answered ticket checking and world server registration.
- 2026-12-02: Answered ticket lifetime and how bans reach connected players.
