//! The files the VPS keeps until the depot has them.
//!
//! Off without a quota. A fallback, never a copy: nothing that counts copies
//! or asks for proofs knows this module. What may enter is decided here, from
//! the paths of the projects ([`table`]). What may leave is decided by
//! [`rules`], and a depot then has to prove that it holds the file.
//!
//! The database and the folder agree after a crash at any step:
//!
//! - a file enters: its row is written before its first byte, and marked
//!   complete after the last one is verified and in place;
//! - a file leaves: the store stops knowing it, then its row goes, then its
//!   content;
//! - at the start, a row without its file goes, and so does a file without
//!   its row.

mod protocol;
pub mod rules;
pub mod table;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use banc_blobs::transfer::{self, TransferError};
use banc_blobs::{Hash, Store, StoreError};
use banc_proto::cache::{HandOver, Offer, Verdict};
use banc_proto::diagnostics::item_tag;
use banc_proto::keys::PublicKey;
use banc_proto::machine::MachineRole;
use banc_proto::services::{Reply, Source};
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr, RelayUrl};
use rusqlite::Connection as Db;
use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::config::Config;
use crate::state::AppState;
use crate::store::{MachineRow, Result};
use crate::traffic::{self, Month};

pub use protocol::{OffersProtocol, SourceProtocol};
use rules::{footprint, next_to_leave, shortfall, Space};
use table::Row;

/// Files received at once, and sent at once: a small VPS has to keep
/// answering.
const RECEIVED: usize = 4;
const SERVED: usize = 8;
/// A reception nobody resumes is dropped after this many seconds. The
/// workstation still has the file.
const FORGOTTEN: i64 = 24 * 3600;
/// Between two looks at what may leave.
const SWEEP: Duration = Duration::from_secs(3600);
/// For a depot to answer, then for each proof.
const DEPOT: Duration = Duration::from_secs(10);
const DAY: i64 = 24 * 3600;

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("the folder of the cache: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Database(#[from] crate::store::StoreError),
}

pub struct Cache {
    dir: PathBuf,
    store: Store,
    /// 0 once the admin took the quota away: nothing enters, and what is
    /// there leaves as the depot confirms it.
    quota: u64,
    expire: i64,
    /// Set once the server listens.
    network: OnceLock<Network>,
    /// Held while the space is counted, and files make room for another.
    space: tokio::sync::Mutex<()>,
    receiving: Mutex<HashSet<Hash>>,
    receptions: Semaphore,
    served: Semaphore,
}

/// To ask the depots for their proofs.
struct Network {
    endpoint: Endpoint,
    /// The server's own relay, for a depot no other way leads to.
    relay: Option<RelayUrl>,
}

/// A depot just proved that it holds this file. Made by [`Cache::prove`]
/// alone, and needed to delete one for good.
struct Proof {
    blob: i64,
}

/// The connections of one round of proofs. `None`: this depot does not
/// answer, and is not called again for the next file.
type Depots = HashMap<PublicKey, Option<Connection>>;

/// A file on its way here, until dropped.
struct Reception<'a> {
    cache: &'a Cache,
    hash: Hash,
    blob: i64,
}

impl Drop for Reception<'_> {
    fn drop(&mut self) {
        self.cache.receiving().remove(&self.hash);
    }
}

/// What the admin sees.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// In bytes. 0: no cache.
    pub quota: u64,
    pub used: u64,
    pub files: u64,
    /// Those that no depot has yet.
    pub waiting: u64,
    /// Received by the machines this month.
    pub month: Month,
    /// What the VPS sent for it.
    pub outbound: u64,
}

pub fn summary(state: &AppState) -> Result<Summary> {
    let db = state.db();
    let rows = table::rows(&db)?;
    let month = traffic::total(&db, traffic::month(&db, state.now())?)?;
    Ok(Summary {
        quota: state.cache.as_ref().map_or(0, |cache| cache.quota),
        used: used(&rows),
        files: rows.len() as u64,
        waiting: rows.iter().filter(|row| !row.kept.at_depot).count() as u64,
        outbound: month.outbound(),
        month,
    })
}

/// Whether the cache can give this file.
pub fn has(state: &AppState, db: &Db, hash: &Hash) -> Result<bool> {
    Ok(state.cache.is_some() && table::find(db, hash)?.is_some())
}

