//! TCP listener for incoming connections.
//!
//! Accepts connections on login (7171) and game (7172) ports.
//! Maps to C++ `src/server/server.hpp` ServiceManager.

use crate::server::connection::Connection;
use anyhow::{Context, Result};
use socket2::{Domain, Protocol, Socket, TcpKeepalive, Type};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpListener;
use tracing::{info, warn};

/// Service port type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceType {
    Login, // Port 7171
    Game,  // Port 7172
}

/// Listen backlog. Linux default is 128 (somaxconn cap), Windows is similar.
/// 512 keeps room for accept-bursts during login storms (200+ players reconnect
/// after server restart) without requiring kernel tuning.
const LISTEN_BACKLOG: i32 = 512;

/// TCP keepalive probe schedule. Idle connections start probing after 60s,
/// retry every 10s, drop after 3 failed probes (~90s). This catches half-open
/// sockets from clients that vanish without sending FIN (laptop closed, NAT
/// timeout, mobile carrier handoff) so they do not pile up indefinitely.
const KEEPALIVE_IDLE: Duration = Duration::from_secs(60);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
const KEEPALIVE_RETRIES: u32 = 3;

/// Build a `tokio::net::TcpListener` with hardened socket options.
///
/// - `SO_REUSEADDR=1`: allow rebinding immediately after a server restart even
///   if connections are still in TIME_WAIT (avoids "Address already in use"
///   for ~60s during graceful restarts).
/// - `listen(LISTEN_BACKLOG)`: explicit accept queue depth, see constant.
/// - Non-blocking + tokio registration: the resulting listener integrates with
///   the tokio runtime exactly like `TcpListener::bind`.
///
/// Note: `SO_KEEPALIVE` is configured per-accepted-stream (not on the listener
/// itself), so we apply it inside the accept loop.
pub fn build_listener(addr: SocketAddr) -> Result<TcpListener> {
    let domain = if addr.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))
        .with_context(|| format!("failed to create socket for {}", addr))?;

    // SO_REUSEADDR — restart-friendly. NOT SO_REUSEPORT, which on Linux would
    // load-balance across processes (we only ever run one server).
    socket
        .set_reuse_address(true)
        .with_context(|| format!("failed to set SO_REUSEADDR on {}", addr))?;

    socket
        .set_nonblocking(true)
        .with_context(|| format!("failed to set non-blocking on {}", addr))?;

    socket
        .bind(&addr.into())
        .with_context(|| format!("failed to bind {}", addr))?;
    socket
        .listen(LISTEN_BACKLOG)
        .with_context(|| format!("failed to listen on {}", addr))?;

    let std_listener: std::net::TcpListener = socket.into();
    let listener = TcpListener::from_std(std_listener)
        .with_context(|| format!("failed to register listener with tokio for {}", addr))?;
    Ok(listener)
}

/// Apply `SO_KEEPALIVE` with the project's idle/interval/retries schedule to
/// a freshly accepted stream. Logged on failure but not fatal — the connection
/// can still proceed without keepalive (it just won't auto-drop half-open
/// sockets).
fn configure_keepalive(stream: &tokio::net::TcpStream, peer: SocketAddr) {
    // We need raw socket access for the keepalive knobs. socket2 borrows the
    // tokio stream non-destructively via `SockRef`.
    let sock_ref = socket2::SockRef::from(stream);

    let mut ka = TcpKeepalive::new()
        .with_time(KEEPALIVE_IDLE)
        .with_interval(KEEPALIVE_INTERVAL);

    // `with_retries` is only exposed by socket2 on a subset of Unix targets
    // (Linux, FreeBSD, Fuchsia, Android, NetBSD). Windows and macOS do not
    // surface a per-connection retry count via setsockopt, so socket2 omits
    // the method there. Keep the cfg list aligned with socket2's gating to
    // avoid E0599 on platforms that build but do not expose the method.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        ka = ka.with_retries(KEEPALIVE_RETRIES);
    }
    // Suppress unused-mut warning on platforms that skip the cfg block.
    let _ = &mut ka;

    if let Err(e) = sock_ref.set_tcp_keepalive(&ka) {
        warn!("Failed to set SO_KEEPALIVE on {}: {}", peer, e);
    }
}

