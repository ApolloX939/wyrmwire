# Build context: the repo root (see docker-compose.yml).
FROM rust:1.100.1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p wyrmwire-account-service

FROM debian:trixie-slim
COPY --from=build /src/target/release/wyrmwire-account-service /usr/local/bin/wyrmwire-account-service
CMD ["wyrmwire-account-service"]
