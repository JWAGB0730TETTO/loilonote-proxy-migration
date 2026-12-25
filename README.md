# Rust Web Proxy

An HTTP/HTTPS web proxy written in Rust. The landing page shows the supplied preview
image for 10 seconds, then opens the configured destination through the proxy.

## Deploy on Render

The repository includes a Dockerfile and Render Blueprint configured for the free web
service plan. Open the
[Render Blueprint deployment page](https://dashboard.render.com/blueprint/new?repo=https%3A%2F%2Fgithub.com%2FJWAGB0730TETTO%2Floilonote-proxy-migration)
and create the service. Render account authorization and deployment confirmation are required. The configured
service name is `jwagb-tetto-site-web-proxy`, so its expected URL is
`https://jwagb-tetto-site-web-proxy.onrender.com/` if that Render subdomain is available.
The landing page uses its current origin automatically; no URL edit is needed after
deployment.

The default upstream is `https://readingsets.s3.amazonaws.com/index.html`. For safety,
proxy requests are limited to that S3 bucket and its regional hostnames, use HTTPS, and
are bounded by a 5 MiB response limit and redirect limit.

## Run locally

```bash
cargo run -- --listen 127.0.0.1:8080
```

Open `http://127.0.0.1:8080/`. Use `cargo run -- --help` for configuration options.

## Test

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```
