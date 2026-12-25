# Reading Sets Web Proxy

The Cloudflare Workers Free plan serves the 10-second preview page and the web proxy
from the same origin. The standalone Rust HTTP proxy remains available for local use.

## Deploy on Cloudflare Workers

The `public/` directory contains the landing page and preview image. From the
repository's GitHub settings, add:

- Actions secret `CLOUDFLARE_API_TOKEN` with only **Account Settings: Read** and
  **Workers Scripts: Edit** permissions.
- Actions variable `CLOUDFLARE_ACCOUNT_ID` with the Cloudflare account ID.

Then open **Actions → Deploy Cloudflare Worker → Run workflow**. The Worker is named
`jwagb-tetto-site-web-proxy`; its `workers.dev` URL will also include the account's
Workers subdomain. The Cloudflare Free plan has usage limits; see Cloudflare's current
plan terms. Never paste the API token into chat or commit it.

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
