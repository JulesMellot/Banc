//! The workstations' way to the shared library's PostgreSQL.
//!
//! Every stream of a tunnel goes to `collaboration.postgres`, which only
//! this server's configuration sets. It comes from the machine's own address
//! if its agent carries the connections between Resolves. A machine is
//! checked when it connects and each time the access of a machine changes:
//! revoking it cuts its tunnels at once, even if its control connection is
//! already gone. While the team changes its version of Resolve, each stream
//! also asks [`crate::switchover`].

use std::future::Future;
use std::net::Ipv4Addr;
use std::sync::Arc;

use banc_proto::collaborators;
use banc_proto::control::close;
use banc_proto::keys::PublicKey;
use banc_tunnel::exit::Database;
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler};

use crate::collaborators::Board;
use crate::state::AppState;
use crate::store::{self, MachineRow};
use crate::switchover;

#[derive(Clone)]
pub struct TunnelProtocol {
    state: Arc<AppState>,
}

impl TunnelProtocol {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    /// Without an address, the one of this server.
    fn connect(
        &self,
        address: Option<Ipv4Addr>,
    ) -> impl Future<Output = std::io::Result<Box<dyn Database>>> + Send + 'static {
        let state = self.state.clone();
        async move {
            let library = state
                .library
                .as_ref()
                .ok_or(std::io::ErrorKind::Unsupported)?;
            let Some(address) = address else {
                return library.connect_shared().await;
            };
            let (database, own) = library.connect(address).await?;
            if state.collaborators.shares_address(!own) {
                tracing::warn!(name: "library_shared_address", "the relay of PostgreSQL is missing, update its image: two people cannot have the same project open");
            }
            Ok(database)
        }
    }

    /// The machine, if it is still in the team. A database
    /// that does not answer opens nothing.
    fn member(&self, key: &PublicKey) -> Option<MachineRow> {
        store::active_machine(&self.state.db(), key)
            .inspect_err(
                |error| tracing::error!(name: "database_failed", "tunnel: database error: {error:#}"),
            )
            .ok()
            .flatten()
    }

    /// Returns when the machine leaves the team.
    async fn revoked(&self, key: &PublicKey, mut permissions: tokio::sync::watch::Receiver<()>) {
        while permissions.changed().await.is_ok() {
            if self.member(key).is_none() {
                return;
            }
        }
    }
}

impl std::fmt::Debug for TunnelProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TunnelProtocol")
    }
}

impl ProtocolHandler for TunnelProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let key = connection.remote_id();
        // Before the check, so that no revocation falls in between.
        let permissions = self.state.connections.permissions();
        let Some(machine) = self.member(&key) else {
            tracing::info!(name: "tunnel_refused", key = %key.fmt_short(), "tunnel refused: unknown machine");
            connection.close(close::UNKNOWN_MACHINE.into(), b"unknown machine");
            return Ok(());
        };
        // Only at the start: someone who gets this role while a project is
        // open in their Resolve keeps its database until they close it.
        if machine.is_camera() {
            connection.close(close::PROTOCOL.into(), b"no library for this role");
            return Ok(());
        }
        let machine = machine.id;
        tracing::info!(name: "tunnel_opened", machine, "tunnel opened");
        let unreachable = move |error: &std::io::Error| {
            tracing::warn!(name: "tunnel_failed", machine, fault = "database_unreachable", "PostgreSQL does not answer: {error}");
        };
        let address = (connection.alpn() == banc_tunnel::ALPN_OWN_ADDRESS)
            .then(|| collaborators::address(machine))
            .flatten();
        let _inside = Board::enter(&self.state, machine, address.is_some());
        let connect = || self.connect(address);
        let admit = || switchover::enter(&self.state, machine);
        tokio::select! {
            () = banc_tunnel::exit::serve(&connection, connect, admit, unreachable) => {}
            () = self.revoked(&key, permissions) => {
                connection.close(close::REVOKED.into(), b"machine revoked");
            }
        }
        tracing::info!(name: "tunnel_closed", machine, "tunnel closed");
        Ok(())
    }
}
