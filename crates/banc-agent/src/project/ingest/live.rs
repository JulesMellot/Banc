//! Sends each file of a card to the team as soon as its copy is verified.
//!
//! The copy blocks for as long as it takes, on a thread of its own. What it
//! verified comes here, one file after the other in the order of the copy:
//! the proxies of the camera first. This only shortens the wait. Whatever
//! does not leave here, because the server is away or for any other reason,
//! leaves with the synchronization that follows the copy, or a later one.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Context;
use banc_proto::folders::Layout;
use banc_proto::local::{PlacedFile, Registration, Request, Response};
use banc_proto::project::{self, Class, Project, Reply};
use tokio::sync::mpsc::{self, UnboundedReceiver};

use super::super::{ask, ask_server, Result};
use super::journal::{Copied, Journal, Line};
use super::{copy_with, now, Order, Outcome, Progress, Team};

/// [`super::copy`], with each file published once it is verified.
pub async fn copy(
    volume: &Path,
    project: &Project,
    order: &Order,
    team: &Team,
    mut progress: impl FnMut(Progress),
) -> Result<Outcome> {
    let Some(socket) = team.socket.clone() else {
        return super::copy(volume, project, order, team, progress);
    };
    let (say, mut said) = mpsc::unbounded_channel();
    let (verified, files) = mpsc::unbounded_channel();
    let over = Arc::new(AtomicBool::new(false));
    let sender = Sender {
        socket,
        project: project.clone(),
        // Those of an existing project have their clips already, and the
        // synchronization knows how to say it.
        idle: order.existing,
        rushes_later: order.rushes_later,
        over: over.clone(),
    };
    let sending = tokio::spawn(sender.run(files));
    let copying = {
        let (volume, project) = (volume.to_owned(), project.clone());
        let (order, team) = (order.clone(), team.clone());
        tokio::task::spawn_blocking(move || {
            let progress = |progress| {
                let _ = say.send(progress);
            };
            copy_with(
                (&volume, &project),
                &order,
                &team,
                progress,
                |lock, report, file| {
                    let _ = verified.send((lock.clone(), report.to_owned(), file.clone()));
                },
            )
        })
    };
    while let Some(step) = said.recv().await {
        progress(step);
    }
    let outcome = copying.await.context("copying the card");
    // The file on its way ends. The synchronization has the others.
    over.store(true, Ordering::Relaxed);
    let _ = sending.await;
    outcome?
}

/// Whether a file of a card leaves now.
fn leaves(layout: Layout, path: &str, rushes_later: bool) -> bool {
    match layout.class_of(path) {
        Class::Original => !rushes_later,
        Class::Proxy => true,
        // No card holds them.
        Class::Media | Class::Export => false,
    }
}

struct Sender {
    socket: PathBuf,
    project: Project,
    idle: bool,
    rushes_later: bool,
    over: Arc<AtomicBool>,
}

impl Sender {
    async fn run(self, mut files: UnboundedReceiver<(Arc<File>, PathBuf, Copied)>) {
        while let Some((_lock, report, file)) = files.recv().await {
            if self.idle || self.over.load(Ordering::Relaxed) {
                return;
            }
            if !leaves(self.project.layout, &file.path, self.rushes_later) {
                continue;
            }
            match self.publish(&file).await {
                Ok(true) => {
                    let line = Line::Published {
                        path: file.path,
                        at: now(),
                    };
                    let noted = Journal::open(&report).and_then(|mut journal| journal.add(&line));
                    if let Err(error) = noted {
                        tracing::debug!("noting a published file: {error}");
                    }
                }
                Ok(false) => {}
                Err(error) => tracing::debug!("a file of the card leaves later: {error}"),
            }
        }
    }

    /// The same two steps as the synchronization. `false`: it knows better
    /// what to do of this file.
    async fn publish(&self, file: &Copied) -> Result<bool> {
        let request = Request::Register {
            file: PlacedFile {
                project: self.project.name.clone(),
                path: file.path.clone(),
                hash: file.hash,
            },
            size: file.stamp.size,
            replaces: None,
        };
        match ask(&self.socket, &request).await? {
            Response::Registered {
                registration: Registration::InPlace,
            } => {}
            _ => return Ok(false),
        }
        let request = project::Request::Commit {
            project: self.project.id,
            path: file.path.clone(),
            hash: file.hash,
            base: 0,
            timeline: None,
            by_hand: true,
            in_resolve: false,
            on_proxies: None,
        };
        let reply = ask_server(&self.socket, request).await?;
        Ok(matches!(reply, Reply::Committed { path, .. } if path == file.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_proxies_never_wait() {
        let layout = Layout::Numbered;
        let rush = "01_RUSHES/D03/CAM_A/CARD_01/A001.braw";
        let proxy = "01_RUSHES/D03/CAM_A/CARD_01/Proxy/A001.mp4";
        assert!(leaves(layout, rush, false) && leaves(layout, proxy, false));
        assert!(!leaves(layout, rush, true) && leaves(layout, proxy, true));
    }
}
