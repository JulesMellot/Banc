//! Files outside the volume. Their paths belong to the unprivileged caller:
//! only verified bytes cross the socket, and the service never opens them.
//! For the files of the volume, see `in_place`.

use std::path::Path;
use std::sync::Arc;

use anyhow::{ensure, Context};
use banc_blobs::{transfer, Entry, Hash, Store};
use banc_platform::local::{self, ServerStream};
use banc_proto::control::{read_frame, write_frame};
use banc_proto::local::Request;
use banc_proto::services::MAX_SIZE;
use serde::{Deserialize, Serialize};

use super::Files;

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Response {
    Ranges(transfer::Request),
    Ready {
        size: u64,
    },
    Failed {
        error: String,
        /// See [`SourceBusy`].
        #[serde(default)]
        busy: bool,
    },
}

/// Nobody sent the file, but a workstation that has it would, were it not
/// rendering. To ask again later: nothing is lost, and nothing failed.
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("the workstation that has this file is rendering")]
pub(crate) struct SourceBusy;

pub(crate) async fn local_request(
    files: Option<Arc<Files>>,
    request: Request,
    mut stream: ServerStream,
) -> anyhow::Result<()> {
    let work = async {
        let files = files.context("not enrolled or file service unavailable")?;
        ensure!(
            files.link.server.borrow().is_some(),
            "team services offline"
        );
        match request {
            Request::Publish { hash, size } => {
                ensure!(size <= MAX_SIZE, "file too large");
                let _slot = files.transfers.of(false).try_acquire().context("busy")?;
                let (mut recv, mut send) = tokio::io::split(&mut stream);
                let entry =
                    transfer::receive_upload(&files.store, hash, size, &mut send, &mut recv)
                        .await?;
                files.announce(entry.hash, entry.size).await?;
                drop(_slot);
                Ok((files, entry, false))
            }
            Request::Fetch { hash, first } => {
                let entry = files.obtain(hash, first).await?;
                Ok((files, entry, true))
            }
            _ => anyhow::bail!("invalid file request"),
        }
    };
    let (files, entry, fetch) = match work.await {
        Ok(result) => result,
        Err(error) => {
            let busy = error.is::<SourceBusy>();
            if !busy {
                tracing::warn!(name: "local_transfer_failed", "local file transfer: {error:#}");
            }
            write_frame(
                &mut stream,
                &Response::Failed {
                    error: error.to_string(),
                    busy,
                },
            )
            .await?;
            return Ok(());
        }
    };
    write_frame(&mut stream, &Response::Ready { size: entry.size }).await?;
    if fetch && entry.size > 0 {
        let ranges = read_frame::<_, transfer::Request>(&mut stream)
            .await?
            .context("no ranges")?;
        ensure!(
            ranges.hash == entry.hash && ranges.size == entry.size,
            "wrong local file"
        );
        let sent = transfer::serve_request(&files.store, ranges, &mut stream).await;
        if matches!(
            sent,
            Err(transfer::TransferError::LocalCorrupt(_)) | Ok(transfer::Served::NotFound { .. })
        ) {
            files.withdraw_if_gone(entry.hash).await?;
        }
        sent?;
    }
    Ok(())
}

async fn response(stream: &mut local::ClientStream) -> anyhow::Result<Response> {
    match read_frame(stream).await?.context("agent disconnected")? {
        Response::Failed { busy: true, .. } => Err(SourceBusy.into()),
        Response::Failed { error, .. } => anyhow::bail!("{error}"),
        reply => Ok(reply),
    }
}

/// Import exactly this file and wait for catalog acknowledgement.
pub async fn publish(socket: &Path, source: &Path) -> anyhow::Result<Hash> {
    ensure!(source.is_file(), "expected a regular file");
    let temp = tempfile::tempdir()?;
    let store = Store::open(temp.path())?;
    let entry = store.import(source).await?;
    send(socket, &store, &entry).await?;
    Ok(entry.hash)
}

/// Hands an imported file to the agent, which announces it to the team.
pub(crate) async fn send(socket: &Path, store: &Store, entry: &Entry) -> anyhow::Result<()> {
    let (hash, size) = (entry.hash, entry.size);
    let mut stream = local::connect(socket).await?;
    write_frame(&mut stream, &Request::Publish { hash, size }).await?;
    let mut reply = response(&mut stream).await?;
    if let Response::Ranges(request) = reply {
        ensure!(
            request.hash == hash && request.size == size,
            "wrong file requested"
        );
        transfer::serve_request(store, request, &mut stream).await?;
        reply = response(&mut stream).await?;
    }
    ensure!(
        matches!(reply, Response::Ready { size: ready } if ready == size),
        "publication not acknowledged"
    );
    Ok(())
}

/// Materialize under a new name only after verification, on the same disk.
pub async fn fetch(socket: &Path, hash: Hash, destination: &Path) -> anyhow::Result<()> {
    ensure!(!destination.try_exists()?, "destination exists");
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::tempdir_in(parent)?;
    let store = Store::open(temp.path())?;
    let entry = receive(socket, &store, hash, false).await?;
    std::fs::hard_link(entry.path, destination)
        .context("creating destination without overwriting")?;
    Ok(())
}

/// Asks the agent for a file, wherever it is, and verifies it into `store`.
/// `first`: before the files that nobody waits for.
pub(crate) async fn receive(
    socket: &Path,
    store: &Store,
    hash: Hash,
    first: bool,
) -> anyhow::Result<Entry> {
    let mut stream = local::connect(socket).await?;
    write_frame(&mut stream, &Request::Fetch { hash, first }).await?;
    let Response::Ready { size } = response(&mut stream).await? else {
        anyhow::bail!("size expected")
    };
    ensure!(size <= MAX_SIZE, "invalid file size");
    let (mut recv, mut send) = tokio::io::split(stream);
    Ok(transfer::download(store, hash, size, &mut send, &mut recv).await?)
}

/// Has the service hold a content, from another machine if needed, and
/// announce it. Its bytes stay there.
pub(crate) async fn hold(socket: &Path, hash: Hash) -> anyhow::Result<()> {
    let mut stream = local::connect(socket).await?;
    let request = Request::Fetch { hash, first: true };
    write_frame(&mut stream, &request).await?;
    let reply = response(&mut stream).await?;
    ensure!(matches!(reply, Response::Ready { .. }), "size expected");
    Ok(())
}
