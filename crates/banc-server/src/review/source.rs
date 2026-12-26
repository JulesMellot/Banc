//! Verified parts of a file, asked from a depot.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use banc_blobs::transfer::{self, Reading, TransferError};
use banc_blobs::Hash;
use banc_proto::keys::PublicKey;
use iroh::endpoint::{Connection, RecvStream};
use tokio::sync::Mutex;
use tokio::time::timeout;

use super::movie::ReadAt;
use crate::cache::table;
use crate::depots::ANSWER;
use crate::state::AppState;

/// Connections to one depot. It serves eight at a time, to the whole team, and
/// sixteen requests on each.
pub const LINES: usize = 3;
/// Between two groups of 16 KiB.
pub const SILENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    /// No depot holds this file.
    Missing,
    /// Those that do are not connected, or do not answer.
    Offline,
    Busy,
    /// The link was cut or has ended.
    Gone,
}

/// Open connections, kept between two parts. A depot closes one that asks
/// nothing for a while.
#[derive(Default)]
pub struct Lines([Mutex<HashMap<PublicKey, Connection>>; LINES]);

impl Lines {
    async fn get(&self, state: &AppState, depot: PublicKey, line: usize) -> Option<Connection> {
        let mut open = self.0[line % LINES].lock().await;
        if let Some(connection) = open.get(&depot) {
            if connection.close_reason().is_none() {
                return Some(connection.clone());
            }
        }
        open.remove(&depot);
        let connection = state.depots.call(state, depot, transfer::ALPN).await?;
        open.insert(depot, connection.clone());
        Some(connection)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Content {
    pub blob: i64,
    pub hash: Hash,
    pub size: u64,
}

/// Whether a depot could give this file now.
pub fn available(state: &AppState, blob: i64) -> crate::store::Result<Result<(), Failed>> {
    let depots = table::depots(&state.db(), blob)?;
    if depots.is_empty() {
        return Ok(Err(Failed::Missing));
    }
    let connected = depots
        .iter()
        .filter_map(|key| PublicKey::from_bytes(key).ok())
        .any(|key| state.connections.is_connected(&key));
    Ok(if connected {
        Ok(())
    } else {
        Err(Failed::Offline)
    })
}

/// Starts to read a part, from the first depot that gives it.
pub async fn begin(
    state: &AppState,
    content: Content,
    bytes: Range<u64>,
    line: usize,
) -> Result<Reading<RecvStream>, Failed> {
    let depots = table::depots(&state.db(), content.blob).map_err(|error| {
        tracing::warn!("looking for a depot: {error}");
        Failed::Offline
    })?;
    let mut failed = Failed::Missing;
    for depot in depots.iter().filter_map(|k| PublicKey::from_bytes(k).ok()) {
        // The second time is for a connection that the depot had just closed.
        for _ in 0..2 {
            let Some(connection) = state.review.lines.get(state, depot, line).await else {
                failed = Failed::Offline;
                break;
            };
            let asked = timeout(ANSWER, async {
                let (mut send, recv) = connection
                    .open_bi()
                    .await
                    .map_err(|error| TransferError::Io(error.into()))?;
                let Content { hash, size, .. } = content;
                Reading::begin(hash, size, bytes.clone(), &mut send, recv).await
            });
            match asked.await {
                Ok(Ok(reading)) => return Ok(reading),
                Ok(Err(TransferError::NotFound)) => break,
                Ok(Err(error)) => {
                    tracing::debug!("asking the depot for a part: {error}");
                    failed = Failed::Busy;
                }
                Err(_) => {
                    tracing::debug!("the depot does not answer about a part");
                    failed = Failed::Offline;
                    break;
                }
            }
        }
    }
    Err(failed)
}

/// A file of the depot, for the few parts that say what it is.
pub struct AtDepot<'a> {
    pub state: &'a AppState,
    pub content: Content,
}

impl ReadAt for AtDepot<'_> {
    type Error = Failed;

    fn size(&self) -> u64 {
        self.content.size
    }

    async fn read(&self, range: Range<u64>) -> Result<Vec<u8>, Failed> {
        let mut reading = begin(self.state, self.content, range.clone(), 0).await?;
        let mut all = Vec::new();
        loop {
            match timeout(SILENCE, reading.next()).await {
                Ok(Ok(Some((offset, group)))) => {
                    all.extend_from_slice(within(&range, offset, &group))
                }
                Ok(Ok(None)) => break,
                Ok(Err(_)) | Err(_) => return Err(Failed::Offline),
            }
        }
        if all.len() as u64 == range.end - range.start {
            Ok(all)
        } else {
            Err(Failed::Offline)
        }
    }
}

/// The part of a group that was asked for.
pub fn within<'a>(range: &Range<u64>, offset: u64, group: &'a [u8]) -> &'a [u8] {
    let length = group.len() as u64;
    let start = range.start.saturating_sub(offset).min(length);
    let end = range.end.saturating_sub(offset).min(length);
    // Both at most the length of the group.
    &group[start as usize..end.max(start) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_asked_is_kept() {
        let group: Vec<u8> = (0..100).collect();
        for (range, kept) in [
            (0..1000, 0..100),
            (250..260, 50..60),
            (150..250, 0..50),
            (299..900, 99..100),
            (0..200, 0..0),
            (300..400, 100..100),
        ] {
            assert_eq!(within(&range, 200, &group), &group[kept], "{range:?}");
        }
    }
}
