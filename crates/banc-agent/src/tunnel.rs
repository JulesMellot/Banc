//! The way to the shared library: a local PostgreSQL port that comes out on
//! the server's database, open only while Resolve runs.
//!
//! Nothing here runs unless the server says it has a database. Then the
//! agent looks for Resolve every [`CHECK`], since no system announces the
//! start of a program. The agent never says where the tunnel leads.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use banc_proto::local::TunnelState;
use banc_tunnel::entry::{self, Failure};
use iroh::Endpoint;
use tokio::net::TcpListener;

use crate::control::{server_addr, Link};
use crate::state::Enrolled;
use crate::Shared;

/// Resolve takes longer than this to start.
pub const CHECK: Duration = Duration::from_secs(10);
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);

/// Whether DaVinci Resolve is running, `None` when the OS cannot tell.
pub type ResolveState = Arc<dyn Fn() -> Option<bool> + Send + Sync>;

pub struct Settings {
    /// Where Resolve connects. Replaced in tests.
    pub address: SocketAddr,
    pub resolve: ResolveState,
    /// See [`CHECK`].
    pub check: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            address: banc_tunnel::LOCAL_ADDR,
            resolve: Arc::new(banc_platform::machine::resolve_state),
            check: CHECK,
        }
    }
}

/// Never ends. Dropping the future closes the port and every connection.
pub(crate) async fn run(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
    shared: &Arc<Shared>,
    link: &Link,
    settings: &Settings,
) {
    let mut offered = link.tunnel.subscribe();
    loop {
        shared.set_tunnel(TunnelState::Off);
        if offered.wait_for(|offered| *offered).await.is_err() {
            return std::future::pending().await;
        }
        tokio::select! {
            () = follow_resolve(endpoint, enrolled, shared, settings) => {}
            _ = offered.wait_for(|offered| !*offered) => {}
        }
    }
}

async fn follow_resolve(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
    shared: &Arc<Shared>,
    settings: &Settings,
) {
    shared.set_tunnel(TunnelState::WaitingForResolve);
    loop {
        until_resolve(settings, true).await;
        if is_ahead(shared).await {
            if shared.set_tunnel(TunnelState::Held) != TunnelState::Held {
                tracing::warn!(name: "library_held", "this Resolve is ahead of the shared library: tunnel closed until the change of version");
            }
            tokio::time::sleep(settings.check).await;
            if resolve(settings).await == Some(false) {
                shared.set_tunnel(TunnelState::WaitingForResolve);
            }
            continue;
        }
        let listener = match listen(settings.address).await {
            Ok(listener) => listener,
            Err(error) => {
                report_port(shared, settings.address, &error);
                tokio::time::sleep(settings.check).await;
                // The port matters again when Resolve is back.
                if resolve(settings).await == Some(false) {
                    shared.set_tunnel(TunnelState::WaitingForResolve);
                }
                continue;
            }
        };
        shared.set_tunnel(TunnelState::Open);
        tracing::info!(name: "tunnel_opened", address = %settings.address, "Resolve is open: tunnel to the shared library opened");
        tokio::select! {
            () = carry(endpoint, enrolled, shared, listener) => {}
            () = until_resolve(settings, false) => {}
        }
        shared.set_tunnel(TunnelState::WaitingForResolve);
        tracing::info!(name: "tunnel_closed", "Resolve is closed: tunnel closed");
    }
}

/// Returns once Resolve is known to run, or known not to. An unknown answer
/// changes nothing.
async fn until_resolve(settings: &Settings, running: bool) {
    while resolve(settings).await != Some(running) {
        tokio::time::sleep(settings.check).await;
    }
}

/// The check runs a system command on some systems.
async fn resolve(settings: &Settings) -> Option<bool> {
    let resolve = settings.resolve.clone();
    tokio::task::spawn_blocking(move || resolve())
        .await
        .ok()
        .flatten()
}

