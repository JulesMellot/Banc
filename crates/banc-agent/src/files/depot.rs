//! Asks the depot whether it holds a file, at this very moment.
//!
//! The server knows which machines announced a file, sometimes long ago. That
//! is enough to look for a source, not to tell someone to format a card: the
//! depot itself has to prove that it has the content.

use anyhow::ensure;
use banc_blobs::transfer::{self, TransferError};
use banc_proto::local::{Content, DEPOT_PAGE};
use banc_proto::machine::MachineRole;
use banc_proto::services::{Reply, Request, Source, MAX_SIZE};
use tokio::time::timeout;

use super::{Files, HANDSHAKE};

/// What a depot says about a file.
enum Word {
    Held,
    NotHeld,
    /// No answer. The next files would only wait as long.
    Silent,
}

impl Files {
    pub(super) async fn at_depot(&self, files: &[Content]) -> anyhow::Result<Vec<bool>> {
        ensure!(files.len() <= DEPOT_PAGE, "too many files at once");
        let mut held = Vec::with_capacity(files.len());
        for file in files {
            match self.ask_depots(file).await? {
                Word::Held => held.push(true),
                Word::NotHeld => held.push(false),
                Word::Silent => break,
            }
        }
        held.resize(files.len(), false);
        Ok(held)
    }

    async fn ask_depots(&self, file: &Content) -> anyhow::Result<Word> {
        let request = Request::Sources { hash: file.hash };
        let Reply::Sources { size, mut peers } = self.link.request(request).await? else {
            return Ok(Word::NotHeld);
        };
        peers.retain(|peer| peer.role == MachineRole::Depot);
        if size != file.size || size > MAX_SIZE || peers.is_empty() {
            return Ok(Word::NotHeld);
        }
        // Nothing to prove, and nothing to lose.
        if size == 0 {
            return Ok(Word::Held);
        }
        let mut word = Word::Silent;
        for depot in &peers {
            match self.ask_depot(depot, file).await {
                Word::Held => return Ok(Word::Held),
                Word::NotHeld => word = Word::NotHeld,
                Word::Silent => {}
            }
        }
        Ok(word)
    }

    async fn ask_depot(&self, depot: &Source, file: &Content) -> Word {
        for relay in [false, true] {
            if !self.reachable(depot, relay) {
                continue;
            }
            match self.proof(depot, relay, file).await {
                Ok(()) => return Word::Held,
                Err(error) => {
                    tracing::debug!("the depot did not prove a file: {error:#}");
                    if matches!(
                        error.downcast_ref(),
                        Some(TransferError::NotFound | TransferError::Corrupt)
                    ) {
                        return Word::NotHeld;
                    }
                }
            }
        }
        Word::Silent
    }

    async fn proof(&self, depot: &Source, relay: bool, file: &Content) -> anyhow::Result<()> {
        let connection = self.connect(depot, relay).await?;
        let (mut send, mut recv) = timeout(HANDSHAKE, connection.open_bi()).await??;
        let proof = transfer::prove(file.hash, file.size, &mut send, &mut recv);
        Ok(timeout(HANDSHAKE, proof).await??)
    }
}
