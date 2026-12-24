//! The package store, and its delivery to the agents.
//!
//! A file is kept under its BLAKE3 hash in `data_dir/packages`. An agent only
//! gets the latest manifest and the files it lists: everything it receives is
//! checked on the workstation against the admin's signature.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use banc_proto::control;
use banc_proto::keys::PublicKey;
use banc_proto::manifest::{Manifest, PackageBuild};
use banc_proto::packages::{Answer, Request};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::Semaphore;

use crate::state::AppState;
use crate::store;

/// Files sent at the same time: a small VPS has to keep answering.
const MAX_SENDING: usize = 4;
/// The installers of Resolve, several GB each, on top of these: they never
/// hold back the packages.
const MAX_INSTALLERS: usize = 2;
/// An agent that asks for nothing during this time is disconnected.
const IDLE: Duration = Duration::from_secs(60);
const CHUNK: usize = 64 * 1024;

/// Where the content of a file is kept. `None` for anything but a hash.
pub fn file_path(dir: &Path, blake3: &str) -> Option<PathBuf> {
    let valid = blake3.len() == 64
        && blake3
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    valid.then(|| dir.join(blake3))
}

/// Whether the store has this file.
pub(crate) fn is_stored(dir: &Path, blake3: &str) -> bool {
    file_path(dir, blake3).is_some_and(|path| path.is_file())
}

/// Whether a manifest lists this file, and if so, as an installer of Resolve
/// only.
fn listed(manifest: &Manifest, blake3: &str) -> Option<Lane> {
    let is_it = |build: &PackageBuild| build.file.as_ref().is_some_and(|f| f.blake3 == blake3);
    let mut packages = manifest.packages.iter().flat_map(|p| &p.builds);
    let mut installers = manifest.resolves().flat_map(|r| &r.builds);
    if packages.any(is_it) {
        Some(Lane::Packages)
    } else {
        installers.any(is_it).then_some(Lane::Installers)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Packages,
    Installers,
}

#[derive(Clone)]
pub struct PackagesProtocol {
    state: Arc<AppState>,
    sending: Arc<Semaphore>,
    installers: Arc<Semaphore>,
}

impl PackagesProtocol {
    pub fn new(state: Arc<AppState>) -> Self {
        Self {
            state,
            sending: Arc::new(Semaphore::new(MAX_SENDING)),
            installers: Arc::new(Semaphore::new(MAX_INSTALLERS)),
        }
    }

    /// The file `blake3`, if the latest manifest lists it.
    fn deliverable(&self, blake3: &str) -> anyhow::Result<Option<(PathBuf, Lane)>> {
        let Some(latest) = store::latest_manifest(&self.state.db())? else {
            return Ok(None);
        };
        let manifest: Manifest = serde_json::from_str(&latest.signed.payload)?;
        let path = file_path(&self.state.packages_dir, blake3);
        Ok(path.zip(listed(&manifest, blake3)))
    }

    async fn answer(
        &self,
        machine: &PublicKey,
        send: &mut SendStream,
        recv: &mut RecvStream,
    ) -> anyhow::Result<()> {
        let Some(request) = control::read_frame::<_, Request>(recv).await? else {
            return Ok(());
        };
        match request {
            Request::Manifest => {
                let latest = store::latest_manifest(&self.state.db())?;
                let Some(latest) = latest else {
                    control::write_frame(send, &Answer::NotFound).await?;
                    return Ok(());
                };
                let body = serde_json::to_vec(&latest.signed)?;
                let size = body.len() as u64;
                control::write_frame(send, &Answer::Found { size }).await?;
                send.write_all(&body).await?;
            }
            Request::File { blake3, from } => {
                let opened = match self.deliverable(&blake3)? {
                    Some((path, lane)) => tokio::fs::File::open(path).await.ok().zip(Some(lane)),
                    None => None,
                };
                let Some((mut file, lane)) = opened else {
                    control::write_frame(send, &Answer::NotFound).await?;
                    return Ok(());
                };
                let turns = match lane {
                    Lane::Packages => &self.sending,
                    Lane::Installers => &self.installers,
                };
                let _turn = turns.acquire().await?;
                let size = file.metadata().await?.len().saturating_sub(from);
                file.seek(std::io::SeekFrom::Start(from)).await?;
                control::write_frame(send, &Answer::Found { size }).await?;
                let mut buffer = vec![0; CHUNK];
                loop {
                    let read = file.read(&mut buffer).await?;
                    if read == 0 {
                        break;
                    }
                    send.write_all(&buffer[..read]).await?;
                }
            }
            Request::Switchover => {
                let machine = store::active_machine(&self.state.db(), machine)?;
                let notice = machine
                    .map(|machine| crate::switchover::notice(&self.state, &machine))
                    .transpose()?
                    .flatten();
                let Some(notice) = notice else {
                    control::write_frame(send, &Answer::NotFound).await?;
                    return Ok(());
                };
                let body = serde_json::to_vec(&notice)?;
                let size = body.len() as u64;
                control::write_frame(send, &Answer::Found { size }).await?;
                send.write_all(&body).await?;
            }
            Request::Backup { hash, from } => {
                let _turn = self.sending.acquire().await?;
                crate::backup::deliver(&self.state, machine, hash, from, send).await?;
            }
        }
        send.finish()?;
        Ok(())
    }

    async fn serve(&self, connection: &Connection) {
        loop {
            let stream = tokio::time::timeout(IDLE, connection.accept_bi()).await;
            let Ok(Ok((mut send, mut recv))) = stream else {
                return;
            };
            if let Err(error) = self
                .answer(&connection.remote_id(), &mut send, &mut recv)
                .await
            {
                tracing::info!(name: "package_delivery_failed", "package delivery: {error:#}");
                return;
            }
        }
    }
}

impl std::fmt::Debug for PackagesProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PackagesProtocol")
    }
}

impl ProtocolHandler for PackagesProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let key = connection.remote_id();
        let known = store::active_machine(&self.state.db(), &key);
        if matches!(known, Ok(Some(_))) {
            self.serve(&connection).await;
        } else {
            tracing::info!(name: "package_delivery_refused", key = %key.fmt_short(), "package delivery refused: unknown machine");
            connection.close(control::close::UNKNOWN_MACHINE.into(), b"unknown machine");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_hash_is_a_path() {
        let dir = Path::new("/store");
        assert!(file_path(dir, &"ab".repeat(32)).is_some());
        for bad in ["", "../../etc/passwd", &"AB".repeat(32), &"ab".repeat(33)] {
            assert_eq!(file_path(dir, bad), None, "{bad}");
        }
    }
}