/// Looks at the Resolve installed at this moment, which also tells the
/// server about another one.
async fn is_ahead(shared: &Arc<Shared>) -> bool {
    let shared = shared.clone();
    tokio::task::spawn_blocking(move || {
        let resolve = shared.inventory().resolve;
        resolve.is_some_and(|resolve| shared.resolve.is_ahead(&resolve.version))
    })
    .await
    .unwrap_or(false)
}

async fn listen(address: SocketAddr) -> std::io::Result<TcpListener> {
    let added = tokio::task::spawn_blocking(move || banc_platform::loopback::ensure(address.ip()))
        .await
        .map_err(std::io::Error::other)??;
    if added {
        tracing::info!(name: "loopback_added", address = %address.ip(), "local address added to this machine");
    }
    TcpListener::bind(address).await
}

fn port_state(error: &std::io::Error) -> TunnelState {
    if error.kind() == std::io::ErrorKind::AddrInUse {
        TunnelState::PortTaken
    } else {
        TunnelState::PortFailed
    }
}

/// Said once, not at every new attempt.
fn report_port(shared: &Shared, address: SocketAddr, error: &std::io::Error) {
    let state = port_state(error);
    if shared.set_tunnel(state) == state {
        return;
    }
    if state == TunnelState::PortTaken {
        tracing::warn!(name: "tunnel_port_taken", number = address.port(), "{address} is used by another program: no shared library");
    } else {
        tracing::warn!(name: "tunnel_failed", fault = "io", number = error.raw_os_error(), "listening on {address}: {error}");
    }
}

async fn carry(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
    shared: &Arc<Shared>,
    listener: TcpListener,
) {
    let addr = server_addr(enrolled);
    let endpoint = endpoint.clone();
    let dial = move || {
        let (endpoint, addr) = (endpoint.clone(), addr.clone());
        async move {
            tokio::time::timeout(DIAL_TIMEOUT, endpoint.connect(addr, banc_tunnel::ALPN))
                .await
                .map_err(|_| "timed out".to_owned())?
                .map_err(|error| error.to_string())
        }
    };
    let shared = shared.clone();
    let report = Arc::new(move |result: Result<(), Failure>| {
        let state = match &result {
            Ok(()) => TunnelState::Open,
            Err(Failure::Server(_)) => TunnelState::ServerUnreachable,
            Err(Failure::Database) => TunnelState::DatabaseUnreachable,
            Err(Failure::Held) => TunnelState::Held,
            // Says nothing about the next connection.
            Err(Failure::Busy | Failure::Cut(_)) => return,
        };
        // Resolve tries again by itself: only the first failure is logged.
        if shared.set_tunnel(state) == state {
            return;
        }
        match result {
            Ok(()) => {
                tracing::info!(name: "tunnel_opened", "the shared library answers again");
            }
            Err(Failure::Held) => {
                tracing::info!(name: "library_held", "the server keeps the shared library closed for now");
            }
            Err(error) => {
                let fault = match error {
                    Failure::Database => "database_unreachable",
                    _ => "server_unreachable",
                };
                tracing::warn!(name: "tunnel_failed", fault, "tunnel: {error}");
            }
        }
    });
    entry::serve(listener, dial, report).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_taken_port_is_told_from_another_failure() {
        let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = other.local_addr().unwrap();
        let error = listen(address).await.unwrap_err();
        assert_eq!(port_state(&error), TunnelState::PortTaken);

        let error = listen("192.0.2.1:5432".parse().unwrap()).await.unwrap_err();
        assert_eq!(port_state(&error), TunnelState::PortFailed);
    }

    #[tokio::test]
    async fn an_unknown_answer_neither_opens_nor_closes() {
        let settings = Settings {
            resolve: Arc::new(|| None),
            check: Duration::from_millis(1),
            ..Settings::default()
        };
        for running in [true, false] {
            let wait = until_resolve(&settings, running);
            let waited = tokio::time::timeout(Duration::from_millis(50), wait).await;
            assert!(waited.is_err(), "{running}");
        }
    }
}
