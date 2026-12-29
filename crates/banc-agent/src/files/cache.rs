//! Sends proxies and media to the cache of the server, for the others to
//! have them without this workstation.
//!
//! The server says which files it takes: here they are only offered. After a
//! synchronization, nothing is sent if a depot answers directly, since it
//! takes the files itself. When a person is about to turn the workstation
//! off, everything is offered. One file at a time, at the pace of the other
//! uploads, and nothing while Resolve renders.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Context};
use banc_blobs::transfer::{self, Served, TransferError};
use banc_blobs::Hash;
use banc_proto::cache::{Fill, Offer, Stop, Verdict, ALPN};
use banc_proto::control::{read_frame, write_frame};
use banc_proto::diagnostics::item_tag;
use banc_proto::local::{CacheFill, Request as Local, Response};
use banc_proto::services::{Reply, Request, Source, PAGE};
use iroh::endpoint::Connection;
use serde::Deserialize;
use tokio::time::{sleep, timeout};

use super::uplink::Counter;
use super::{stalled, Files, HANDSHAKE};
use crate::{lock, Mutex};

/// The server may ask a depot for proofs before it answers.
const VERDICT: Duration = Duration::from_secs(120);
/// When the server receives too many files at once.
const RETRY: Duration = Duration::from_secs(5);
const RETRIES: usize = 24;

#[derive(Default)]
pub(super) struct Filler {
    fill: Mutex<Fill>,
    /// Asked by a person who leaves, perhaps while it runs.
    everything: AtomicBool,
}

/// What follows [`Verdict::Accepted`]: a request for the missing ranges, or
/// the end at once.
#[derive(Deserialize)]
#[serde(untagged)]
enum Next {
    Verdict(Verdict),
    Request(transfer::Request),
}

impl Files {
    pub(crate) async fn answer_cache(self: &Arc<Self>, request: Local) -> Response {
        let failed = |message: String| Response::Error {
            code: "server_unreachable".to_owned(),
            message,
        };
        match request {
            Local::FillCache { start } => Response::FillCache {
                fill: self.fill_cache(start),
            },
            Local::HandOver => match self.link.request(Request::HandOver).await {
                Ok(Reply::HandOver { standing }) => Response::HandOver { standing },
                Ok(_) => failed("unexpected answer".to_owned()),
                Err(error) => failed(format!("{error:#}")),
            },
            _ => failed("not a request about the cache".to_owned()),
        }
    }

    fn fill_cache(self: &Arc<Self>, start: Option<CacheFill>) -> Fill {
        let mut fill = lock(&self.filler.fill);
        if self.depot {
            return *fill;
        }
        match start {
            None => return *fill,
            Some(CacheFill::Everything) => self.filler.everything.store(true, Ordering::Relaxed),
            Some(CacheFill::IfNeeded) if fill.running => {}
            Some(CacheFill::IfNeeded) => self.filler.everything.store(false, Ordering::Relaxed),
        }
        if !fill.running {
            *fill = Fill {
                running: true,
                ..Fill::default()
            };
            let files = self.clone();
            tokio::spawn(async move {
                let mut permissions = files.link.permissions.subscribe();
                let stopped = tokio::select! {
                    result = files.fill() => result,
                    _ = permissions.changed() => Err(anyhow::anyhow!("access changed")),
                };
                let stopped = stopped.unwrap_or_else(|error| {
                    // An older server, or no server: the next synchronization
                    // tries again.
                    tracing::debug!("the cache was not reached: {error:#}");
                    Some(Stop::Unreachable)
                });
                let mut fill = lock(&files.filler.fill);
                fill.running = false;
                fill.stopped = stopped;
                if fill.sent.files > 0 || matches!(stopped, Some(Stop::Full)) {
                    tracing::info!(name: "cache_stopped", number = fill.sent.files, size = fill.sent.bytes, ?stopped, "files sent to the cache of the server");
                }
            });
        }
        *fill
    }

    /// `None`: nothing is left to offer.
    async fn fill(&self) -> anyhow::Result<Option<Stop>> {
        let mut after = 0;
        let mut stopped = None;
        let mut connection = None;
        loop {
            let Reply::ToCache {
                open,
                files,
                next,
                depots,
            } = self.link.request(Request::ToCache { after }).await?
            else {
                anyhow::bail!("unexpected answer");
            };
            if !open {
                return Ok(Some(Stop::Off));
            }
            ensure!(files.len() <= PAGE, "oversized page");
            for (_, hash, size) in files {
                let open = match &connection {
                    Some(open) => open,
                    // Only once there is something to send.
                    None => {
                        if !self.filler.everything.load(Ordering::Relaxed)
                            && self.any_direct(&depots).await
                        {
                            return Ok(Some(Stop::DepotReachable));
                        }
                        connection.insert(self.call_cache().await?)
                    }
                };
                match self.offer(open, hash, size).await? {
                    None => {}
                    // A smaller one may still fit.
                    Some(Stop::Full) => stopped = Some(Stop::Full),
                    Some(stop) => return Ok(Some(stop)),
                }
            }
            match next {
                Some(next) if next > after => after = next,
                _ => return Ok(stopped),
            }
        }
    }