/// Start listening on a port and spawn connection handlers.
pub async fn start_listener(
    bind_addr: &str,
    port: u16,
    service_type: ServiceType,
    connection_handler: impl Fn(Connection, ServiceType) + Send + Sync + Clone + 'static,
) -> Result<()> {
    let addr_str = format!("{}:{}", bind_addr, port);
    let socket_addr: SocketAddr = addr_str
        .parse()
        .with_context(|| format!("invalid bind address {}", addr_str))?;
    let listener = build_listener(socket_addr)?;
    info!(
        "Listening on {} for {:?} connections (backlog={}, keepalive={}s/{}s/{})",
        addr_str,
        service_type,
        LISTEN_BACKLOG,
        KEEPALIVE_IDLE.as_secs(),
        KEEPALIVE_INTERVAL.as_secs(),
        KEEPALIVE_RETRIES,
    );

    loop {
        match listener.accept().await {
            Ok((stream, peer_addr)) => {
                // Disable Nagle's algorithm — we send many small packets
                // (walks, broadcasts, stats updates) and cannot tolerate the
                // 40-200ms coalescing delay Nagle imposes on interactive
                // workloads. Tibia's protocol is strictly request/response
                // style, with most S2C packets being <200 bytes.
                if let Err(e) = stream.set_nodelay(true) {
                    warn!("Failed to set TCP_NODELAY on {}: {}", peer_addr, e);
                }
                // SO_KEEPALIVE: drop half-open sockets where the peer
                // vanished without FIN.
                configure_keepalive(&stream, peer_addr);

                let conn = Connection::new(stream, peer_addr);
                let handler = connection_handler.clone();
                tokio::spawn(async move {
                    handler(conn, service_type);
                });
            }
            Err(e) => {
                warn!("Failed to accept connection: {}", e);
                // Defensive sleep to avoid spinning at 100% CPU if accept()
                // fails repeatedly (e.g. EMFILE — too many open files).
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Smoke test: build_listener succeeds on an ephemeral port and the
    /// returned listener accepts a real connection.
    #[tokio::test(flavor = "current_thread")]
    async fn build_listener_binds_ephemeral_port() {
        let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let listener = build_listener(addr).expect("bind ephemeral");
        let local = listener.local_addr().expect("local_addr");

        // Connect from a client; if the listener is wired correctly it
        // accepts within the timeout.
        let connect = tokio::spawn(async move { tokio::net::TcpStream::connect(local).await });
        let (_stream, peer) = listener.accept().await.expect("accept");
        let _client = connect.await.expect("join").expect("connect");
        // Sanity: accepted peer is loopback.
        assert!(peer.ip().is_loopback());
    }

    /// SO_REUSEADDR works: we can bind, drop, and immediately rebind on the
    /// same port without TIME_WAIT errors.
    #[tokio::test(flavor = "current_thread")]
    async fn build_listener_reuses_address() {
        // Pick an ephemeral port via a temp listener so we know it's free.
        let probe: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let l1 = build_listener(probe).expect("bind 1");
        let local = l1.local_addr().expect("local_addr");
        drop(l1);

        // Re-binding the exact same port without REUSEADDR can fail on some
        // platforms; with REUSEADDR it should succeed.
        let l2 = build_listener(local);
        assert!(l2.is_ok(), "expected SO_REUSEADDR rebind to succeed: {:?}", l2.err());
    }

    /// Keepalive configuration on an accepted stream does not panic and
    /// leaves the stream usable.
    #[tokio::test(flavor = "current_thread")]
    async fn configure_keepalive_does_not_panic() {
        let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let listener = build_listener(addr).expect("bind");
        let local = listener.local_addr().expect("local_addr");

        let connect = tokio::spawn(async move { tokio::net::TcpStream::connect(local).await });
        let (stream, peer) = listener.accept().await.expect("accept");
        configure_keepalive(&stream, peer);
        let _client = connect.await.expect("join").expect("connect");
    }
}
