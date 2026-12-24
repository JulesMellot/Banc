//! The workstations' way to the shared library's PostgreSQL.
//!
//! Every stream of a tunnel goes to `collaboration.postgres`, which only
//! this server's configuration sets. A machine is checked when it connects
//! and each time the access of a machine changes: revoking it cuts its
//! tunnels at once, even if its control connection is already gone. While
//! the team changes its version of Resolve, each stream also asks
//! [`crate::switchover`].

use std::sync::Arc;

use banc_proto::control::close;
use banc_proto::keys::PublicKey;
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler};

use crate::state::AppState;
use crate::{store, switchover};

#[derive(Clone)]
pub struct TunnelProtocol {
    state: Arc<AppState>,
    postgres: Arc<str>,
}

impl TunnelProtocol {
    pub fn new(state: Arc<AppState>, postgres: &str) -> Self {
        Self {
            state,
            postgres: postgres.into(),
        }
    }

    /// The machine's identifier, if it is still in the team. A database
    /// that does not answer opens nothing.
    fn member(&self, key: &PublicKey) -> Option<i64> {
        store::active_machine(&self.state.db(), key)
            .inspect_err(
                |error| tracing::error!(name: "database_failed", "tunnel: database error: {error:#}"),
            )
            .ok()
            .flatten()
            .map(|machine| machine.id)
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
        tracing::info!(name: "tunnel_opened", machine, "tunnel opened");
        let unreachable = move |error: &std::io::Error| {
            tracing::warn!(name: "tunnel_failed", machine, fault = "database_unreachable", "PostgreSQL does not answer: {error}");
        };
        let admit = || switchover::enter(&self.state, machine);
        tokio::select! {
            () = banc_tunnel::exit::serve(&connection, &self.postgres, admit, unreachable) => {}
            () = self.revoked(&key, permissions) => {
                connection.close(close::REVOKED.into(), b"machine revoked");
            }
        }
        tracing::info!(name: "tunnel_closed", machine, "tunnel closed");
        Ok(())
    }
}
