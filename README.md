# Rust Web Proxy

A browser-oriented HTTP/HTTPS web proxy written in Rust.

## Features

- Browser URL form
- HTTP and HTTPS fetching
- Redirect following
- HTML link rewriting
- Private network and SSRF protection
- Response size and request timeout limits

## Run

```bash
cargo run -- \
  --listen 127.0.0.1:8080
```

Open `http://127.0.0.1:8080/`.

The default destination is `https://readingsets.s3.amazonaws.com/index.html`.

## Environment variables

- `PROXY_LISTEN`
- `PROXY_TIMEOUT_MS`
- `PROXY_MAX_BYTES`
- `PROXY_MAX_REDIRECTS`
- `PROXY_ALLOW_PRIVATE`
- `PROXY_DEFAULT_URL`
