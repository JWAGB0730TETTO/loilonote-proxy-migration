# Reading Sets Web Proxy

The Cloudflare Workers Free plan serves the 10-second preview page and the web proxy
from the same origin. The standalone Rust HTTP proxy remains available for local use.

## Deploy on Cloudflare Workers

The `public/` directory contains the landing page and preview image. From the
repository root:

```bash
npx wrangler login
npx wrangler deploy
```

Wrangler prints the assigned `*.workers.dev` URL after deployment. Cloudflare account
authentication and deployment confirmation are required. The Free plan has usage
limits; see Cloudflare's current plan terms.

The Worker only fetches HTTPS pages for the `readingsets` S3 bucket and its regional
hostnames, follows at most five redirects, limits responses to 5 MiB, and rewrites
same-host HTML links. The page and proxy share one origin, so CORS headers and an
upstream API key are not needed.

Run Worker tests with:

```bash
node --test cloudflare-worker/tests/worker.test.mjs
```

## Run the standalone Rust proxy locally

```bash
cargo run -- --listen 127.0.0.1:8080
```

Open `http://127.0.0.1:8080/`. Use `cargo run -- --help` for its options.
