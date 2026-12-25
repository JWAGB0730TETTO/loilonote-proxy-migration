import assert from "node:assert/strict";
import test from "node:test";

import worker, { isAllowedUrl, rewriteHtml } from "../src/index.mjs";

test("allows only the configured bucket over HTTPS and standard ports", () => {
  assert.equal(
    isAllowedUrl(new URL("https://readingsets.s3.amazonaws.com/index.html")),
    true,
  );
  assert.equal(
    isAllowedUrl(new URL("https://readingsets.s3.us-west-2.amazonaws.com/index.html")),
    true,
  );
  assert.equal(isAllowedUrl(new URL("http://readingsets.s3.amazonaws.com/")), false);
  assert.equal(isAllowedUrl(new URL("https://example.com/")), false);
  assert.equal(
    isAllowedUrl(new URL("https://readingsets.s3.amazonaws.com:8443/")),
    false,
  );
});

test("rewrites same-host links through the proxy", () => {
  const base = new URL("https://readingsets.s3.amazonaws.com/index.html");
  const html = '<a href="/chapter">open</a><img src="cover.png">';
  const rewritten = rewriteHtml(html, base);

  assert.match(
    rewritten,
    /href="\/proxy\?url=https%3A%2F%2Freadingsets\.s3\.amazonaws\.com%2Fchapter"/,
  );
  assert.match(
    rewritten,
    /src="\/proxy\?url=https%3A%2F%2Freadingsets\.s3\.amazonaws\.com%2Fcover\.png"/,
  );
});

test("applies privacy headers to static assets", async () => {
  const response = await worker.fetch(new Request("https://worker.example/"), {
    ASSETS: { fetch: () => new Response("asset") },
  });

  assert.equal(response.headers.get("Referrer-Policy"), "no-referrer");
  assert.equal(response.headers.get("Cache-Control"), "no-store");
  assert.equal(response.headers.get("X-Content-Type-Options"), "nosniff");
});

test("does not forward visitor-identifying headers upstream", async () => {
  const originalFetch = globalThis.fetch;
  let upstreamHeaders;
  globalThis.fetch = async (_url, init) => {
    upstreamHeaders = new Headers(init.headers);
    return new Response("ok", { headers: { "Content-Type": "text/plain" } });
  };

  try {
    const request = new Request(
      "https://worker.example/proxy?url=https%3A%2F%2Freadingsets.s3.amazonaws.com%2Findex.html",
      {
        headers: {
          "CF-Connecting-IP": "192.0.2.1",
          "X-Forwarded-For": "192.0.2.1",
          Forwarded: "for=192.0.2.1",
          Cookie: "session=secret",
          Referer: "https://worker.example/",
          Authorization: "Bearer secret",
          "User-Agent": "VisitorBrowser/1.0",
        },
      },
    );
    const response = await worker.fetch(request, {
      ASSETS: { fetch: () => new Response("asset") },
    });

    assert.equal(response.status, 200);
    assert.equal(upstreamHeaders.get("user-agent"), "ReadingSetsWebProxy/1.0");
    for (const header of [
      "cf-connecting-ip",
      "x-forwarded-for",
      "forwarded",
      "cookie",
      "referer",
      "authorization",
    ]) {
      assert.equal(upstreamHeaders.get(header), null);
    }
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("rejects non-GET proxy requests", async () => {
  const response = await worker.fetch(
    new Request("https://worker.example/proxy", { method: "POST" }),
    { ASSETS: { fetch: () => new Response("asset") } },
  );

  assert.equal(response.status, 405);
});

test("rejects hosts outside the allowlist without an upstream request", async () => {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async () => {
    throw new Error("upstream must not be contacted");
  };

  try {
    const response = await worker.fetch(
      new Request("https://worker.example/proxy?url=https%3A%2F%2Fexample.com"),
      { ASSETS: { fetch: () => new Response("asset") } },
    );
    assert.equal(response.status, 403);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("rejects excessively long destination URLs", async () => {
  const target = `https://readingsets.s3.amazonaws.com/${"a".repeat(4100)}`;
  const query = new URLSearchParams({ url: target });
  const response = await worker.fetch(
    new Request(`https://worker.example/proxy?${query}`),
    { ASSETS: { fetch: () => new Response("asset") } },
  );

  assert.equal(response.status, 414);
});

test("follows only same-host redirects and rewrites against the final URL", async () => {
  const originalFetch = globalThis.fetch;
  let calls = 0;
  globalThis.fetch = async () => {
    calls += 1;
    if (calls === 1) {
      return new Response(null, {
        status: 302,
        headers: { Location: "/reader/index.html" },
      });
    }
    return new Response('<a href="next.html">next</a>', {
      headers: { "Content-Type": "text/html; charset=utf-8" },
    });
  };

  try {
    const response = await worker.fetch(
      new Request(
        "https://worker.example/proxy?url=https%3A%2F%2Freadingsets.s3.amazonaws.com%2Findex.html",
      ),
      { ASSETS: { fetch: () => new Response("asset") } },
    );
    const html = await response.text();
    assert.equal(calls, 2);
    assert.match(
      html,
      /https%3A%2F%2Freadingsets\.s3\.amazonaws\.com%2Freader%2Fnext\.html/,
    );
  } finally {
    globalThis.fetch = originalFetch;
  }
});
