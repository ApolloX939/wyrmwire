# Dev keys

Key files for the dev setup only: the local configs in `dev/` and the Docker
dev stack use them, and `client/godot/client.toml` lists their public keys,
so the client can log in and join without copying keys around. They're
checked in on purpose and are not secret. Never use them for a real
account service or world server.

| File | Public key |
| --- | --- |
| `account-service-noise.dev-key` | `2b1234b8ece494c559b98d956076dcb1cf821d94c2c0fd60789afac2988d6e3b` |
| `account-service-signing.dev-key` | `fb229288792715d13590388008d036cbedff91aafdb0e5ef1359953d31d352e5` |
| `world-server-noise.dev-key` | `ad48bdceb0d3003aa2563e54a937b0be6d406dac6dde8000bdbdcb0a770fbc13` |
