//! Files coming into the cache, and going out of it, over iroh.
//!
//! The handshake proves the key of the machine. Everything is streamed: a
//! file is never in memory, nor its outboard.

use std::collections::HashSet;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{ready, Context, Poll};
use std::time::Duration;

use banc_blobs::transfer::{self, Served, TransferError};
use banc_proto::cache::{Offer, Verdict};
use banc_proto::control::{close, read_frame, write_frame};
use banc_proto::diagnostics::item_tag;
use banc_proto::machine::MachineRole;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::io::AsyncWrite;
use tokio::time::timeout;

use super::{table, Cache};
use crate::state::AppState;
use crate::store::{self, MachineRow};
use crate::traffic::{self, Month};

/// A machine that asks for nothing during this time is disconnected, and so
/// is one whose transfer stands still.
const IDLE: Duration = Duration::from_secs(60);
const HANDSHAKE: Duration = Duration::from_secs(15);

/// Receives the files the workstations offer.
#[derive(Clone)]
pub struct OffersProtocol(Arc<AppState>);

/// Gives them to the machines, like any source.
#[derive(Clone)]
pub struct SourceProtocol(Arc<AppState>);

impl OffersProtocol {
    pub fn new(state: Arc<AppState>) -> Self {
        Self(state)
    }
}

impl SourceProtocol {
    pub fn new(state: Arc<AppState>) -> Self {
        Self(state)
    }
}

impl std::fmt::Debug for OffersProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OffersProtocol")
    }
}

impl std::fmt::Debug for SourceProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SourceProtocol")
    }
}

impl ProtocolHandler for OffersProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let (state, connection) = (&self.0, &connection);
        guarded(state, connection, |cache, machine| async move {
            while let Some((mut send, mut recv)) = next_stream(connection).await {
                let received = receive(state, cache, &machine, &mut send, &mut recv);
                let error = tokio::select! {
                    result = received => result.err(),
                    () = stalled(connection, true) => Some(anyhow::anyhow!("stalled")),
                };
                if let Some(error) = error {
                    tracing::warn!(name: "cache_failed", machine = machine.id, fault = "network", "receiving a file for the cache: {error:#}");
                    return;
                }
                let _ = send.finish();
                let _ = timeout(HANDSHAKE, send.stopped()).await;
            }
        })
        .await;
        Ok(())
    }
}

impl ProtocolHandler for SourceProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let (state, connection) = (&self.0, &connection);
        guarded(state, connection, |cache, machine| async move {
            // One request per file and connection counts: a file asked in
            // several pieces is wanted once.
            let mut asked = HashSet::new();
            while let Some((mut send, mut recv)) = next_stream(connection).await {
                let served = serve(state, cache, &machine, &mut asked, &mut send, &mut recv);
                let error = tokio::select! {
                    result = served => result.err(),
                    () = stalled(connection, false) => return,
                };
                if let Some(error) = error {
                    // The receiver may need no more of this.
                    tracing::debug!(
                        machine = machine.id,
                        "serving a file of the cache: {error:#}"
                    );
                    let _ = send.reset(0u32.into());
                    continue;
                }
                let _ = timeout(HANDSHAKE, send.stopped()).await;
            }
        })
        .await;
        Ok(())
    }
}

async fn next_stream(connection: &Connection) -> Option<(SendStream, RecvStream)> {
    timeout(IDLE, connection.accept_bi()).await.ok()?.ok()
}

/// Runs `work` for a machine of the team, until it is revoked.
async fn guarded<'a, F: Future<Output = ()>>(
    state: &'a AppState,
    connection: &Connection,
    work: impl FnOnce(&'a Cache, MachineRow) -> F,
) {
    let mut permissions = state.connections.permissions();
    let known = || store::active_machine(&state.db(), &connection.remote_id());
    let (Some(cache), Ok(Some(machine))) = (&state.cache, known()) else {
        connection.close(close::UNKNOWN_MACHINE.into(), b"unknown machine");
        return;
    };
    let revoked = async {
        while permissions.changed().await.is_ok() {
            if !matches!(known(), Ok(Some(_))) {
                return;
            }
        }
    };
    tokio::select! {
        () = work(cache, machine) => {}
        () = revoked => connection.close(close::REVOKED.into(), b"machine revoked"),
    }
}

