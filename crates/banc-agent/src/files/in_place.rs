//! The files of the Banc volume, held where they are instead of copied.
//!
//! The caller names a project and a path inside it. The service opens the
//! file itself, only under the volume and never through a link
//! ([`banc_platform::volume::open_file`]), and serves it only if its content
//! is the one the caller gave the hash of: someone who cannot read a file
//! cannot have it shared either.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Context};
use banc_blobs::{Hash, Holding, StoreError};
use banc_proto::diagnostics::item_tag;
use banc_proto::folders::PROXY;
use banc_proto::local::{self, PlacedFile, Registration, Request, Response, HELD_PAGE};
use banc_proto::machine::MachineRole;
use banc_proto::services::{Reply, Request as Service, MAX_SIZE};

use super::Files;

impl Files {
    pub(crate) async fn answer_in_place(self: &Arc<Self>, request: Request) -> Response {
        let answer = match request {
            Request::Register {
                file,
                size,
                replaces,
            } => self
                .register(&file, size, replaces)
                .await
                .map(|registration| Response::Registered { registration }),
            Request::Held { hashes } => self.held(&hashes),
            Request::KeepRevision { hash } => self
                .keep_revision(hash)
                .await
                .map(|()| Response::RevisionKept),
            Request::AtDepot { files, wait_ms } => self
                .at_depot(&files, Duration::from_millis(wait_ms))
                .await
                .map(|held| Response::AtDepot { held }),
            Request::CanRelease { files, wait_ms } => self
                .can_release(&files, Duration::from_millis(wait_ms))
                .await
                .map(|standings| Response::Standings { standings }),
            Request::Release {
                file,
                size,
                project,
                revision,
                layout,
            } => self
                .release(&file, size, project, (revision, layout))
                .await
                .map(|standing| Response::Standings {
                    standings: vec![standing],
                }),
            _ => Err(anyhow::anyhow!("unexpected request")),
        };
        answer.unwrap_or_else(|error| {
            tracing::warn!(name: "file_in_place_failed", "holding a file in place: {error:#}");
            Response::Error {
                code: "file_service".to_owned(),
                message: format!("{error:#}"),
            }
        })
    }

    async fn register(
        &self,
        file: &PlacedFile,
        size: u64,
        replaces: Option<Hash>,
    ) -> anyhow::Result<Registration> {
        let refused = |reason: &str| {
            Ok(Registration::Refused {
                reason: reason.to_owned(),
            })
        };
        // Its files must outlive the projects.
        if self.depot {
            return refused("the depot keeps its own copies");
        }
        ensure!(size <= MAX_SIZE, "file too large");
        ensure!(self.link.server.borrow().is_some(), "team services offline");
        let hash = file.hash;
        let place = format!("{}/{}", file.project, file.path);
        // Whatever the layout: a clip in such a folder of a person is small
        // enough too.
        let is_proxy = file
            .path
            .split('/')
            .any(|folder| folder.eq_ignore_ascii_case(PROXY));
        let _slot = self.hashing.of(is_proxy).acquire().await?;
        let checked = match self.store.check_in_place(&place, hash, size).await {
            Ok(Some(checked)) => checked,
            Ok(None) | Err(StoreError::Changed) => return Ok(Registration::Different),
            Err(StoreError::Io(error)) => return refused(&error.to_string()),
            Err(error) => return Err(error.into()),
        };
        // Announced before the private copy goes: a server out of reach
        // leaves everything as it was.
        let catalog = self.catalog.lock().await;
        self.announce(hash, size).await?;
        let adopted = self.store.adopt(checked);
        drop(catalog);
        if adopted.is_err() {
            self.withdraw_if_gone(hash).await?;
        }
        match adopted {
            Ok(_) => {}
            Err(StoreError::Changed) => return Ok(Registration::Different),
            Err(error) => return Err(error.into()),
        }
        tracing::info!(name: "file_in_place", item = item_tag(hash.as_bytes()), size,
            "holding {place} in place, without a copy");
        if let Some(old) = replaces.filter(|old| *old != hash) {
            if self.store.is_in_place(old)? {
                self.withdraw_if_gone(old).await?;
            }
        }
        Ok(Registration::InPlace)
    }

    fn held(&self, hashes: &[Hash]) -> anyhow::Result<Response> {
        ensure!(hashes.len() <= HELD_PAGE, "too many files at once");
        let holdings = hashes
            .iter()
            .map(|hash| match self.store.holding(*hash) {
                Ok(Holding::InPlace) => local::Holding::InPlace,
                Ok(Holding::Copy) => local::Holding::Copy,
                // Unreadable: registering it will say why.
                Ok(Holding::Missing) | Err(_) => local::Holding::Missing,
            })
            .collect();
        Ok(Response::Held { holdings })
    }

    /// Replacing the only file with this content would lose a revision the
    /// depot has not taken yet: then the service keeps a copy, which the
    /// depot will find here.
    async fn keep_revision(&self, hash: Hash) -> anyhow::Result<()> {
        match self.store.holding(hash)? {
            Holding::Copy => return Ok(()),
            Holding::Missing => anyhow::bail!("this revision is not here any more"),
            Holding::InPlace => {}
        }
        // Only lists the machines that are connected. A depot that is off
        // costs a copy, never a revision.
        if let Reply::Sources { peers, .. } = self.link.request(Service::Sources { hash }).await? {
            if peers.iter().any(|peer| peer.role == MachineRole::Depot) {
                return Ok(());
            }
        }
        self.store
            .keep_copy(hash)
            .await
            .context("keeping the previous revision")
    }
}
