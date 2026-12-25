use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{Router, routing::get};
use clap::Parser;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};
use tracing::{error, info, warn};

#[derive(Debug, Parser)]
#[command(name = "rust-postgres-proxy")]
#[command(about = "A PostgreSQL wire-protocol transparent proxy")]
struct Args {
    #[arg(long, env = "PROXY_LISTEN", default_value = "127.0.0.1:5433")]
    listen: SocketAddr,

    #[arg(long, env = "PROXY_UPSTREAM", default_value = "127.0.0.1:5432")]
    upstream: String,

    #[arg(long, env = "PROXY_METRICS", default_value = "127.0.0.1:9090")]
    metrics: SocketAddr,

    #[arg(long, env = "PROXY_POOL_SIZE", default_value_t = 100)]
    pool_size: usize,

    #[arg(long, env = "PROXY_CONNECT_TIMEOUT_MS", default_value_t = 5000)]
    connect_timeout_ms: u64,

    #[arg(long, env = "PROXY_LOG_QUERIES", default_value_t = true)]
    log_queries: bool,
}

#[derive(Default)]
struct Metrics {
    active_connections: AtomicU64,
    total_connections: AtomicU64,
    connection_errors: AtomicU64,
    query_count: AtomicU64,
    bytes_from_frontend: AtomicU64,
    bytes_from_backend: AtomicU64,
}

impl Metrics {
    fn prometheus(&self, pool_capacity: usize, pool_available: usize) -> String {
        format!(
            "# HELP postgres_proxy_active_connections Current upstream connections.\n\
             # TYPE postgres_proxy_active_connections gauge\npostgres_proxy_active_connections {}\n\
             # HELP postgres_proxy_total_connections Accepted client connections.\n\
             # TYPE postgres_proxy_total_connections counter\npostgres_proxy_total_connections {}\n\
             # HELP postgres_proxy_connection_errors Failed upstream connections.\n\
             # TYPE postgres_proxy_connection_errors counter\npostgres_proxy_connection_errors {}\n\
             # HELP postgres_proxy_queries Parsed PostgreSQL SQL queries.\n\
             # TYPE postgres_proxy_queries counter\npostgres_proxy_queries {}\n\
             # HELP postgres_proxy_bytes_from_frontend Bytes received from clients.\n\
             # TYPE postgres_proxy_bytes_from_frontend counter\npostgres_proxy_bytes_from_frontend {}\n\
             # HELP postgres_proxy_bytes_from_backend Bytes received from PostgreSQL.\n\
             # TYPE postgres_proxy_bytes_from_backend counter\npostgres_proxy_bytes_from_backend {}\n\
             # HELP postgres_proxy_pool_capacity Configured connection capacity.\n\
             # TYPE postgres_proxy_pool_capacity gauge\npostgres_proxy_pool_capacity {}\n\
             # HELP postgres_proxy_pool_available Available connection permits.\n\
             # TYPE postgres_proxy_pool_available gauge\npostgres_proxy_pool_available {}\n",
            self.active_connections.load(Ordering::Relaxed),
            self.total_connections.load(Ordering::Relaxed),
            self.connection_errors.load(Ordering::Relaxed),
            self.query_count.load(Ordering::Relaxed),
            self.bytes_from_frontend.load(Ordering::Relaxed),
            self.bytes_from_backend.load(Ordering::Relaxed),
            pool_capacity,
            pool_available,
        )
    }
}

#[derive(Clone)]
struct ProxyState {
    upstream: Arc<String>,
    pool: Arc<Semaphore>,
    connect_timeout: Duration,
    log_queries: bool,
    metrics: Arc<Metrics>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rust_postgres_proxy=info".into()),
        )
        .init();

    let args = Args::parse();
    if args.pool_size == 0 {
        return Err("--pool-size must be greater than zero".into());
    }

    let metrics = Arc::new(Metrics::default());
    let pool = Arc::new(Semaphore::new(args.pool_size));
    let state = ProxyState {
        upstream: Arc::new(args.upstream.clone()),
        pool,
        connect_timeout: Duration::from_millis(args.connect_timeout_ms),
        log_queries: args.log_queries,
        metrics: metrics.clone(),
    };

    let metrics_listener = TcpListener::bind(args.metrics).await?;
    let metrics_state = metrics.clone();
    let pool_capacity = args.pool_size;
    let pool_available = state.pool.clone();
    tokio::spawn(async move {
        let app = Router::new().route(
            "/metrics",
            get(move || {
                let metrics = metrics_state.clone();
                let pool_available = pool_available.clone();
                async move {
                    (
                        [("content-type", "text/plain; version=0.0.4")],
                        metrics.prometheus(pool_capacity, pool_available.available_permits()),
                    )
                }
            }),
        );
        info!(address = %args.metrics, "metrics server listening");
        if let Err(error) = axum::serve(metrics_listener, app).await {
            error!(%error, "metrics server failed");
        }
    });

    let listener = TcpListener::bind(args.listen).await?;
    info!(
        listen = %args.listen,
        upstream = %args.upstream,
        pool_size = args.pool_size,
        "PostgreSQL proxy listening"
    );

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("shutdown requested");
                break;
            }
            accepted = listener.accept() => {
                let (client, client_addr) = accepted?;
                let state = state.clone();
                tokio::spawn(async move {
                    if let Err(error) = handle_client(client, client_addr, state).await {
                        error!(%client_addr, %error, "proxy connection failed");
                    }
                });
            }
        }
    }

    Ok(())
}

