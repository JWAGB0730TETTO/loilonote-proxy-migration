# Rust PostgreSQL Proxy

A PostgreSQL wire-protocol transparent TCP proxy written in Rust.

## Features

- Transparent bidirectional forwarding
- PostgreSQL startup packet inspection
- Simple and extended query logging
- Capacity-limited connection pool
- Prometheus-compatible metrics
- Graceful shutdown with Ctrl+C

## Run

```bash
cargo run -- \
  --listen 127.0.0.1:5433 \
  --upstream 127.0.0.1:5432 \
  --metrics 127.0.0.1:9090 \
  --pool-size 100
```

Connect with:

```bash
psql -h 127.0.0.1 -p 5433 -U postgres
```

Metrics: `http://127.0.0.1:9090/metrics`

## Environment variables

- `PROXY_LISTEN`
- `PROXY_UPSTREAM`
- `PROXY_METRICS`
- `PROXY_POOL_SIZE`
- `PROXY_CONNECT_TIMEOUT_MS`
- `PROXY_LOG_QUERIES`

## Pool behavior

The pool limits concurrent client-to-backend connections. It does not reuse backend TCP
connections because PostgreSQL session state and authentication make transparent reuse
unsafe. This is a connection capacity pool, not a PostgreSQL session multiplexing pool.
