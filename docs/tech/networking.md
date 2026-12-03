# Networking

How clients, world servers, and the account service talk.

Plan: [plans/tech/networking.md](../../plans/tech/networking.md)

## Decided

- Multiplayer is supported from the start.
- Transport is UDP, encrypted with the Noise Protocol Framework, using the snow library.
- Noise uses the IK handshake pattern: the client already knows the server's public key before connecting, which protects against impostor servers and makes the handshake faster.
- Reliability (delivery, ordering, resending) on top of UDP comes from an existing library, with Noise handling the encryption.
- The server sends a full snapshot when a client starts viewing a map, then only the changes (deltas) each tick. Clients get updates only for the map they're viewing, plus world-map updates.
- Messages are Rust types from the shared protocol crate, encoded with postcard. Messages that exceed postcard's size limit use bincode instead.
- The account service speaks the same protocol (UDP with Noise) as world servers.

## Design

```
client --UDP + Noise (IK, snow)--> account service   login, codex, directory, friends
client --UDP + Noise (IK, snow)--> world server      commands up; snapshot + deltas down
                                                     (viewed map + world map only)
messages: protocol crate types, postcard (bincode if too large)
reliability: existing library over UDP
```

Every connection is UDP, encrypted with Noise. Because the IK pattern needs the client to know the server's key in advance, the client must have the account service's key built in, and gets each world server's key before connecting. When a player opens a map, the server sends a full snapshot, then a stream of small changes. The client feeds these into its local copy of the simulation for prediction. Commands go the other way.

## Open questions

- How does the client get a world server's public key: from the account service's world directory, from the invite code, or both?
- Which reliability library? (It needs to work with Noise encryption on top of raw UDP.)
- What size limit makes a message switch from postcard to bincode? postcard itself has no fixed message size limit, so this needs a clear rule (for example, a buffer size we choose).
- How do world servers verify a player's login with the account service?
- How are lag, disconnects, and reconnects handled (for example, how long a disconnected player counts as online)?