/// Whether the server may ask a depot for a proof of this file: the depot
/// checks everyone who asks it for something.
pub fn asks_itself(state: &AppState, peer: &PublicKey) -> bool {
    state.cache.is_some() && *peer == state.server_info().endpoint_id
}

fn used(rows: &[Row]) -> u64 {
    rows.iter()
        .fold(0, |sum, row| sum.saturating_add(row.kept.bytes))
}

/// See [`banc_proto::services::Request::ToCache`].
pub fn to_cache(state: &AppState, db: &Db, machine: &MachineRow, after: i64) -> Result<Reply> {
    if !is_open(state) || machine.role == MachineRole::Depot {
        return Ok(Reply::ToCache {
            open: false,
            files: Vec::new(),
            next: None,
            depots: Vec::new(),
        });
    }
    let page = table::to_cache(db, machine.id, after)?;
    let depots = connected_depots(state, db)?;
    Ok(Reply::ToCache {
        open: true,
        files: page.files,
        next: page.next,
        depots,
    })
}

/// See [`banc_proto::services::Request::HandOver`].
pub fn hand_over(state: &AppState, db: &Db, machine: &MachineRow) -> Result<Reply> {
    let mut standing = HandOver {
        cache: is_open(state),
        depot: !connected_depots(state, db)?.is_empty(),
        ..HandOver::default()
    };
    table::hand_over(db, machine.id, &mut standing)?;
    Ok(Reply::HandOver { standing })
}

fn is_open(state: &AppState) -> bool {
    state.cache.as_ref().is_some_and(|cache| cache.quota > 0)
}

fn connected_depots(state: &AppState, db: &Db) -> Result<Vec<Source>> {
    let mut query =
        db.prepare("SELECT public_key FROM machines WHERE role = 'depot' AND revoked_at IS NULL")?;
    let keys = query.query_map([], |row| row.get::<_, [u8; 32]>(0))?;
    let mut depots = Vec::new();
    for key in keys {
        let Ok(key) = PublicKey::from_bytes(&key?) else {
            continue;
        };
        if let Some(addresses) = state.connections.addresses(&key) {
            depots.push(Source {
                key,
                role: MachineRole::Depot,
                addresses,
            });
        }
    }
    depots.truncate(MAX_DEPOTS);
    Ok(depots)
}

/// Most depots named to a workstation: they share a frame with a page.
const MAX_DEPOTS: usize = 8;

/// Looks now and then at what may leave.
pub async fn watch(state: Arc<AppState>) {
    let Some(cache) = &state.cache else {
        return;
    };
    loop {
        tokio::time::sleep(SWEEP).await;
        if let Err(error) = cache.sweep(&state).await {
            tracing::error!(name: "cache_failed", fault = "io", "looking at the cache: {error}");
        }
    }
}

