use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use clap::Parser;
use regex::{Regex, RegexBuilder};
use reqwest::Client;
use serde::Deserialize;
use tokio::{net, net::TcpListener};
use tracing::{info, warn};
use url::Url;

#[derive(Debug, Parser)]
#[command(name = "rust-web-proxy")]
#[command(about = "A browser-oriented HTTP web proxy")]
struct Args {
    #[arg(long, env = "PROXY_LISTEN", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,

    #[arg(long, env = "PROXY_TIMEOUT_MS", default_value_t = 10_000)]
    timeout_ms: u64,

    #[arg(long, env = "PROXY_MAX_BYTES", default_value_t = 5_242_880)]
    max_bytes: usize,

    #[arg(long, env = "PROXY_MAX_REDIRECTS", default_value_t = 5)]
    max_redirects: usize,

    #[arg(long, env = "PROXY_ALLOW_PRIVATE", default_value_t = false)]
    allow_private: bool,

    #[arg(
        long,
        env = "PROXY_DEFAULT_URL",
        default_value = "https://readingsets.s3.amazonaws.com/index.html"
    )]
    default_url: String,
}

#[derive(Clone)]
struct AppState {
    client: Client,
    max_bytes: usize,
    max_redirects: usize,
    allow_private: bool,
    default_url: String,
}

#[derive(Deserialize)]
struct FetchParams {
    url: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rust_web_proxy=info".into()),
        )
        .init();

    let args = Args::parse();
    let client = Client::builder()
        .timeout(Duration::from_millis(args.timeout_ms))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("RustWebProxy/0.1")
        .build()?;
    let state = AppState {
        client,
        max_bytes: args.max_bytes,
        max_redirects: args.max_redirects,
        allow_private: args.allow_private,
        default_url: args.default_url,
    };

    let app = Router::new()
        .route("/", get(index))
        .route("/proxy", get(fetch_page))
        .with_state(Arc::new(state));

    let listener = TcpListener::bind(args.listen).await?;
    info!(address = %args.listen, "web proxy listening");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn index(State(state): State<Arc<AppState>>) -> Html<String> {
    let encoded_default_url = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("url", &state.default_url)
        .finish();
    Html(format!(
        r#"<!doctype html>
<html lang="ja">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Rust Web Proxy</title>
  <style>
    body {{ max-width: 800px; margin: 64px auto; padding: 0 20px; font-family: sans-serif; background: #0d1117; color: #e6edf3; }}
    form {{ display: flex; gap: 8px; }}
    input {{ flex: 1; padding: 12px; border: 1px solid #30363d; border-radius: 6px; background: #161b22; color: #e6edf3; }}
    button {{ padding: 12px 18px; border: 0; border-radius: 6px; background: #238636; color: white; cursor: pointer; }}
  </style>
</head>
<body>
  <h1>Rust Web Proxy</h1>
  <p>表示したいURLを入力してください。</p>
  <form action="/proxy" method="get">
    <input name="url" type="url" value="{default_url}" required>
    <button type="submit">表示</button>
  </form>
  <p><a href="/proxy?{encoded_default_url}">既定URLを表示</a></p>
</body>
</html>"#,
        default_url = escape_html_attribute(&state.default_url),
        encoded_default_url = encoded_default_url,
    ))
}

fn escape_html_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

async fn fetch_page(
    State(state): State<Arc<AppState>>,
    Query(params): Query<FetchParams>,
) -> Response {
    let raw_url = match params.url {
        Some(url) => url,
        None => return error_response(StatusCode::BAD_REQUEST, "url parameter is required"),
    };

    let mut current = match Url::parse(&raw_url) {
        Ok(url) => url,
        Err(error) => {
            return error_response(StatusCode::BAD_REQUEST, &format!("invalid URL: {error}"));
        }
    };

    for redirect_number in 0..=state.max_redirects {
        if let Err(error) = validate_url(&current, state.allow_private).await {
            return error_response(StatusCode::BAD_REQUEST, &error);
        }

        let upstream = match state.client.get(current.clone()).send().await {
            Ok(response) => response,
            Err(error) => {
                warn!(url = %current, %error, "upstream request failed");
                return error_response(StatusCode::BAD_GATEWAY, "upstream request failed");
            }
        };

        if upstream.status().is_redirection() {
            if redirect_number == state.max_redirects {
                return error_response(StatusCode::BAD_GATEWAY, "too many redirects");
            }
            let location = match upstream.headers().get(header::LOCATION) {
                Some(location) => location,
                None => {
                    return error_response(StatusCode::BAD_GATEWAY, "redirect has no Location");
                }
            };
            let location = match location.to_str() {
                Ok(location) => location,
                Err(_) => return error_response(StatusCode::BAD_GATEWAY, "invalid redirect"),
            };
            current = match current.join(location) {
                Ok(url) => url,
                Err(_) => return error_response(StatusCode::BAD_GATEWAY, "invalid redirect URL"),
            };
            continue;
        }

        let status = upstream.status();
        let content_type = upstream
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let headers = upstream.headers().clone();
        let bytes = match upstream.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => {
                warn!(url = %current, %error, "failed to read upstream response");
                return error_response(StatusCode::BAD_GATEWAY, "failed to read upstream response");
            }
        };
        if bytes.len() > state.max_bytes {
            return error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                "upstream response is too large",
            );
        }

        let mut response_headers = HeaderMap::new();
        for name in [
            header::CONTENT_TYPE,
            header::CACHE_CONTROL,
            header::CONTENT_ENCODING,
        ] {
            if let Some(value) = headers.get(&name) {
                response_headers.insert(name, value.clone());
            }
        }

        if content_type.starts_with("text/html") {
            let mut html = match String::from_utf8(bytes.to_vec()) {
                Ok(html) => html,
                Err(_) => return bytes.to_vec().into_response(),
            };
            html = rewrite_html(&html, &current);
            return (
                StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY),
                response_headers,
                html,
            )
                .into_response();
        }

        return (
            StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY),
            response_headers,
            bytes.to_vec(),
        )
            .into_response();
    }

    error_response(StatusCode::BAD_GATEWAY, "too many redirects")
}

async fn validate_url(url: &Url, allow_private: bool) -> Result<(), String> {
    match url.scheme() {
        "http" | "https" => {}
        _ => return Err("only HTTP and HTTPS URLs are allowed".to_string()),
    }
    if url.host_str().is_none() {
        return Err("URL host is required".to_string());
    }

    if allow_private {
        return Ok(());
    }

    let host = url
        .host_str()
        .ok_or_else(|| "URL host is required".to_string())?;
    let port = url.port_or_known_default().unwrap_or(80);
    let addresses = net::lookup_host((host, port))
        .await
        .map_err(|error| format!("could not resolve host: {error}"))?;
    let mut resolved = false;
    for address in addresses {
        resolved = true;
        if is_private_or_local(address.ip()) {
            return Err("private, local, or link-local addresses are blocked".to_string());
        }
    }
    if !resolved {
        return Err("host resolved to no addresses".to_string());
    }
    Ok(())
}

fn is_private_or_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_loopback()
                || address.is_link_local()
                || address.is_multicast()
                || address.is_unspecified()
                || address.octets()[0] == 10
                || address.octets()[0] == 172 && (16..=31).contains(&address.octets()[1])
                || address.octets()[0] == 192 && address.octets()[1] == 168
        }
        IpAddr::V6(address) => {
            address.is_loopback()
                || address.is_unspecified()
                || address.is_multicast()
                || (address.segments()[0] & 0xfe00) == 0xfc00
                || (address.segments()[0] & 0xffc0) == 0xfe80
                || address == Ipv6Addr::LOCALHOST
        }
    }
}