async fn handle_client(
    client: TcpStream,
    client_addr: SocketAddr,
    state: ProxyState,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let permit = state
        .pool
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| "connection pool closed")?;

    let upstream = match tokio::time::timeout(
        state.connect_timeout,
        TcpStream::connect(state.upstream.as_str()),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => {
            state
                .metrics
                .connection_errors
                .fetch_add(1, Ordering::Relaxed);
            return Err(error.into());
        }
        Err(_) => {
            state
                .metrics
                .connection_errors
                .fetch_add(1, Ordering::Relaxed);
            return Err(format!(
                "upstream connection timed out after {:?}",
                state.connect_timeout
            )
            .into());
        }
    };

    state
        .metrics
        .total_connections
        .fetch_add(1, Ordering::Relaxed);
    state
        .metrics
        .active_connections
        .fetch_add(1, Ordering::Relaxed);
    upstream.set_nodelay(true)?;
    client.set_nodelay(true)?;

    info!(%client_addr, upstream = %state.upstream, "connection opened");

    let (mut client_reader, mut client_writer) = tokio::io::split(client);
    let (mut upstream_reader, mut upstream_writer) = tokio::io::split(upstream);

    let client_to_backend = relay_frontend(
        &mut client_reader,
        &mut upstream_writer,
        state.metrics.clone(),
        state.log_queries,
        client_addr,
    );
    let backend_to_client = relay_backend(
        &mut upstream_reader,
        &mut client_writer,
        state.metrics.clone(),
    );

    let (frontend_result, backend_result) = tokio::join!(client_to_backend, backend_to_client);
    if let Err(error) = frontend_result {
        warn!(%client_addr, %error, "frontend relay ended with an error");
    }
    if let Err(error) = backend_result {
        warn!(%client_addr, %error, "backend relay ended with an error");
    }

    state
        .metrics
        .active_connections
        .fetch_sub(1, Ordering::Relaxed);
    drop(permit);
    info!(%client_addr, "connection closed");
    Ok(())
}

async fn relay_frontend(
    reader: &mut tokio::io::ReadHalf<TcpStream>,
    writer: &mut tokio::io::WriteHalf<TcpStream>,
    metrics: Arc<Metrics>,
    log_queries: bool,
    client_addr: SocketAddr,
) -> Result<(), std::io::Error> {
    let mut buffer = [0u8; 16 * 1024];
    let mut pending = Vec::new();
    let mut startup = true;

    loop {
        let count = reader.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        metrics
            .bytes_from_frontend
            .fetch_add(count as u64, Ordering::Relaxed);
        pending.extend_from_slice(&buffer[..count]);
        forward_frontend_packets(
            &mut pending,
            &mut startup,
            writer,
            &metrics,
            log_queries,
            client_addr,
        )
        .await?;
    }
    Ok(())
}

