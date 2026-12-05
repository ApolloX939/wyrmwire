# Account service

The central service the developer runs: accounts, codexes, the world directory, and more.

Plan: [plans/tech/account-service.md](../../plans/tech/account-service.md)

## Decided

### Role

- One central service, run by the developer ([architecture](architecture.md)).
- It holds player accounts and each player's [codex](../world/story.md).
- It provides the world directory, version checks, and a friends list.
- It speaks the same protocol as world servers: UDP with Noise ([networking](networking.md)).
- It stores its data in PostgreSQL, using sqlx and migrations, and runs in Docker like world servers.

### Accounts

- Players sign up with a username and password. Passwords are hashed with Argon2. No email is needed.
- At sign-up, the player gets 10 recovery codes. Account recovery needs one of them; without a code, an account can't be recovered.
- Each recovery code works once. While logged in, a player can generate a new set of 10, which cancels the old ones.
- Recovery is requested through a help option at the login screen, all inside the client.
- Login protections:
  - rate limits on login attempts, per address and per account,
  - a temporary lockout after several failed passwords,
  - the same limits on recovery-code attempts,
  - login alerts: on login, the player sees recent logins and failed attempts.
- Usernames are 3 to 20 ASCII letters, digits, and punctuation, except `/` and `\`. They're unique ignoring case and shown as typed.
- Passwords are 6 to 128 characters, with no required character types. All-digit passwords are refused.
- Recovery codes look like `XXXX-XXXX-XXXX`, using digits and capital letters except 0, O, 1, I, and L. Players can type them in any case, with or without dashes. They're stored as Argon2 hashes.
- Five failed passwords in a row lock login for 15 minutes. Recovery codes have their own count and lockout with the same numbers. Using a recovery code clears both lockouts.
- Wrong passwords and unknown usernames give the same error.

### Storage

- Accounts are kept in PostgreSQL, in the `accounts` and `recovery_codes` tables. An account's Noise public key is a nullable 32-byte column. Migrations are in `account-service/migrations/` and run through sqlx.
- Queries are checked at run time, not compile time. The database tests run every query.
- At startup, the service connects to PostgreSQL and runs any new migrations. While the database isn't up yet (connection refused, or PostgreSQL still starting), it retries every second until a time limit, then exits with an error. Other errors, such as a wrong password, stop it right away.

### Config

- The service reads a TOML config file: `account-service.toml` in the working directory, or the path given with `--config <path>`. If the file is missing, it exits with an error that shows an example.
- Settings: `bind` (default `0.0.0.0:9100`, UDP), `noise_key_file` and `signing_key_file` (which must differ), and under `[database]`: `url` (required), `connect_timeout_secs` (how long to retry at startup, default 30), and `max_connections` (pool size, default 10). Unknown settings are refused, to catch typos.
- `/account-service.toml` at the repo root is git-ignored, since a real one holds the database password. The dev configs are in `dev/`.

### Logins and world servers

- On login, the service gives the client a signed ticket, valid for about 5 minutes, which world servers check only at connect time ([networking](networking.md)).
- Each account has one Noise public key, registered at sign-up from the connection's handshake. Logging in or recovering replaces it, and disconnects any other device logged in to the account. A successful recovery also leaves the device logged in.
- The service listens on UDP, `0.0.0.0:9100` by default. Over one connection a client can sign up, log in, recover with a code, get new recovery codes, and ask for tickets. It stays connected after logging in and asks for a ticket for each world it joins.
- The service has two keys, each in its own file, made on first start and printed at startup: an X25519 Noise key for its connections and an Ed25519 key for signing tickets. World servers have the signing key's public half in their config (`account_service_key`) until registration hands it out.
- Argon2 checks run off the network loop, so a slow login doesn't hold up other connections. Sign-up, login, recovery and new codes run as jobs on Tokio's blocking pool, at most one per CPU core at a time. Tickets are signed right in the loop.
- Each request gets exactly one reply, in order: while a connection's job runs, its later requests wait. Signing up also logs in. A client that sends a message the service can't decode is disconnected. A device that logged in elsewhere gets a notice and is disconnected a second later.

Measured (release build): issuing a ticket takes 45 µs, checking one 115 µs (once per join, on the world server), and a login at the production Argon2 cost 58 ms of a core, so about 17 logins a second per core.
- World servers register their address and public key on startup, using a host token, and send regular heartbeats. The service gives clients the world list and server keys.
- A host generates the host token in the client, from their account, and puts it in the world server's TOML config. The host can revoke it from the client.

### Codex

- When a player unlocks a codex entry, the world server sends it to the account service right away. If the service is down, the entry is queued and retried.

### Administration

- The first (starter) global admin account is created with a command-line command on the service's machine.
- All other global admin tasks are done from inside the game client.
- Only the starter admin can grant or remove global admin rights.
- Help requests are handled by role: "support" handles account recovery, and "moderator" handles ban appeals. Any global admin can assign these roles to admins.
- When the service bans an account, it pushes the ban to world servers, which disconnect the player right away.
- Players can appeal a ban through the help option at the login screen. A player can send at most one appeal every 30 days.

### Outages

- If the account service is down, players already in a world keep playing, since tickets are only checked at connect time. New logins and connections fail until it's back. Codex entries wait in the world server's queue.

## Design

```
                 account service (developer-run, Docker)
 +-------------------------------------------------------------+
 | accounts (username + Argon2 password, 10 recovery codes)    |
 | login tickets (signed, ~5 min)   codex store                |
 | world directory + server keys    version checks   friends   |
 | help desk: recovery (support), appeals (moderator, 1/30d)   |
 | global admin (starter admin via CLI, then in-client)        |
 | host tokens (made in client)  login limits, lockout, alerts |
 +----------------------------+--------------------------------+
            UDP + Noise       |       PostgreSQL (sqlx)
        clients, world servers
```

Players create an account in the client with just a username and password, and save their 10 recovery codes, because there's no other way back in. Logging in returns a short-lived ticket for joining a world. World servers announce themselves when they start, keep a heartbeat going, and send codex entries as players earn them. The developer sets up the first admin from the command line; from then on, admins work entirely in the client. Support handles recovery requests, moderators handle ban appeals, and bans reach world servers immediately. Only the starter admin can make new admins. Rate limits, lockouts, and login alerts protect accounts that have no email to fall back on.

## Open questions

None for now.