    async fn any_direct(&self, depots: &[Source]) -> bool {
        for depot in depots {
            if self.call_directly(depot).await.is_some() {
                return true;
            }
        }
        false
    }

    async fn call_cache(&self) -> anyhow::Result<Connection> {
        let server = self.server.clone();
        Ok(timeout(HANDSHAKE, self.endpoint.connect(server, ALPN)).await??)
    }

    /// Offers one file, again while the server is busy. `Some`: why to stop.
    async fn offer(
        &self,
        connection: &Connection,
        hash: Hash,
        size: u64,
    ) -> anyhow::Result<Option<Stop>> {
        for _ in 0..RETRIES {
            if self.uplink.is_busy() {
                return Ok(Some(Stop::Rendering));
            }
            let sent = tokio::select! {
                sent = self.offer_once(connection, hash, size) => sent,
                () = stalled_upload(connection) => Err(anyhow::anyhow!("stalled")),
            };
            match sent {
                Ok(Verdict::Busy) => sleep(RETRY).await,
                Ok(Verdict::Full) => return Ok(Some(Stop::Full)),
                Ok(Verdict::Off) => return Ok(Some(Stop::Off)),
                // Sent, or not one it takes.
                Ok(_) => return Ok(None),
                Err(_) if self.uplink.is_busy() => return Ok(Some(Stop::Rendering)),
                Err(error) => return Err(error),
            }
        }
        Ok(Some(Stop::Busy))
    }

    async fn offer_once(
        &self,
        connection: &Connection,
        hash: Hash,
        size: u64,
    ) -> anyhow::Result<Verdict> {
        let (mut send, mut recv) = timeout(HANDSHAKE, connection.open_bi()).await??;
        write_frame(&mut send, &Offer { hash, size }).await?;
        let verdict = timeout(VERDICT, read_frame::<_, Verdict>(&mut recv))
            .await??
            .context("no verdict")?;
        if verdict != Verdict::Accepted {
            return Ok(verdict);
        }
        let item = item_tag(hash.as_bytes());
        let next = timeout(HANDSHAKE, read_frame::<_, Next>(&mut recv)).await??;
        let request = match next.context("no request")? {
            Next::Verdict(verdict) => return Ok(verdict),
            Next::Request(request) => request,
        };
        ensure!(
            request.hash == hash && request.size == size,
            "another file was asked"
        );
        tracing::debug!(name: "upload_started", item, size, "sending a file to the cache");
        let counter = Arc::new(Counter::default());
        let result = {
            let _upload = self.sending.start();
            let turn = transfer::Turn {
                first: true,
                depot: false,
            };
            let mut paced = self
                .uplink
                .paced(connection, counter, (false, turn), &mut send);
            transfer::serve_request(&self.store, request, &mut paced).await
        };
        if matches!(
            result,
            Err(TransferError::LocalCorrupt(_)) | Ok(Served::NotFound { .. })
        ) {
            self.withdraw_if_gone(hash).await?;
            // The others are offered all the same.
            return Ok(Verdict::Unknown);
        }
        result?;
        let verdict = timeout(HANDSHAKE, read_frame::<_, Verdict>(&mut recv))
            .await??
            .context("the server did not confirm")?;
        if verdict == Verdict::Stored {
            lock(&self.filler.fill).sent.add(size);
        }
        Ok(verdict)
    }
}

/// The wait for a verdict has its own limit.
async fn stalled_upload(connection: &Connection) {
    sleep(VERDICT).await;
    stalled(connection, false).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_for_ranges_is_told_from_a_verdict() {
        let request = transfer::Request {
            hash: Hash::of(b"a"),
            size: 1,
            ranges: vec![0, 1],
            turn: transfer::Turn::default(),
        };
        let json = serde_json::to_vec(&request).unwrap();
        assert!(matches!(
            serde_json::from_slice(&json).unwrap(),
            Next::Request(found) if found == request
        ));
        let json = serde_json::to_vec(&Verdict::Stored).unwrap();
        assert!(matches!(
            serde_json::from_slice(&json).unwrap(),
            Next::Verdict(Verdict::Stored)
        ));
    }
}
