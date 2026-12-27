FROM rust:1-bookworm AS builder
WORKDIR /app
COPY Cargo.toml rust-toolchain.toml ./
COPY crates ./crates
RUN cargo build --release -p aster-api

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=builder /app/target/release/aster-api /usr/local/bin/aster-api
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/aster-api"]