fn rewrite_html(html: &str, base_url: &Url) -> String {
    let mut rewritten = html.to_string();
    let mut attributes =
        [
            RegexBuilder::new(r#"(?i)\b(href|src|action)\s*=\s*(["'])([^"']*)(["'])"#)
                .build()
                .unwrap(),
        ];

    for attribute in attributes.iter_mut() {
        rewritten = attribute
            .replace_all(&rewritten, |captures: &regex::Captures<'_>| {
                let name = &captures[1];
                let quote = &captures[2];
                let original = &captures[3];
                if original.is_empty()
                    || original.starts_with('#')
                    || original.starts_with("mailto:")
                    || original.starts_with("javascript:")
                    || original.starts_with("data:")
                {
                    return captures[0].to_string();
                }
                let proxied = base_url
                    .join(original)
                    .ok()
                    .map(|url| {
                        format!(
                            "/proxy?url={}",
                            url::form_urlencoded::byte_serialize(url.as_str().as_bytes())
                                .collect::<String>()
                        )
                    })
                    .unwrap_or_else(|| original.to_string());
                format!(
                    "{name}={quote_placeholder}{proxied}{quote_placeholder}",
                    quote_placeholder = quote
                )
            })
            .to_string();
    }

    let head_close = Regex::new(r"(?i)</head>").unwrap();
    if head_close.find(&rewritten).is_some() {
        head_close
            .replace(
                &rewritten,
                format!("<meta name=\"referrer\" content=\"no-referrer\"></head>").as_str(),
            )
            .to_string()
    } else {
        format!("<meta name=\"referrer\" content=\"no-referrer\">{rewritten}")
    }
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        message.to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn blocks_loopback_and_private_addresses() {
        assert!(is_private_or_local(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(is_private_or_local(IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3))));
        assert!(is_private_or_local(IpAddr::V4(Ipv4Addr::new(
            172, 16, 0, 1
        ))));
        assert!(is_private_or_local(IpAddr::V4(Ipv4Addr::new(
            192, 168, 1, 1
        ))));
        assert!(!is_private_or_local(IpAddr::V4(Ipv4Addr::new(
            93, 184, 216, 34
        ))));
    }

    #[test]
    fn rewrites_html_links() {
        let base = Url::parse("https://example.com/news/index.html").unwrap();
        let html = r#"<head></head><body><a href="/about">About</a><img src="photo.jpg"></body>"#;
        let rewritten = rewrite_html(html, &base);
        assert!(rewritten.contains("/proxy?url=https%3A%2F%2Fexample.com%2Fabout"));
        assert!(rewritten.contains("/proxy?url=https%3A%2F%2Fexample.com%2Fnews%2Fphoto.jpg"));
    }
}
