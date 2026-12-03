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

### Logins

- On login, the account service gives the client a short-lived ticket signed with the service's key. The client shows it to a world server, which checks the signature itself without contacting the account service each time.
- The ticket is only checked when connecting to a world. Once connected, the session continues even if the ticket expires.
- A ticket is valid for about 5 minutes. The client gets a fresh one from the account service for every connection and reconnection.
- When the account service bans an account, it pushes the ban to world servers over their existing connection (the heartbeat link), and the servers disconnect the player right away. Hosts can also ban players from their own world ([server](server.md)).
- Each world server has its own key pair. On startup, it registers its address and public key with the account service, using a host token from the host's account, then sends regular heartbeats so the world directory shows whether it's up.

### Game state

- The server sends a full snapshot when a client starts viewing a map, then only the changes (deltas) each tick. Clients get updates only for the map they're viewing, plus world-map updates.
- The client predicts with the shared simulation and smoothly corrects when the server disagrees. A connection-quality indicator shows when lag is high.

### Messages

- Messages are Rust types from the shared protocol crate.
- Messages under a size threshold are encoded with postcard; larger ones (for example, map snapshots) use bincode. The threshold will be set during prototyping.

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
reliability: renet channels over our UDP + Noise layer
messages: protocol crate types; postcard, or bincode above a size threshold
```

Every connection is UDP, encrypted with Noise. The client knows the account service's key from the start, logs in, and gets a signed ticket plus the list of worlds and their keys. World servers register themselves and their keys when they start. The client connects to a world server, which checks the ticket on its own, once, at connect time. When a player opens a map, the server sends a full snapshot, then a stream of small changes, and the client predicts ahead and corrects as needed. If the connection drops, the player has about a minute to get back before they count as offline.

## Open questions

None for now.
