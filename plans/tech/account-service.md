# Plan: Account service

Design: [docs/tech/account-service.md](../../docs/tech/account-service.md)

**Status:** In progress

## Done

- Created this topic, gathering account service decisions from the architecture and networking topics.
- Decided on username and password sign-up, with Argon2 hashing.
- Decided on 10 recovery codes at sign-up, and no recovery without one.
- Decided recovery requests and ban appeals go through an in-client help option at login, with appeals limited to one per 30 days.
- Decided the starter admin is created by a command-line command, and all other global admin work happens in the client.
- Decided on PostgreSQL storage.
- Decided connected players keep playing during an outage.
- Decided codex entries are saved as they're learned, queued if the service is down.
- Wrote the summary and diagram in the Design section.

## Next

- Answer the remaining open questions in the design doc.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered sign-in, recovery, admin, ban appeals, storage, outages, and codex sync. Wrote the summary.
