# Networking

How clients, world servers, and the account service talk.

Plan: [plans/tech/networking.md](../../plans/tech/networking.md)

## Decided

### Transport and security

- Multiplayer is supported from the start.
- Transport is UDP, encrypted with the Noise Protocol Framework, using the snow library.
- Noise uses the IK handshake pattern: the client already knows the server's public key before connecting, which protects against impostor servers and makes the handshake faster.
- The client gets world servers' public keys from the account service, which also tells it which worlds exist (the world directory). The account service's own key is built into the client.
- Reliability (delivery, ordering, resending) comes from renet's core channels, carried over our own UDP and Noise layer instead of renet's built-in transport.
- The account service speaks the same protocol (UDP with Noise) as world servers.
- The suite is `Noise_IK_25519_ChaChaPoly_BLAKE2s`, the same primitives WireGuard uses.
- The client's Noise static key belongs to the player's account. After the handshake, the world server knows the client's proven key and checks it against the one in the login ticket.
- The transport is its own crate (`wyrmwire-transport`). Its core is sans-IO: it takes packets and the time in and hands packets out, so it's tested without sockets. A tokio UDP wrapper drives it, one `tick` per game tick or frame.
- Packets: a handshake init (client to server, 101 bytes), a response (57 bytes, smaller than the init, so forged addresses can't amplify traffic), and data packets. Each data packet carries its own counter as the Noise nonce, since UDP loses and reorders packets; a 1,024-packet window refuses replays. Every packet fits in 1,280 bytes, IPv6's minimum MTU.
- All messages go on one reliable, ordered renet channel each way, since tick updates are deltas and none may be lost.
- Login tickets go in Hello, after the handshake, where they're protected by forward secrecy.

### Connections

- A client resends its handshake every 0.5 s and gives up after 5 s.
- A server limits handshakes to 5 per second per IP address and keeps at most 1,000 half-open sessions (answered, waiting for the client's first data packet), each for at most 5 s. A resent handshake gets the same answer without new work.
- Both sides send a keepalive after 1 s without sending, and drop a connection after 10 s without receiving.
- A disconnect notice is sent three times; if all are lost, the other side times out.
- A connected client may change address (NAT rebinding): the server follows its authenticated packets.

### Logins

- On login, the account service gives the client a short-lived ticket signed with the service's key. The client shows it to a world server, which checks the signature itself without contacting the account service each time.
- The ticket is only checked when connecting to a world. Once connected, the session continues even if the ticket expires.
- A ticket is valid for about 5 minutes. The client gets a fresh one from the account service for every connection and reconnection.
- When the account service bans an account, it pushes the ban to world servers over their existing connection (the heartbeat link), and the servers disconnect the player right away. Hosts can also ban players from their own world ([server](server.md)).
- Each world server has its own key pair. On startup, it registers its address and public key with the account service, using a host token from the host's account, then sends regular heartbeats so the world directory shows whether it's up.
- Each account has one Noise key pair, made by the client. The key the service registers is always the one the connection proved in its handshake, never one sent in a message. Signing up registers it; logging in or recovering from another device replaces it, and the device that had the old key is disconnected from the account service ("logged in elsewhere"). Worlds it's already in keep their sessions.
- After logging in, the client stays connected to the account service and asks it for a ticket whenever it connects or reconnects to a world, with no password.
- A ticket names the world server it's for, so the client asks for one per world.
- A ticket is a format byte, the postcard-encoded body, then a 64-byte Ed25519 signature over everything before it. The body holds the account id, the username, the account's Noise key, the world server's key, and when the ticket was issued and expires (5 minutes later). World servers allow 30 s of clock difference.
- A world server refuses a ticket that's damaged, badly signed, for another key, or issued in the future ("bad ticket"), expired ("ticket expired"), or for another world ("ticket for another world"). The client gets a fresh ticket and tries again for the last two.
- If an account joins a world it's already in, the new connection replaces the old one, which is disconnected. Reconnecting after a dropped connection then works at once.

### Game state

- The server sends a full snapshot when a client starts viewing a map, then only the changes (deltas) each tick. Clients get updates only for the map they're viewing, plus world-map updates.
- The client predicts with the shared simulation and smoothly corrects when the server disagrees. A connection-quality indicator shows when lag is high.

### Messages

- Messages are the protocol crate's own types, not the sim's, so the wire format only changes on purpose. The sim crate converts between the two.
- Every message starts with one format byte. Messages are encoded with postcard (format 0). Ones over 8 KB are also compressed with zstd, using ruzstd (format 1). Today that's only map snapshots. bincode was dropped: it's unmaintained (RUSTSEC-2025-0141).
- A compressed message may unpack to at most 16 MiB.
- The client's first message, Hello, carries the protocol version and the login ticket. The server answers with Welcome or with Rejected and a reason: version mismatch (with the server's version), bad ticket, ticket expired, ticket for another world, banned, or full. A joined connection that's about to be closed is sent Closing with a reason (so far, only that the account joined elsewhere).
- Account service messages are protocol types too, with the same format byte. Sign-up, login and recovery carry the protocol version and must come first on a connection. Ticket requests and new recovery codes need a logged-in connection.
- The map is sent in 32x32 chunks. Each chunk has three layers, terrain, plants, and stockpile zones, each run-length encoded, and lists of its stacks of items and its work marks by tile.
- A tick update holds the chunks that changed and the colonists that changed. A colonist is sent in full when it's new or its route, job, priorities, or load changed. Snapshots and tick updates also say whether priorities are numbered, and carry the work done on tiles: all of it in a snapshot, and in an update only the tiles whose work changed (0 when none is left). While it walks along a route, only its motion is sent: tile, progress, and how many path tiles are left. The client trims its copy of the path to match.
- Player commands so far: move a colonist to a tile, move colonists along a line (each colonist once), mark or cancel work in a rectangle, add or remove stockpile tiles in a rectangle, set a colonist's priority for a work type, switch numbered priorities on or off, and set a tile's terrain (for testing). They're checked before they reach the sim: unknown terrain, colonists, or work types, priorities above 4, or a colonist given twice, are refused.
- Tests record the bytes of sample messages and of a ticket, so a format change fails them until the protocol version (or ticket format) is raised.

Measured on generated maps with 30 colonists walking:

| Message | 250x250 map | 400x400 map |
| --- | --- | --- |
| Join snapshot | 13 KB (22 KB before compression) | 27 KB (45 KB before compression) |
| Tick update | 0.2 KB | 1.3 KB |
| Snapshot encode / decode | 1.5 ms / 0.7 ms | 3.1 ms / 1.6 ms |

Before motion was split from routes, a tick update re-sent every walking colonist's whole path and was 8.8 KB.

Transport, measured on the development machine (release build):

| Benchmark | Time |
| --- | --- |
| Full handshake, both sides | 1.4 ms |
| Server's side of a handshake | 0.69 ms (about 1,400 per second per core) |
| Seal and open a 1,200-byte packet | 9.3 µs (123 MiB/s) |
| 1 MB of messages through client and server cores | 12 ms (83 MiB/s) |

The server's side of a handshake is what a flood of handshakes from forged addresses costs it. The per-address limit doesn't stop forged addresses, so a flood could use up to about one core per 1,400 handshakes per second.

### Disconnects

- A player whose connection drops still counts as online for about a minute. If they don't reconnect in that time, they count as offline: their colony's shield goes up and their maps drop to the coarse update. A fight already in progress continues until it ends ([combat](../game/combat.md)).

## Design

```
client --UDP + Noise (IK, snow)--> account service
         login -> signed ticket; world directory + server keys; codex; friends
world server --UDP + Noise--> account service
         register address + key on startup (host token); heartbeats
         <- bans pushed back over this link
client --UDP + Noise (IK, snow)--> world server
         ticket checked locally; commands up; snapshot + deltas down
         (viewed map + world map only)
reliability: one reliable ordered renet channel each way, over our UDP + Noise layer
messages: protocol crate types; format byte + postcard, zstd above 8 KB
```

Every connection is UDP, encrypted with Noise. The client knows the account service's key from the start, logs in, and gets a signed ticket plus the list of worlds and their keys. World servers register themselves and their keys when they start. The client connects to a world server, which checks the ticket on its own, once, at connect time. When a player opens a map, the server sends a full snapshot, then a stream of small changes, and the client predicts ahead and corrects as needed. If the connection drops, the player has about a minute to get back before they count as offline.

## Open questions

None for now.