async fn forward_frontend_packets(
    pending: &mut Vec<u8>,
    startup: &mut bool,
    writer: &mut tokio::io::WriteHalf<TcpStream>,
    metrics: &Metrics,
    log_queries: bool,
    client_addr: SocketAddr,
) -> Result<(), std::io::Error> {
    if *startup {
        if pending.len() < 4 {
            return Ok(());
        }
        let length = i32::from_be_bytes(pending[0..4].try_into().unwrap()) as usize;
        if length < 8 || length > 10 * 1024 * 1024 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid PostgreSQL startup packet length",
            ));
        }
        if pending.len() < length {
            return Ok(());
        }

        let packet = pending.drain(..length).collect::<Vec<_>>();
        writer.write_all(&packet).await?;

        if length == 8 {
            let code = i32::from_be_bytes(packet[4..8].try_into().unwrap()) as u32;
            if code == 80877103 {
                return Ok(());
            }
        }

        if let Some((user, database)) = parse_startup_packet(&packet) {
            info!(%client_addr, user = ?user, database = ?database, "PostgreSQL startup");
        }
        *startup = false;
    }

    while pending.len() >= 5 {
        let payload_length = i32::from_be_bytes(pending[1..5].try_into().unwrap()) as i64;
        if payload_length < 4 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid PostgreSQL frontend message length",
            ));
        }
        let total_length = 1usize.saturating_add(payload_length as usize);
        if pending.len() < total_length {
            break;
        }

        let packet = pending.drain(..total_length).collect::<Vec<_>>();
        let message_type = packet[0];
        if message_type == b'Q' || message_type == b'P' {
            if let Some(query) = parse_query_packet(message_type, &packet) {
                metrics.query_count.fetch_add(1, Ordering::Relaxed);
                if log_queries {
                    info!(%client_addr, query = %sanitize_query(&query), "SQL query");
                }
            }
        }
        writer.write_all(&packet).await?;
    }

    Ok(())
}

async fn relay_backend(
    reader: &mut tokio::io::ReadHalf<TcpStream>,
    writer: &mut tokio::io::WriteHalf<TcpStream>,
    metrics: Arc<Metrics>,
) -> Result<(), std::io::Error> {
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let count = reader.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        metrics
            .bytes_from_backend
            .fetch_add(count as u64, Ordering::Relaxed);
        writer.write_all(&buffer[..count]).await?;
    }
    Ok(())
}

fn parse_startup_packet(packet: &[u8]) -> Option<(String, String)> {
    if packet.len() < 8 {
        return None;
    }
    let mut user = None;
    let mut database = None;
    let mut cursor = 8;
    while cursor < packet.len() {
        let key_start = cursor;
        while cursor < packet.len() && packet[cursor] != 0 {
            cursor += 1;
        }
        if cursor >= packet.len() {
            break;
        }
        let key = &packet[key_start..cursor];
        cursor += 1;
        if cursor >= packet.len() {
            break;
        }
        let value_start = cursor;
        while cursor < packet.len() && packet[cursor] != 0 {
            cursor += 1;
        }
        let value = &packet[value_start..cursor];
        cursor += 1;
        match key {
            b"user" => user = String::from_utf8(value.to_vec()).ok(),
            b"database" => database = String::from_utf8(value.to_vec()).ok(),
            _ => {}
        }
    }
    Some((
        user.unwrap_or_else(|| "<none>".to_string()),
        database.unwrap_or_else(|| "<none>".to_string()),
    ))
}

fn parse_query_packet(message_type: u8, packet: &[u8]) -> Option<String> {
    if packet.len() < 6 {
        return None;
    }
    if message_type == b'Q' {
        let payload = &packet[5..];
        let end = payload
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(payload.len());
        return String::from_utf8(payload[..end].to_vec()).ok();
    }
    let payload = &packet[5..];
    let statement_end = payload.iter().position(|byte| *byte == 0)?;
    let query_start = statement_end + 1;
    let query_end = payload[query_start..]
        .iter()
        .position(|byte| *byte == 0)
        .map(|offset| query_start + offset)
        .unwrap_or(payload.len());
    String::from_utf8(payload[query_start..query_end].to_vec()).ok()
}

fn sanitize_query(query: &str) -> String {
    let single_line = query.replace(['\r', '\n'], " ");
    if single_line.len() <= 4096 {
        single_line
    } else {
        single_line.chars().take(4096).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_query() {
        let mut packet = vec![b'Q', 0, 0, 0, 10];
        packet.extend_from_slice(b"select 1");
        packet.push(0);
        assert_eq!(
            parse_query_packet(b'Q', &packet).as_deref(),
            Some("select 1")
        );
    }

    #[test]
    fn parses_extended_query() {
        let mut packet = vec![b'P', 0, 0, 0, 24];
        packet.push(0);
        packet.extend_from_slice(b"select $1");
        packet.push(0);
        packet.extend_from_slice(&[0, 1, 0, 23]);
        assert_eq!(
            parse_query_packet(b'P', &packet).as_deref(),
            Some("select $1")
        );
    }

    #[test]
    fn sanitizes_and_truncates_query() {
        assert_eq!(sanitize_query("select\r\n1"), "select  1");
        assert_eq!(sanitize_query(&"x".repeat(5000)).len(), 4096);
    }
}