/// One offer: refused before a byte of the file, or received.
async fn receive(
    state: &AppState,
    cache: &Cache,
    machine: &MachineRow,
    send: &mut SendStream,
    recv: &mut RecvStream,
) -> anyhow::Result<()> {
    let Some(offer) = timeout(HANDSHAKE, read_frame::<_, Offer>(recv)).await?? else {
        return Ok(());
    };
    let item = item_tag(offer.hash.as_bytes());
    let Ok(_slot) = cache.receptions.try_acquire() else {
        return Ok(write_frame(send, &Verdict::Busy).await?);
    };
    let reception = match cache.admit(state, machine, &offer).await? {
        Ok(reception) => reception,
        Err(verdict) => {
            if verdict == Verdict::Full {
                tracing::warn!(name: "cache_refused", machine = machine.id, item, size = offer.size, fault = "space", "no room in the cache: the depot has to take files first");
            }
            return Ok(write_frame(send, &verdict).await?);
        }
    };
    write_frame(send, &Verdict::Accepted).await?;
    let received = transfer::receive_upload(&cache.store, offer.hash, offer.size, send, recv).await;
    let blob = reception.blob;
    table::progressed(&state.db(), blob, received.is_ok(), state.now())?;
    received?;
    tracing::info!(name: "cache_stored", machine = machine.id, item, size = offer.size, "a file waits for the depot in the cache");
    // The depot looks for its files again.
    state.connections.catalog.send_replace(());
    Ok(write_frame(send, &Verdict::Stored).await?)
}

async fn serve(
    state: &AppState,
    cache: &Cache,
    machine: &MachineRow,
    asked: &mut HashSet<i64>,
    send: &mut SendStream,
    recv: &mut RecvStream,
) -> anyhow::Result<()> {
    let Some(request) = timeout(HANDSHAKE, read_frame::<_, transfer::Request>(recv)).await?? else {
        return Ok(());
    };
    let Ok(_slot) = cache.served.try_acquire() else {
        return Ok(transfer::refuse_for_now(send).await?);
    };
    let hash = request.hash;
    let found = table::find(&state.db(), &hash)?;
    let Some((blob, _)) = found.filter(|(_, size)| *size == request.size) else {
        write_frame(send, &transfer::Answer::NotFound).await?;
        send.finish()?;
        return Ok(());
    };
    if machine.role != MachineRole::Depot && asked.insert(blob) {
        table::requested(&state.db(), blob, state.now())?;
    }
    let mut counted = Counted {
        state,
        hash,
        bytes: 0,
        send,
    };
    let result = transfer::serve_request(&cache.store, request, &mut counted).await;
    drop(counted);
    if matches!(
        result,
        Err(TransferError::LocalCorrupt(_)) | Ok(Served::NotFound { .. })
    ) {
        cache.discard(state, hash, blob);
    }
    result?;
    Ok(())
}

/// Counts what leaves, however the request ends.
struct Counted<'a> {
    state: &'a AppState,
    hash: banc_blobs::Hash,
    bytes: u64,
    send: &'a mut SendStream,
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        let sent = Month {
            cached: self.bytes,
            ..Month::default()
        };
        let counted = traffic::add(&self.state.db(), &self.hash, sent, self.state.now());
        if let Err(error) = counted {
            tracing::error!(name: "database_failed", "counting what the cache sent: {error}");
        }
    }
}

impl AsyncWrite for Counted<'_> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let written = ready!(AsyncWrite::poll_write(Pin::new(&mut *this.send), cx, bytes))?;
        this.bytes += written as u64;
        Poll::Ready(Ok(written))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_flush(Pin::new(&mut *self.get_mut().send), cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_shutdown(Pin::new(&mut *self.get_mut().send), cx)
    }
}

/// A large file may take hours. Only a transfer that stands still ends.
async fn stalled(connection: &Connection, receiving: bool) {
    let progress = || {
        let stats = connection.stats();
        if receiving {
            stats.frame_rx.stream
        } else {
            stats.frame_tx.stream
        }
    };
    let mut previous = progress();
    loop {
        tokio::time::sleep(IDLE).await;
        let current = progress();
        if current == previous {
            return;
        }
        previous = current;
    }
}
