//! Gives up a file of the volume that a person wants to delete.
//!
//! The service deletes nothing there. It says whether the other copies are
//! enough, each one proved by the machine that holds it, and stops answering
//! for this one. In doubt the answer is never [`Standing::Safe`].

use std::sync::Arc;
use std::time::Duration;

use anyhow::ensure;
use banc_proto::diagnostics::item_tag;
use banc_proto::folders::Layout;
use banc_proto::keys::PublicKey;
use banc_proto::local::{Content, PlacedFile, ReleaseCheck, Standing, DEPOT_WAIT, RELEASE_PAGE};
use banc_proto::machine::MachineRole;
use banc_proto::project::Class;
use banc_proto::services::{Holder, Reply, Request, Source, MAX_HOLDERS, MAX_SIZE};
use tokio::task::JoinSet;
use tokio::time::{timeout_at, Instant};

use super::depot::Peers;
use super::{Files, STREAMS};

/// What one machine said.
enum Word {
    Proved,
    /// It answers, and does not have the file.
    Denied,
    Silent,
}

impl Files {
    /// In the order of `files`.
    pub(super) async fn can_release(
        self: &Arc<Self>,
        files: &[ReleaseCheck],
        wait: Duration,
    ) -> anyhow::Result<Vec<Standing>> {
        ensure!(files.len() <= RELEASE_PAGE, "too many files at once");
        let deadline = Instant::now() + wait.min(DEPOT_WAIT);
        let peers = Arc::new(Peers::default());
        let mut standings = vec![Standing::Unknown; files.len()];
        let mut left = files.iter().copied().enumerate();
        let mut asked = JoinSet::new();
        loop {
            while asked.len() < STREAMS {
                let Some((at, file)) = left.next() else { break };
                let (files, peers) = (self.clone(), peers.clone());
                asked.spawn(async move {
                    let (standing, _) = files.standing(&peers, &file).await;
                    (at, standing)
                });
            }
            // What is still being asked at the end stays unknown.
            let Ok(Some(answer)) = timeout_at(deadline, asked.join_next()).await else {
                return Ok(standings);
            };
            let (at, standing) = answer?;
            standings[at] = standing;
        }
    }

    /// The machines that proved they hold it come with [`Standing::Safe`].
    async fn standing(&self, peers: &Peers, file: &ReleaseCheck) -> (Standing, Vec<PublicKey>) {
        let ReleaseCheck { content, original } = file;
        let unknown = (Standing::Unknown, Vec::new());
        // No proof exists for an empty file, and it takes no space.
        if self.depot || content.size == 0 || content.size > MAX_SIZE {
            return unknown;
        }
        let request = Request::Holders { hash: content.hash };
        let holders = match self.link.request(request).await {
            Ok(Reply::Holders { size, holders })
                if size == content.size && holders.len() <= MAX_HOLDERS =>
            {
                holders
            }
            Ok(_) => return unknown,
            Err(error) => {
                // An older server closes the stream.
                tracing::debug!("the server did not say who holds a file: {error:#}");
                return unknown;
            }
        };
        let (depots, others): (Vec<_>, Vec<_>) = holders
            .into_iter()
            .partition(|holder| holder.role == MachineRole::Depot);
        let needed = if *original { 2 } else { 1 };
        let mut proved = Vec::new();
        let silent = self
            .collect(peers, content, depots, needed, &mut proved)
            .await;
        if proved.is_empty() {
            let standing = match silent {
                Some(machine) => Standing::DepotSilent { machine },
                None => Standing::NoDepot,
            };
            return (standing, Vec::new());
        }
        let other = self
            .collect(peers, content, others, needed, &mut proved)
            .await;
        if proved.len() >= needed {
            return (Standing::Safe, proved);
        }
        let standing = match other.or(silent) {
            Some(machine) => Standing::OtherSilent { machine },
            None => Standing::OnlyCopy,
        };
        (standing, Vec::new())
    }

    /// Asks machines one after the other until `needed` have proved it.
    /// Returns the first one that did not answer.
    async fn collect(
        &self,
        peers: &Peers,
        content: &Content,
        holders: Vec<Holder>,
        needed: usize,
        proved: &mut Vec<PublicKey>,
    ) -> Option<String> {
        let mut silent = None;
        for holder in holders {
            if proved.len() >= needed {
                break;
            }
            let (key, name) = (holder.key, holder.name.clone());
            if proved.contains(&key) {
                continue;
            }
            match self.word(peers, content, holder).await {
                Word::Proved => proved.push(key),
                Word::Denied => {}
                Word::Silent => silent = silent.or(Some(name)),
            }
        }
        silent
    }

    async fn word(&self, peers: &Peers, content: &Content, holder: Holder) -> Word {
        let Some(addresses) = holder.addresses else {
            return Word::Silent;
        };
        let source = Source {
            key: holder.key,
            role: holder.role,
            addresses,
        };
        match self.ask_peer(peers, &source, content).await {
            Ok(()) => Word::Proved,
            Err(error) => {
                tracing::debug!("a machine did not prove a file: {error:#}");
                match error.downcast_ref() {
                    Some(
                        banc_blobs::transfer::TransferError::NotFound
                        | banc_blobs::transfer::TransferError::Corrupt,
                    ) => Word::Denied,
                    _ => Word::Silent,
                }
            }
        }
    }

    /// Fresh proofs, then the record goes, then the server withdraws this
    /// copy, then the private copy goes. Cut after any of these, the file of
    /// the volume is still there, and the next synchronization announces it
    /// again. The caller deletes it only after [`Standing::Safe`].
    pub(super) async fn release(
        &self,
        file: &PlacedFile,
        size: u64,
        project: i64,
        (revision, layout): (u32, Layout),
    ) -> anyhow::Result<Standing> {
        let hash = file.hash;
        let check = ReleaseCheck {
            content: Content { hash, size },
            original: layout.class_of(&file.path) == Class::Original,
        };
        let (standing, witnesses) = self.standing(&Peers::default(), &check).await;
        if standing != Standing::Safe {
            return Ok(standing);
        }
        // Nothing announces this content meanwhile.
        let _catalog = self.catalog.lock().await;
        let aside = self.store.set_aside(hash)?;
        let request = Request::Release {
            project,
            path: file.path.clone(),
            revision,
            hash,
            witnesses,
        };
        match self.link.request(request).await {
            Ok(Reply::Ok) => {}
            Ok(Reply::Refused) => {
                self.store.put_back(aside)?;
                return Ok(Standing::Contested);
            }
            // The server may have done it. The record stays away: the next
            // synchronization announces the file again.
            Ok(_) | Err(_) => return Ok(Standing::Unknown),
        }
        self.store.drop_aside(aside)?;
        tracing::info!(name: "file_released", item = item_tag(hash.as_bytes()), size,
            "{}/{} has enough copies elsewhere: given up, for a person to free some space", file.project, file.path);
        Ok(Standing::Safe)
    }
}
