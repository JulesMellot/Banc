//! The way to the shared library: a local PostgreSQL port that comes out on
//! the server's database, only while Resolve runs.
//!
//! Nothing here runs unless the server says it has a database. Then the
//! agent looks for Resolve every [`CHECK`], since no system announces the
//! start of a program. That is too late for Resolve, which goes to its last
//! library as soon as it starts and does not try again: the port listens
//! before it, and a connection makes the agent look at once. Anything else
//! that knocks while Resolve is closed is hung up on, and the server is not
//! called. The agent never says where the tunnel leads.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use banc_proto::local::TunnelState;
use banc_tunnel::entry::{self, Failure};
use iroh::Endpoint;
use tokio::net::{TcpListener, TcpStream};

use crate::control::{server_addr, Link};
use crate::state::Enrolled;
use crate::Shared;

pub const CHECK: Duration = Duration::from_secs(10);
/// After a connection that was not Resolve's: looking for it has a cost.
const KNOCK_PAUSE: Duration = Duration::from_secs(1);
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);

/// Whether DaVinci Resolve is running, `None` when the OS cannot tell.
pub type ResolveState = Arc<dyn Fn() -> Option<bool> + Send + Sync>;

pub struct Settings {
    /// Where Resolve connects. Replaced in tests.
    pub address: SocketAddr,
    pub resolve: ResolveState,
    /// See [`CHECK`].
    pub check: Duration,
    /// Carries the connections between the Resolves too. An agent that does
    /// not is served as an older one.
    pub collaborators: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            address: banc_tunnel::LOCAL_ADDR,
            resolve: Arc::new(banc_platform::machine::resolve_state),
            check: CHECK,
            collaborators: true,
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
            () = follow_resolve(endpoint, enrolled, shared, link, settings) => {}
            _ = offered.wait_for(|offered| !*offered) => {}
        }
        link.library_open.send_replace(false);
        link.library_used.send_replace(false);
    }
}

async fn follow_resolve(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
    shared: &Arc<Shared>,
    link: &Link,
    settings: &Settings,
) {
    shared.set_tunnel(TunnelState::WaitingForResolve);
    let mut port = None;
    loop {
        let first = until_wanted(settings, &mut port).await;
        if is_ahead(shared).await {
            // Closed, for Resolve not to wait for an answer.
            port = None;
            if shared.set_tunnel(TunnelState::Held) != TunnelState::Held {
                tracing::warn!(name: "library_held", "this Resolve is ahead of the shared library: tunnel closed until the change of version");
            }
            tokio::time::sleep(settings.check).await;
            if resolve(settings).await == Some(false) {
                shared.set_tunnel(TunnelState::WaitingForResolve);
            }
            continue;
        }
        let ready = match port.take() {
            Some(listener) => Ok(listener),
            None => listen(settings.address).await,
        };
        let listener = match ready {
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
        let linked = settings.collaborators && *link.own_address.borrow();
        link.library_open.send_replace(linked);
        link.library_used.send_replace(true);
        tokio::select! {
            () = carry(endpoint, enrolled, shared, link, settings, &listener, first) => {}
            () = until_closed(settings) => {}
        }
        link.library_open.send_replace(false);
        link.library_used.send_replace(false);
        port = Some(listener);
        shared.set_tunnel(TunnelState::WaitingForResolve);
        tracing::info!(name: "tunnel_closed", "Resolve is closed: tunnel closed");
    }
}

/// Returns once Resolve is known to run, with its connection if that is what
/// told. Keeps the port listening meanwhile. A port that cannot be opened is
/// only told once Resolve needs it.
async fn until_wanted(settings: &Settings, port: &mut Option<TcpListener>) -> Option<TcpStream> {
    loop {
        if resolve(settings).await == Some(true) {
            return None;
        }
        if port.is_none() {
            *port = listen(settings.address).await.ok();
        }
        tokio::select! {
            tcp = knock(port.as_ref()) => {
                if resolve(settings).await == Some(true) {
                    return Some(tcp);
                }
                drop(tcp);
                tokio::time::sleep(KNOCK_PAUSE.min(settings.check)).await;
            }
            () = tokio::time::sleep(settings.check) => {}
        }
    }
}

/// The next connection to the port. Never without a port.
async fn knock(port: Option<&TcpListener>) -> TcpStream {
    if let Some(listener) = port {
        if let Ok((tcp, _)) = listener.accept().await {
            return tcp;
        }
    }
    std::future::pending().await
}

/// Returns once Resolve is known not to run. An unknown answer changes
/// nothing.
async fn until_closed(settings: &Settings) {
    while resolve(settings).await != Some(false) {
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
    link: &Link,
    settings: &Settings,
    listener: &TcpListener,
    first: Option<TcpStream>,
) {
    let addr = server_addr(enrolled);
    let endpoint = endpoint.clone();
    let own_address = link.own_address.subscribe();
    let collaborators = settings.collaborators;
    let dial = move || {
        let (endpoint, addr) = (endpoint.clone(), addr.clone());
        let alpn = if collaborators && *own_address.borrow() {
            banc_tunnel::ALPN_OWN_ADDRESS
        } else {
            banc_tunnel::ALPN
        };
        async move {
            tokio::time::timeout(DIAL_TIMEOUT, endpoint.connect(addr, alpn))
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
    entry::serve(listener, first, dial, report).await;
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
            address: "127.0.0.1:0".parse().unwrap(),
            resolve: Arc::new(|| None),
            check: Duration::from_millis(1),
            collaborators: false,
        };
        let wait = Duration::from_millis(50);
        let mut port = None;
        let opened = tokio::time::timeout(wait, until_wanted(&settings, &mut port)).await;
        assert!(opened.is_err());
        let closed = tokio::time::timeout(wait, until_closed(&settings)).await;
        assert!(closed.is_err());
    }
}
