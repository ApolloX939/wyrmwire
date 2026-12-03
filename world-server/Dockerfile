# Build context: the repo root (see docker-compose.yml).
FROM rust:1.100.1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p wyrmwire-world-server

FROM debian:trixie-slim
COPY --from=build /src/target/release/wyrmwire-world-server /usr/local/bin/wyrmwire-world-server
CMD ["wyrmwire-world-server"]
