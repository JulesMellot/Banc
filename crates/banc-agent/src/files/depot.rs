//! Asks the depot whether it holds files, at this very moment.
//!
//! The server knows which machines announced a file, sometimes long ago. That
//! is enough to look for a source, not to tell someone to format a card: the
//! depot itself has to prove that it has the content.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Context};
use banc_blobs::transfer::{self, TransferError};
use banc_proto::keys::PublicKey;
use banc_proto::local::{Content, DEPOT_PAGE, DEPOT_WAIT};
use banc_proto::machine::MachineRole;
use banc_proto::services::{Reply, Request, Source, MAX_SIZE};
use iroh::endpoint::Connection;
use tokio::sync::OnceCell;
use tokio::task::JoinSet;
use tokio::time::{timeout, timeout_at, Instant};

use super::{Files, HANDSHAKE, STREAMS};

/// Shorter than the time a look at a card has: a depot that is off must
/// leave some of it for the files of another one.
const CONNECT: Duration = Duration::from_secs(3);

/// One connection per machine for all the files of a request. `None`: it did
/// not answer, and is not tried again for the next file.
#[derive(Default)]
pub(super) struct Peers(crate::Mutex<HashMap<PublicKey, Arc<OnceCell<Option<Connection>>>>>);

impl Files {
    /// In the order of `files`. `None`: nobody could tell, or not in time.
    pub(super) async fn at_depot(
        self: &Arc<Self>,
        files: &[Content],
        wait: Duration,
    ) -> anyhow::Result<Vec<Option<bool>>> {
        ensure!(files.len() <= DEPOT_PAGE, "too many files at once");
        let deadline = Instant::now() + wait.min(DEPOT_WAIT);
        let depots = Arc::new(Peers::default());
        let mut held = vec![None; files.len()];
        let mut left = files.iter().copied().enumerate();
        let mut asked = JoinSet::new();
        loop {
            while asked.len() < STREAMS {
                let Some((at, file)) = left.next() else { break };
                let (files, depots) = (self.clone(), depots.clone());
                asked.spawn(async move { (at, files.ask_depots(&depots, &file).await) });
            }
            // What is still being asked at the end is dropped.
            let Ok(Some(answer)) = timeout_at(deadline, asked.join_next()).await else {
                return Ok(held);
            };
            let (at, word) = answer?;
            match word {
                Ok(word) => held[at] = word,
                Err(error) => tracing::debug!("the server did not name a depot: {error:#}"),
            }
        }
    }

    async fn ask_depots(&self, depots: &Peers, file: &Content) -> anyhow::Result<Option<bool>> {
        let request = Request::Sources { hash: file.hash };
        let Reply::Sources {
            size, mut peers, ..
        } = self.link.request(request).await?
        else {
            return Ok(Some(false));
        };
        peers.retain(|peer| peer.role == MachineRole::Depot);
        if size != file.size || size > MAX_SIZE || peers.is_empty() {
            return Ok(Some(false));
        }
        // Nothing to prove, and nothing to lose.
        if size == 0 {
            return Ok(Some(true));
        }
        let mut word = None;
        for depot in &peers {
            match self.ask_peer(depots, depot, file).await {
                Ok(()) => return Ok(Some(true)),
                Err(error) => {
                    tracing::debug!("the depot did not prove a file: {error:#}");
                    if matches!(
                        error.downcast_ref(),
                        Some(TransferError::NotFound | TransferError::Corrupt)
                    ) {
                        word = Some(false);
                    }
                }
            }
        }
        Ok(word)
    }

    /// An error unless the machine proves at this moment that it has the file.
    pub(super) async fn ask_peer(
        &self,
        peers: &Peers,
        peer: &Source,
        file: &Content,
    ) -> anyhow::Result<()> {
        let cell = crate::lock(&peers.0).entry(peer.key).or_default().clone();
        let connection = cell
            .get_or_init(|| self.connect_peer(peer))
            .await
            .as_ref()
            .context("this machine does not answer")?;
        let (mut send, mut recv) = timeout(HANDSHAKE, connection.open_bi()).await??;
        let proof = transfer::prove(file.hash, file.size, &mut send, &mut recv);
        Ok(timeout(HANDSHAKE, proof).await??)
    }

    /// Directly and through the relay at once: a proof is a few kilobytes,
    /// and iroh moves to the direct path by itself.
    async fn connect_peer(&self, peer: &Source) -> Option<Connection> {
        let relay = self.relay.is_some();
        if !self.reachable(peer, relay) {
            return None;
        }
        match timeout(CONNECT, self.connect(peer, relay)).await {
            Ok(Ok(connection)) => Some(connection),
            Ok(Err(error)) => {
                tracing::debug!("connecting for a proof: {error:#}");
                None
            }
            Err(_) => None,
        }
    }
}
