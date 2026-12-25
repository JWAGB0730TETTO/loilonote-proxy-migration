FROM rust:1-bookworm AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY public ./public
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home app
COPY --from=builder /app/target/release/rust-web-proxy /usr/local/bin/rust-web-proxy
USER app
ENV PROXY_LISTEN=0.0.0.0:10000
EXPOSE 10000
ENTRYPOINT ["/usr/local/bin/rust-web-proxy"]
