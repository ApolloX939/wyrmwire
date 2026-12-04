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
- Decided recovery codes are single-use and can be regenerated.
- Decided help requests are handled by support and moderator roles, assignable by any admin.
- Decided only the starter admin can grant admin rights.
- Decided host tokens are generated in the client.
- Decided on rate limits, lockouts, recovery-code limits, and login alerts.
- Rewrote the Design summary.
- Set up the account-service crate: prints a startup banner and waits for Ctrl+C on Tokio.
- Decided the username, password, recovery code, and lockout rules.
- Built the account core as a library: sign-up, login, lockout, recovery with a code, and regenerating codes. Unit tests use an in-memory store and a test clock.
- Added the PostgreSQL store with sqlx migrations, and database tests (`cargo make test-db`).
- Added the TOML config file, and connecting with retries and running migrations at startup.
- Decided account keys and the login network API: one client-made key per account, replaced by login or recovery from another device (which disconnects the old one); Ed25519-signed tickets naming one world; the client stays connected and asks for tickets; two key files; UDP port 9100.
- Built the network API: account keys in the core and database, the service's two key files, ticket signing, a sans-IO sessions core (one reply per request, in order; logging in elsewhere closes the older connection), and the UDP loop running Argon2 jobs on the blocking pool. Tested with unit, database, in-process network, and real-binary tests; benchmarked.

## Next

- Review the decisions and summary.
- Rate limits per address, and login alerts.
- Cap how many requests a connection may queue while a job runs.
- World server registration and heartbeats, which will hand out the ticket-signing key.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered sign-in, recovery, admin, ban appeals, storage, outages, and codex sync. Wrote the summary.
- 2026-12-02: Answered recovery codes, help desk roles, granting admin, host tokens, and login protections.
- 2026-12-02: Set up the account-service crate skeleton.
- 2026-12-02: Built the account core and the PostgreSQL store.
- 2026-12-02: Added the config file, and connecting and migrating at startup.
- 2026-12-03: Answered account keys, tickets, and the login network API.
- 2026-12-03: Built account keys, tickets, and the login network API.