impl Cache {
    /// `None`: no quota, and nothing left from a time when there was one.
    pub fn open(config: &Config, db: &Db) -> Result<Option<Self>, CacheError> {
        let quota = u64::from(config.cache.quota_gb) * 1_000_000_000;
        let dir = config.cache_dir();
        if quota == 0 && table::rows(db)?.is_empty() {
            // At most files whose rows are gone.
            return match std::fs::remove_dir_all(&dir) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
                _ => Ok(None),
            };
        }
        let expire = i64::from(config.cache.expire_days) * DAY;
        Self::open_at(&dir, quota, expire, db).map(Some)
    }

    fn open_at(dir: &Path, quota: u64, expire: i64, db: &Db) -> Result<Self, CacheError> {
        banc_platform::fs::ensure_private_dir(dir)?;
        let cache = Self {
            dir: dir.to_owned(),
            store: Store::open(dir)?,
            quota,
            expire,
            network: OnceLock::new(),
            space: tokio::sync::Mutex::new(()),
            receiving: Mutex::default(),
            receptions: Semaphore::new(RECEIVED),
            served: Semaphore::new(SERVED),
        };
        cache.repair(db)?;
        let rows = table::rows(db)?;
        tracing::info!(name: "cache_opened", number = rows.len(), size = used(&rows), quota, "file cache open");
        Ok(cache)
    }

    /// Once the server listens, and before anything is asked.
    pub fn connect(&self, endpoint: &Endpoint, relay: Option<RelayUrl>) {
        let _ = self.network.set(Network {
            endpoint: endpoint.clone(),
            relay,
        });
    }

    fn receiving(&self) -> MutexGuard<'_, HashSet<Hash>> {
        self.receiving
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Makes the rows and the files agree. Only before anything uses them.
    fn repair(&self, db: &Db) -> Result<(), CacheError> {
        let mut kept = HashSet::new();
        let mut repaired = 0;
        for row in table::rows(db)? {
            let entry = self.store.entry(row.hash)?;
            let whole = entry.is_some_and(|entry| entry.size == row.size);
            if whole && !row.complete {
                table::progressed(db, row.kept.blob, true, row.changed_at)?;
                repaired += 1;
            }
            if whole || (!row.complete && self.store.is_started(row.hash)) {
                kept.insert(row.hash);
            } else {
                table::remove(db, row.kept.blob, false)?;
                repaired += 1;
            }
        }
        repaired += self.store.keep_only(&kept)?;
        if repaired > 0 {
            tracing::warn!(name: "cache_repaired", number = repaired, "the cache was cut in the middle of something");
        }
        Ok(())
    }

    fn space(&self, state: &AppState, rows: &[Row]) -> Result<Space, CacheError> {
        let arriving: u64 = rows
            .iter()
            .filter(|row| !row.complete)
            .fold(0, |sum, row| sum.saturating_add(row.kept.bytes));
        Ok(Space {
            quota: self.quota,
            used: used(rows),
            expected: arriving.saturating_add(state.uploads.expected()),
            available: banc_platform::fs::available_space(&self.dir)?,
        })
    }

    /// Decides on an offer, and holds the place of the file.
    async fn admit(
        &self,
        state: &AppState,
        machine: &MachineRow,
        offer: &Offer,
    ) -> Result<Result<Reception<'_>, Verdict>, CacheError> {
        if self.quota == 0 {
            return Ok(Err(Verdict::Off));
        }
        let _space = self.space.lock().await;
        let blob = match table::admit(&state.db(), machine, offer)? {
            Ok(blob) => blob,
            Err(verdict) => return Ok(Err(verdict)),
        };
        if self.receiving().contains(&offer.hash) {
            return Ok(Err(Verdict::Busy));
        }
        let known = table::rows(&state.db())?
            .into_iter()
            .find(|row| row.kept.blob == blob);
        let more = match known {
            Some(row) if row.complete => return Ok(Err(Verdict::Stored)),
            // Its place is held already.
            Some(_) => 0,
            None => footprint(offer.size),
        };
        if !self.make_room(state, more).await? {
            return Ok(Err(Verdict::Full));
        }
        table::reserve(&state.db(), blob, state.now())?;
        self.receiving().insert(offer.hash);
        Ok(Ok(Reception {
            cache: self,
            hash: offer.hash,
            blob,
        }))
    }

    /// Lets go of the files that expired, and of others until this many more
    /// bytes fit. `false`: they do not. Call it with `space` held.
    async fn make_room(&self, state: &AppState, more: u64) -> Result<bool, CacheError> {
        let mut depots = Depots::new();
        let mut tried = HashSet::new();
        loop {
            let rows = table::rows(&state.db())?;
            let short = shortfall(&self.space(state, &rows)?, more);
            let complete: Vec<_> = rows
                .iter()
                .filter(|row| row.complete)
                .map(|row| row.kept)
                .collect();
            let next = next_to_leave(&complete, state.now(), self.expire, short, &tried);
            let Some(row) = next.and_then(|next| rows.iter().find(|r| r.kept.blob == next.blob))
            else {
                return Ok(short == 0);
            };
            tried.insert(row.kept.blob);
            if let Some(proof) = self.prove(state, &mut depots, row).await? {
                self.evict(state, row, &proof)?;
            }
        }
    }

    /// Asks the depots that say they hold a file to prove it, now.
    async fn prove(
        &self,
        state: &AppState,
        depots: &mut Depots,
        row: &Row,
    ) -> Result<Option<Proof>, CacheError> {
        let blob = row.kept.blob;
        // Nothing to prove, and nothing to lose.
        if row.size == 0 {
            return Ok(Some(Proof { blob }));
        }
        let keys = table::depots(&state.db(), blob)?;
        for key in keys {
            let Ok(key) = PublicKey::from_bytes(&key) else {
                continue;
            };
            let connection = match depots.get(&key) {
                Some(known) => known.clone(),
                None => {
                    let called = self.call(state, key).await;
                    depots.insert(key, called.clone());
                    called
                }
            };
            let Some(connection) = connection else {
                continue;
            };
            let proven = timeout(DEPOT, async {
                let (mut send, mut recv) = connection
                    .open_bi()
                    .await
                    .map_err(|error| TransferError::Io(error.into()))?;
                transfer::prove(row.hash, row.size, &mut send, &mut recv).await
            });
            match proven.await {
                Ok(Ok(())) => return Ok(Some(Proof { blob })),
                Ok(Err(error)) => {
                    tracing::debug!("the depot did not prove a file: {error}");
                }
                Err(_) => {
                    depots.insert(key, None);
                }
            }
        }
        Ok(None)
    }

    async fn call(&self, state: &AppState, depot: PublicKey) -> Option<Connection> {
        let network = self.network.get()?;
        // Not connected to the server: not called at all.
        let addresses = state.connections.addresses(&depot)?;
        let mut addr = EndpointAddr::new(depot);
        for address in addresses {
            addr = addr.with_ip_addr(address);
        }
        if let Some(relay) = &network.relay {
            addr = addr.with_relay_url(relay.clone());
        }
        match timeout(DEPOT, network.endpoint.connect(addr, transfer::ALPN)).await {
            Ok(Ok(connection)) => Some(connection),
            Ok(Err(error)) => {
                tracing::debug!("connecting to the depot: {error:#}");
                None
            }
            Err(_) => None,
        }
    }

    /// The only way out for a whole file the depot could still need.
    fn evict(&self, state: &AppState, row: &Row, proof: &Proof) -> Result<(), CacheError> {
        if proof.blob == row.kept.blob && self.delete(state, row.hash, row.kept.blob, true)? {
            tracing::info!(name: "cache_evicted", item = item_tag(row.hash.as_bytes()), size = row.size, "the depot has it: a file left the cache");
        }
        Ok(())
    }

    /// The store stops knowing the file, then the row goes, then the
    /// content. See the top of the module.
    fn delete(
        &self,
        state: &AppState,
        hash: Hash,
        blob: i64,
        confirmed: bool,
    ) -> Result<bool, CacheError> {
        let aside = self.store.set_aside(hash)?;
        if !table::remove(&state.db(), blob, confirmed)? {
            self.store.put_back(aside)?;
            return Ok(false);
        }
        self.store.drop_aside(aside)?;
        Ok(true)
    }

    /// The admin deleted these contents, and their rows are gone already. One
    /// that is being sent goes at the next start, with everything that has no
    /// row.
    pub(crate) fn forget(&self, hashes: &[Hash]) {
        for hash in hashes {
            let dropped = self
                .store
                .set_aside(*hash)
                .and_then(|aside| self.store.drop_aside(aside));
            if let Err(error) = dropped {
                tracing::warn!(name: "cache_failed", item = item_tag(hash.as_bytes()), fault = "io", "deleting a file of an erased project: {error}");
            }
        }
    }

    /// What was received of a file is damaged or gone. The workstation still
    /// has it, and offers it again.
    fn discard(&self, state: &AppState, hash: Hash, blob: i64) {
        tracing::error!(name: "cache_failed", item = item_tag(hash.as_bytes()), fault = "hash_mismatch", "a file of the cache is damaged");
        if let Err(error) = self.delete(state, hash, blob, false) {
            tracing::error!(name: "cache_failed", fault = "io", "deleting a damaged file: {error}");
        }
    }

    /// Drops the receptions nobody resumes, then what expired or is too much.
    pub async fn sweep(&self, state: &AppState) -> Result<(), CacheError> {
        let _space = self.space.lock().await;
        let rows = table::rows(&state.db())?;
        for row in rows.iter().filter(|row| !row.complete) {
            let forgotten = state.now() - row.changed_at >= FORGOTTEN || row.kept.at_depot;
            if forgotten && !self.receiving().contains(&row.hash) {
                self.delete(state, row.hash, row.kept.blob, false)?;
            }
        }
        self.make_room(state, 0).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
