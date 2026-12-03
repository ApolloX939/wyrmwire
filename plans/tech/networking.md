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

## Next

- Answer the remaining open questions in the design doc.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered transport, encryption, handshake pattern, state sync, message format, and account service protocol. Wrote the summary.
