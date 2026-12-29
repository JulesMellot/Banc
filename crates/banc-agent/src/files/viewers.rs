//! Exports watched straight from this depot, through a link of the server.
//!
//! Each viewer comes as a connection of the server, which names one content
//! and says again and again that the link is still open. The rest is between
//! this machine and the browser: see `banc_viewers`. Each has a thread, so
//! that its encryption never holds what the depot receives, and nothing of it
//! stays once it ends.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Context};
use banc_blobs::transfer::{self, Served, TransferError};
use banc_blobs::Entry;
use banc_proto::control::{read_frame, write_frame};
use banc_proto::diagnostics::item_tag;
use banc_proto::direct;
use banc_proto::viewer::{Answer, Call, Seen, Stay, LEASE};
use banc_viewers::{Content, Error, Network, Pace, Viewer};
use iroh::endpoint::{Connection, SendStream};
use tokio::io::DuplexStream;
use tokio::sync::{oneshot, watch, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

use super::{Files, HANDSHAKE};

/// Watched at once from one depot: about 3 MB of memory each.
const VIEWERS: usize = 8;
/// What they all take together, in bytes per second: the publication of the
/// rushes and the backups go on beside them.
const TOGETHER: u64 = 25 * 1024 * 1024;

pub(super) struct Viewers {
    seats: Arc<Semaphore>,
    pace: Arc<Pace>,
}

impl Default for Viewers {
    fn default() -> Self {
        Self {
            seats: Arc::new(Semaphore::new(VIEWERS)),
            pace: Arc::new(Pace::new(TOGETHER)),
        }
    }
}

const GOOD: u8 = 0;
const GONE: u8 = 1;
const DAMAGED: u8 = 2;

struct Film {
    files: Arc<Files>,
    entry: Entry,
    /// What a read found of the file.
    state: Arc<AtomicU8>,
}

impl Content for Film {
    fn size(&self) -> u64 {
        self.entry.size
    }

    fn read(
        &self,
        chunks: [u64; 2],
        mut out: DuplexStream,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let request = transfer::Request {
            hash: self.entry.hash,
            size: self.entry.size,
            ranges: chunks.to_vec(),
            turn: transfer::Turn::default(),
        };
        Box::pin(async move {
            // The page sees that something is missing, and asks the server.
            match transfer::serve_request(&self.files.store, request, &mut out).await {
                Err(TransferError::LocalCorrupt(_)) => self.state.store(DAMAGED, Ordering::Relaxed),
                Ok(Served::NotFound { .. }) => self.state.store(GONE, Ordering::Relaxed),
                _ => {}
            }
        })
    }
}

/// What the thread of a viewer needs.
struct Show {
    film: Film,
    call: Call,
    discovery: Vec<direct::Host>,
    near: Vec<IpAddr>,
    pace: Arc<Pace>,
    seen: watch::Sender<Seen>,
    _seat: OwnedSemaphorePermit,
}

impl Show {
    /// Until the browser leaves.
    async fn run(self, answer: oneshot::Sender<Answer>) -> Result<(), Error> {
        let network = Network {
            discovery: &self.discovery,
            near: &self.near,
            allows: direct::is_public,
        };
        let (viewer, depot) =
            match Viewer::answer(&self.call.browser, self.call.rate, &network).await {
                Ok(ready) => ready,
                Err(error) => {
                    let _ = answer.send(Answer::Unreachable);
                    return Err(error);
                }
            };
        let _ = answer.send(Answer::Here { depot });
        viewer.serve(&self.film, &self.pace, &self.seen).await
    }
}

impl Files {
    /// One viewer, for as long as the server says so.
    pub(super) async fn show(self: &Arc<Self>, connection: &Connection) -> anyhow::Result<()> {
        ensure!(
            self.depot && connection.remote_id() == self.team.server_info.endpoint_id,
            "only the server shows an export"
        );
        let (mut send, mut recv) = timeout(HANDSHAKE, connection.accept_bi()).await??;
        let call: Call = timeout(HANDSHAKE, read_frame(&mut recv))
            .await??
            .context("no call")?;
        let (hash, size) = (call.hash, call.size);
        let discovery = direct::hosts(&call.discovery)?;
        let entry = self.store.entry(hash)?.filter(|entry| entry.size == size);
        let (film, seat) = match (entry, self.viewers.seats.clone().try_acquire_owned()) {
            (Some(entry), Ok(seat)) => (entry, seat),
            (entry, _) => {
                let answer = entry.map_or(Answer::NotFound, |_| Answer::Busy);
                return refuse(send, &answer).await;
            }
        };

        // The monthly check of the files waits meanwhile.
        let _upload = self.sending.start();
        let state = Arc::new(AtomicU8::new(GOOD));
        let seen = watch::Sender::new(Seen::default());
        let mut progress = seen.subscribe();
        let show = Show {
            film: Film {
                files: self.clone(),
                entry: film,
                state: state.clone(),
            },
            call,
            discovery,
            near: (self.endpoint.addr().ip_addrs())
                .map(std::net::SocketAddr::ip)
                .filter(|ip| matches!(ip, IpAddr::V4(ip) if ip.is_private()))
                .collect(),
            pace: self.viewers.pace.clone(),
            seen,
            _seat: seat,
        };
        // Dropped with this function, whatever ends it: the thread stops.
        let (_stop, stopped) = oneshot::channel::<()>();
        let (answered, answer) = oneshot::channel();
        let (ended, mut end) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        std::thread::Builder::new()
            .name("viewer".to_owned())
            .spawn(move || {
                let result = runtime.block_on(async {
                    tokio::select! {
                        result = show.run(answered) => result,
                        _ = stopped => Ok(()),
                    }
                });
                let _ = ended.send(result);
            })?;
        let answer = answer.await.context("the viewer stopped")?;
        if !matches!(answer, Answer::Here { .. }) {
            return refuse(send, &answer).await;
        }
        write_frame(&mut send, &answer).await?;

        let item = item_tag(hash.as_bytes());
        let sent = AtomicU64::new(0);
        let (kept, mut keeps) = watch::channel(());
        let stays = async {
            // Anything else than one more message in time is an end.
            let lease = Duration::from_secs(LEASE);
            while let Ok(Ok(Some(Stay {}))) = timeout(lease, read_frame(&mut recv)).await {
                kept.send_replace(());
            }
        };
        let tells = async {
            loop {
                let now = *progress.borrow_and_update();
                sent.store(now.sent, Ordering::Relaxed);
                if now.connected && write_frame(&mut send, &now).await.is_err() {
                    return;
                }
                tokio::select! {
                    changed = progress.changed() => if changed.is_err() { return },
                    _ = keeps.changed() => {}
                }
            }
        };
        let result = tokio::select! {
            result = &mut end => result.unwrap_or(Ok(())),
            () = stays => Ok(()),
            () = tells => (&mut end).await.unwrap_or(Ok(())),
        };
        match result {
            Err(error @ (Error::NoPath | Error::Unreachable)) => {
                tracing::debug!(item, "no direct way to a viewer: {error}");
            }
            Err(Error::Gone) | Ok(()) => {
                let sent = sent.load(Ordering::Relaxed);
                tracing::debug!(item, sent, "a viewer left");
            }
            Err(error) => tracing::debug!(item, "showing an export: {error}"),
        }
        match state.load(Ordering::Relaxed) {
            DAMAGED => {
                tracing::error!(name: "file_damaged", item, size, "a file is damaged on this disk");
                self.report_damage(hash).await?;
            }
            GONE => self.withdraw_if_gone(hash).await?,
            _ => {}
        }
        Ok(())
    }
}

/// The connection closes after this: the answer must have arrived before.
async fn refuse(mut send: SendStream, answer: &Answer) -> anyhow::Result<()> {
    write_frame(&mut send, answer).await?;
    send.finish()?;
    let _ = timeout(HANDSHAKE, send.stopped()).await;
    Ok(())
}
