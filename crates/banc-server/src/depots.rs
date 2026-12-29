//! How the server reaches a depot: over the iroh endpoint, for a proof or
//! for a part of a file. The depot asks the server back whether it may answer
//! (`catalog::server_may_ask`).

use std::sync::OnceLock;
use std::time::Duration;

use banc_proto::keys::PublicKey;
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr, RelayUrl};
use tokio::time::timeout;

use crate::state::AppState;

/// For a depot to answer.
pub(crate) const ANSWER: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Depots(OnceLock<Network>);

struct Network {
    endpoint: Endpoint,
    /// The server's own relay, for a depot no other way leads to.
    relay: Option<RelayUrl>,
}

impl Depots {
    /// Once the server listens, and before anything is asked.
    pub fn connect(&self, endpoint: &Endpoint, relay: Option<RelayUrl>) {
        let _ = self.0.set(Network {
            endpoint: endpoint.clone(),
            relay,
        });
    }

    /// `None`: it is not connected to the server, does not answer, or is too
    /// old for this protocol.
    pub async fn call(
        &self,
        state: &AppState,
        depot: PublicKey,
        protocol: &[u8],
    ) -> Option<Connection> {
        let network = self.0.get()?;
        // Not connected to the server: not called at all.
        let addresses = state.connections.addresses(&depot)?;
        let mut addr = EndpointAddr::new(depot);
        let mine: Vec<_> = (network.endpoint.addr().ip_addrs())
            .map(std::net::SocketAddr::ip)
            .collect();
        for address in banc_proto::direct::callable(&addresses, &mine) {
            addr = addr.with_ip_addr(address);
        }
        if let Some(relay) = &network.relay {
            addr = addr.with_relay_url(relay.clone());
        }
        match timeout(ANSWER, network.endpoint.connect(addr, protocol)).await {
            Ok(Ok(connection)) => Some(connection),
            Ok(Err(error)) => {
                tracing::debug!("connecting to the depot: {error:#}");
                None
            }
            Err(_) => None,
        }
    }
}
