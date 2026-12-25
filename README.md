# Reading Sets Web Proxy

The Cloudflare Worker serves the static waiting screen and the proxy endpoint from
the same origin. The standalone Rust HTTP proxy remains available for local use.

## Deploy on Cloudflare Workers

The `public/` directory contains the landing page and login-screen preview image.
The page displays the image for 10 seconds, then opens the target through `/proxy`.

From the repository root, sign in and deploy using Cloudflare Wrangler:

```bash
npx wrangler login
npx wrangler deploy
```

Wrangler prints the assigned `*.workers.dev` URL after deployment. Cloudflare account
authentication and deployment confirmation must be completed by the account owner.

The Worker only fetches HTTPS pages for the `readingsets` S3 bucket, follows at most
five redirects within that bucket's hostnames, limits responses to 5 MiB, and rewrites
same-host HTML links. The page and proxy share one origin, so CORS headers and an
upstream API key are not needed.

Worker tests:

```bash
node --test cloudflare-worker/tests/worker.test.mjs
```

## Run the standalone Rust proxy locally

```bash
cargo run -- --listen 127.0.0.1:8080
```

Open `http://127.0.0.1:8080/`. Use `cargo run -- --help` for its options.
