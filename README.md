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

## Deploy to Render

The repository includes a Dockerfile and Render Blueprint. Open the
[Render Blueprint deployment page](https://dashboard.render.com/blueprint/new?repo=https%3A%2F%2Fgithub.com%2FJWAGB0730TETTO%2Floilonote-proxy-migration)
and create the service. The public service URL is assigned by Render after deployment.

## Publish the landing page on Ninja Homepage

Upload both files in `ninja-homepage/` to the same directory using the Ninja Homepage
file manager. A privacy-redacted screenshot is shown for 10 seconds, then the page
redirects to the proxy target. After Render creates the proxy service, replace the proxy
hostname in `index.html` if it differs from `https://loilonote-web-proxy.onrender.com`.
Ninja Homepage serves these static files; the Rust proxy itself runs on Render.

For safety, the deployed proxy only allows `readingsets.s3.amazonaws.com` by default.
Set `PROXY_ALLOWED_HOSTS` to a comma-separated list if that site requires additional
asset hosts. Local/private network destinations remain blocked unless explicitly
overridden.

## Environment variables

- `PROXY_LISTEN`
- `PROXY_TIMEOUT_MS`
- `PROXY_MAX_BYTES`
- `PROXY_MAX_REDIRECTS`
- `PROXY_ALLOW_PRIVATE`
- `PROXY_DEFAULT_URL`
- `PROXY_ALLOWED_HOSTS`
