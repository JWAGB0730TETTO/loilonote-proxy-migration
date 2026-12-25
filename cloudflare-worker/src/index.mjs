const DEFAULT_UPSTREAM = "https://readingsets.s3.amazonaws.com/index.html";
const MAX_RESPONSE_BYTES = 5 * 1024 * 1024;
const MAX_REDIRECTS = 5;

function privacyHeaders(headers = new Headers()) {
  headers.set("X-Content-Type-Options", "nosniff");
  headers.set("Referrer-Policy", "no-referrer");
  headers.set("Cache-Control", "no-store");
  return headers;
}

export function isAllowedUrl(url) {
  const host = url.hostname.toLowerCase();
  return (
    url.protocol === "https:" &&
    (host === "readingsets.s3.amazonaws.com" ||
      /^readingsets\.s3[.-][a-z0-9-]+\.amazonaws\.com$/.test(host)) &&
    (url.port === "" || url.port === "443")
  );
}

export function rewriteHtml(html, baseUrl) {
  return html.replace(
    /\b(href|src|action)\s*=\s*(["'])([^"']*)\2/gi,
    (attribute, name, quote, value) => {
      if (
        !value ||
        value.startsWith("#") ||
        /^(?:mailto|javascript|data|tel):/i.test(value)
      ) {
        return attribute;
      }

      try {
        const target = new URL(value, baseUrl);
        if (!isAllowedUrl(target)) return attribute;
        return `${name}=${quote}/proxy?url=${encodeURIComponent(target.href)}${quote}`;
      } catch {
        return attribute;
      }
    },
  );
}

async function fetchAllowedTarget(url) {
  for (let redirects = 0; redirects <= MAX_REDIRECTS; redirects += 1) {
    if (!isAllowedUrl(url)) {
      return {
        response: new Response("Destination host is not allowed", { status: 403 }),
        url,
      };
    }

    const response = await fetch(url.href, {
      method: "GET",
      redirect: "manual",
      headers: { "User-Agent": "ReadingSetsWebProxy/1.0" },
    });

    if (response.status < 300 || response.status >= 400) {
      return { response, url };
    }

    const location = response.headers.get("Location");
    if (!location) {
      return { response: new Response("Invalid upstream redirect", { status: 502 }), url };
    }
    if (redirects === MAX_REDIRECTS) {
      return { response: new Response("Too many upstream redirects", { status: 502 }), url };
    }

    try {
      url = new URL(location, url);
    } catch {
      return { response: new Response("Invalid upstream redirect", { status: 502 }), url };
    }
  }

  return { response: new Response("Too many upstream redirects", { status: 502 }), url };
}

async function readBounded(response) {
  const contentLength = Number(response.headers.get("Content-Length"));
  if (Number.isFinite(contentLength) && contentLength > MAX_RESPONSE_BYTES) {
    return null;
  }

  if (!response.body) return new Uint8Array();
  const reader = response.body.getReader();
  const chunks = [];
  let total = 0;

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > MAX_RESPONSE_BYTES) {
      await reader.cancel();
      return null;
    }
    chunks.push(value);
  }

  const result = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    result.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return result;
}

async function proxyRequest(request) {
  const requestUrl = new URL(request.url);
  const rawTarget = requestUrl.searchParams.get("url") || DEFAULT_UPSTREAM;
  if (rawTarget.length > 4096) {
    return new Response("Destination URL is too long", { status: 414 });
  }

  let target;
  try {
    target = new URL(rawTarget);
  } catch {
    return new Response("Invalid destination URL", { status: 400 });
  }
  if (!isAllowedUrl(target)) {
    return new Response("Destination host is not allowed", { status: 403 });
  }

  let upstream;
  try {
    upstream = await fetchAllowedTarget(target);
  } catch {
    return new Response("Upstream request failed", { status: 502 });
  }

  const { response, url: finalUrl } = upstream;
  let body;
  try {
    body = await readBounded(response);
  } catch {
    return new Response("Failed to read upstream response", { status: 502 });
  }
  if (body === null) {
    return new Response("Upstream response is too large", { status: 413 });
  }

  const headers = privacyHeaders();
  const contentType = response.headers.get("Content-Type");
  if (contentType) headers.set("Content-Type", contentType);
  const responseBody = response.status === 204 || response.status === 304 ? null : body;

  if (contentType?.toLowerCase().includes("text/html")) {
    const html = new TextDecoder().decode(body);
    const rewritten = rewriteHtml(html, finalUrl);
    return new Response(rewritten, { status: response.status, headers });
  }

  return new Response(responseBody, { status: response.status, headers });
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (url.pathname === "/healthz") {
      return new Response("ok", {
        headers: privacyHeaders(new Headers({ "Content-Type": "text/plain" })),
      });
    }

    if (url.pathname === "/proxy") {
      if (request.method !== "GET") {
        return new Response("Method Not Allowed", {
          status: 405,
          headers: { Allow: "GET" },
        });
      }
      return proxyRequest(request);
    }

    const response = await env.ASSETS.fetch(request);
    return new Response(response.body, {
      status: response.status,
      statusText: response.statusText,
      headers: privacyHeaders(new Headers(response.headers)),
    });
  },
};
