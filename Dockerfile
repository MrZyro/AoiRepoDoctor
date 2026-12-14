FROM rust:1-slim AS builder
WORKDIR /app
COPY . .
RUN cargo build --release

FROM debian:bookworm-slim
COPY --from=builder /app/target/release/aoi-repo-doctor /usr/local/bin/aoi-repo-doctor
ENTRYPOINT ["aoi-repo-doctor"]
