//! The backups of this server, kept by the depots of the team.
//!
//! Once a night, or when asked, the server makes one file of what a rebuilt
//! server cannot make again ([`make`]), sealed for the admin key: from then
//! on it cannot read it itself. It tells the depots that a backup waits. They
//! fetch it, write it, read it again from their disk, and say so. Only then
//! is it a good backup ([`last_good`]).
//!
//! [`now`] is for what must not start without a fresh backup: the update of
//! PostgreSQL, for example.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use banc_backup::{About, Library};
use banc_proto::backup::{Offer, Refusal, Reply, Request};
use banc_proto::hash::Hash;
use banc_proto::keys::PublicKey;
use banc_proto::machine::MachineRole;
use banc_proto::{packages, services};
use iroh::endpoint::SendStream;
use rusqlite::Connection;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{watch, Notify};

use crate::config::Config;
use crate::state::AppState;
use crate::store::{self, MachineRow, Result};

pub mod api;
mod make;
pub mod restore;
mod rows;

pub use rows::{last_good, restored, Good};

/// After this time without a good backup, the admin is warned.
pub const LATE: i64 = 48 * 3600;
/// When the nightly backup becomes due: 02:00 UTC.
const NIGHT: i64 = 2 * 3600;
const DAY: i64 = 24 * 3600;
/// How often the server looks at the time.
const LOOK: Duration = Duration::from_secs(600);
/// A failed backup is not tried again before.
const RETRY: i64 = 3600;
/// Folder of the sealed backup that waits for the depots, in `data_dir`.
const FOLDER: &str = "backup";

/// Where the parts of a backup are.
#[derive(Debug, Clone)]
struct Places {
    folder: PathBuf,
    database: PathBuf,
    server_key: PathBuf,
    /// Exists once the shared library is turned on.
    library_password: Option<PathBuf>,
    library_backups: Option<PathBuf>,
    /// Written to ask PostgreSQL's container for a backup now.
    dump_request: Option<PathBuf>,
}

/// What the server knows of its backups besides the database.
#[derive(Debug, Default)]
pub struct Backups {
    places: Option<Places>,
    making: tokio::sync::Mutex<()>,
    wake: Notify,
    /// Told when a depot confirms or refuses one.
    news: watch::Sender<()>,
    refusals: Mutex<HashMap<i64, (Hash, Refusal)>>,
    failed_at: Mutex<Option<i64>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Backups {
    pub fn new(config: &Config) -> Self {
        Self {
            places: Some(Places {
                folder: config.data_dir.join(FOLDER),
                database: config.database_path(),
                server_key: config.server_key_path(),
                library_password: config.collaboration.password_file.clone(),
                library_backups: config.collaboration.backups_dir.clone(),
                dump_request: config.collaboration.dump_request.clone(),
            }),
            ..Self::default()
        }
    }

    /// The sealed file of this backup, if it still waits here.
    fn waiting(&self, hash: &Hash) -> Option<PathBuf> {
        let path = self.places.as_ref()?.folder.join(hash.to_string());
        path.is_file().then_some(path)
    }

    /// Looks again now whether a backup is due.
    pub fn look(&self) {
        self.wake.notify_one();
    }

    fn refusal(&self, machine: i64, hash: &Hash) -> Option<Refusal> {
        lock(&self.refusals)
            .get(&machine)
            .filter(|(refused, _)| refused == hash)
            .map(|(_, reason)| *reason)
    }
}

#[derive(Debug, Clone, Copy)]
struct Last {
    made_at: i64,
    key: PublicKey,
    /// It waits here, or a depot has it.
    exists: bool,
}

#[derive(Debug, Clone, Copy)]
struct Situation {
    now: i64,
    key: Option<PublicKey>,
    depots: usize,
    last: Option<Last>,
    failed_at: Option<i64>,
}

/// Whether to make a backup now without being asked.
fn due(at: &Situation) -> bool {
    let Some(key) = at.key.filter(|_| at.depots > 0) else {
        return false;
    };
    if at
        .failed_at
        .is_some_and(|failed| (0..RETRY).contains(&(at.now - failed)))
    {
        return false;
    }
    let Some(last) = at.last else { return true };
    let tonight = (at.now - NIGHT).div_euclid(DAY) * DAY + NIGHT;
    // Dated later than now: the clock was wrong then, or is now.
    last.key != key || !last.exists || last.made_at < tonight || last.made_at > at.now
}

fn situation(state: &AppState) -> Result<Situation> {
    let db = state.db();
    let last = rows::latest(&db)?;
    let last = match last {
        Some(last) => Some(Last {
            made_at: last.made_at,
            key: last.admin_key,
            exists: state.backups.waiting(&last.hash).is_some() || rows::has_copy(&db, last.id)?,
        }),
        None => None,
    };
    Ok(Situation {
        now: state.now(),
        key: store::admin_key(&db)?,
        depots: rows::depots(&db)?.len(),
        last,
        failed_at: *lock(&state.backups.failed_at),
    })
}

/// Makes the backups that are due, until the server stops.
pub async fn run(state: Arc<AppState>) {
    if let Some(places) = &state.backups.places {
        if let Err(error) = make::clean(&places.folder) {
            tracing::error!(name: "backup_failed", "deleting an unfinished backup: {error}");
        }
    }
    loop {
        match situation(&state) {
            // It logs its own failure.
            Ok(at) if due(&at) => drop(make(&state).await),
            Ok(_) => {}
            Err(error) => {
                tracing::error!(name: "backup_failed", "looking at the backups: {error:#}");
            }
        }
        tokio::select! {
            () = state.backups.wake.notified() => {}
            () = tokio::time::sleep(LOOK) => {}
        }
    }
}

/// Makes a backup and tells the depots. Returns its number.
async fn make(state: &Arc<AppState>) -> anyhow::Result<i64> {
    let _turn = state.backups.making.lock().await;
    let made = make_one(state).await;
    match &made {
        Ok(_) => {
            *lock(&state.backups.failed_at) = None;
            state.connections.backups.send_replace(());
        }
        Err(error) => {
            *lock(&state.backups.failed_at) = Some(state.now());
            tracing::error!(name: "backup_failed", "making a backup: {error:#}");
        }
    }
    made
}

async fn make_one(state: &Arc<AppState>) -> anyhow::Result<i64> {
    let places = state
        .backups
        .places
        .clone()
        .ok_or_else(|| anyhow::anyhow!("this server has no folder for its backups"))?;
    let key = store::admin_key(&state.db())?
        .ok_or_else(|| anyhow::anyhow!("no admin key to seal the backup for"))?;
    let about = About {
        made_at: state.now(),
        version: banc_proto::VERSION.to_owned(),
        public_url: state.public_url(),
        library: Library::Off,
    };
    let made_at = about.made_at;
    let folder = places.folder.clone();
    let started = std::time::Instant::now();
    let sealed = tokio::task::spawn_blocking(move || make::seal(&places, &key, about)).await??;
    let id = rows::insert(
        &mut state.db(),
        &rows::New {
            made_at,
            hash: &sealed.hash,
            size: sealed.size,
            admin_key: &key,
            library: sealed.library,
        },
    )?;
    make::tidy(&folder, Some(&sealed.hash));
    tracing::info!(name: "backup_made", size = sealed.size, elapsed_ms = started.elapsed().as_millis() as u64,
        library = ?sealed.library, "backup made and sealed");
    Ok(id)
}

/// Why [`now`] could not give a good backup.
#[derive(Debug, thiserror::Error)]
pub enum NowError {
    #[error("no admin key is registered: nobody could open the backup")]
    NoAdminKey,
    #[error("the team has no depot to keep the backup")]
    NoDepot,
    #[error("no depot is connected")]
    DepotOffline,
    #[error("the backup could not be made: {0:#}")]
    Failed(anyhow::Error),
    #[error("the depot refused the backup: {0:?}")]
    Refused(Refusal),
    #[error("no depot confirmed the backup in time")]
    TimedOut,
}

impl From<store::StoreError> for NowError {
    fn from(error: store::StoreError) -> Self {
        Self::Failed(error.into())
    }
}

/// Whether a backup asked now could reach a depot.
pub fn ready(state: &AppState) -> std::result::Result<(), NowError> {
    let db = state.db();
    if store::admin_key(&db)?.is_none() {
        return Err(NowError::NoAdminKey);
    }
    let depots = rows::depots(&db)?;
    if depots.is_empty() {
        return Err(NowError::NoDepot);
    }
    if !depots
        .iter()
        .any(|depot| state.connections.is_connected(&depot.key))
    {
        return Err(NowError::DepotOffline);
    }
    Ok(())
}

/// Makes a backup of the server as it is after this call, and waits until a
/// depot confirms it. The backup of the shared library inside is the latest
/// that PostgreSQL's container made: [`Good::library`] has its date.
pub async fn now(state: &Arc<AppState>, patience: Duration) -> std::result::Result<Good, NowError> {
    ready(state)?;
    let mut news = state.backups.news.subscribe();
    let id = make(state).await.map_err(NowError::Failed)?;
    let answer = async {
        loop {
            news.borrow_and_update();
            if let Some(outcome) = outcome(state, id) {
                return outcome;
            }
            if news.changed().await.is_err() {
                return Err(NowError::TimedOut);
            }
        }
    };
    tokio::time::timeout(patience, answer)
        .await
        .unwrap_or(Err(NowError::TimedOut))
}

/// A finished backup of the shared library, in PostgreSQL's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dump {
    pub name: String,
    pub finished_at: i64,
}

/// The last backup of the shared library that began after this moment.
pub fn dump_after(state: &AppState, at: i64) -> Option<Dump> {
    let places = state.backups.places.as_ref()?;
    make::dump_after(places.library_backups.as_ref()?, at)
}

/// The name under which a backup asked for by the server is kept when the
/// hourly ones go, or its own name if it has no other.
pub fn kept_name(state: &AppState, dump: &str) -> String {
    let kept = dump.replace(".backup", "-before-switchover.backup");
    let places = state.backups.places.as_ref();
    places
        .and_then(|places| places.library_backups.as_ref())
        .filter(|folder| folder.join(&kept).is_file())
        .map_or_else(|| dump.to_owned(), |_| kept)
}

/// Asks PostgreSQL's container for a backup of the library now. It looks at
/// the date of this file and nothing else. Without a place for it, as with
/// an older setup, the hourly backup is the next one.
pub fn ask_for_dump(state: &AppState) -> std::io::Result<()> {
    let places = state.backups.places.as_ref();
    match places.and_then(|places| places.dump_request.as_ref()) {
        Some(file) => std::fs::write(file, "now\n"),
        None => Ok(()),
    }
}

/// What became of a backup, `None` as long as nobody knows.
fn outcome(state: &AppState, id: i64) -> Option<std::result::Result<Good, NowError>> {
    let look = || -> Result<_> {
        let db = state.db();
        if let Some(good) = last_good(&db)?.filter(|good| good.id >= id) {
            return Ok(Some(Ok(good)));
        }
        let Some(latest) = rows::latest(&db)? else {
            return Ok(None);
        };
        let refusals: Vec<_> = rows::depots(&db)?
            .iter()
            .map(|depot| state.backups.refusal(depot.id, &latest.hash))
            .collect();
        // Another depot may still take it.
        let refused = refusals.iter().all(Option::is_some);
        Ok(refusals
            .first()
            .copied()
            .flatten()
            .filter(|_| refused)
            .map(|reason| Err(NowError::Refused(reason))))
    };
    look().unwrap_or_else(|error| Some(Err(error.into())))
}

/// The answer to a depot. Any other machine is refused.
pub(crate) fn answer(
    state: &AppState,
    db: &Connection,
    machine: &MachineRow,
    request: Request,
) -> Result<services::Reply> {
    if machine.role != MachineRole::Depot {
        return Ok(services::Reply::Refused);
    }
    let backups = &state.backups;
    let reply = match request {
        Request::Latest => {
            // It may be the first depot of the team.
            backups.look();
            let latest = match rows::latest(db)? {
                Some(latest) if !rows::is_copied(db, latest.id, machine.id)? => Some(latest),
                _ => None,
            };
            Reply::Latest {
                offer: latest
                    .filter(|latest| backups.waiting(&latest.hash).is_some())
                    .map(|latest| Offer {
                        hash: latest.hash,
                        size: latest.size,
                    }),
            }
        }
        Request::Stored { hash } => {
            if let Some(id) = rows::confirm(db, &hash, machine.id, state.now())? {
                tracing::info!(name: "backup_stored", machine = machine.id, "backup confirmed by a depot");
                lock(&backups.refusals).remove(&machine.id);
                if rows::is_everywhere(db, id)? {
                    if let Some(path) = backups.waiting(&hash) {
                        // Left there, it goes with the next backup.
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
            backups.news.send_replace(());
            Reply::Ok
        }
        Request::Refused { hash, reason } => {
            tracing::error!(name: "backup_refused", machine = machine.id, ?reason, "a depot refused the backup");
            lock(&backups.refusals).insert(machine.id, (hash, reason));
            backups.news.send_replace(());
            Reply::Ok
        }
        Request::Lost { hash } => {
            tracing::error!(name: "backup_lost", machine = machine.id, "a backup is damaged on a depot");
            rows::lost(db, &hash, machine.id)?;
            backups.look();
            Reply::Ok
        }
    };
    Ok(services::Reply::Backup { reply })
}

/// Sends the sealed backup to a depot, from the byte it asks.
pub(crate) async fn deliver(
    state: &AppState,
    machine: &PublicKey,
    hash: Hash,
    from: u64,
    send: &mut SendStream,
) -> anyhow::Result<()> {
    let path = {
        let db = state.db();
        let depot = store::active_machine(&db, machine)?
            .is_some_and(|machine| machine.role == MachineRole::Depot);
        rows::latest(&db)?
            .filter(|latest| depot && latest.hash == hash && from <= latest.size)
            .and_then(|_| state.backups.waiting(&hash))
    };
    let opened = match path {
        Some(path) => tokio::fs::File::open(path).await.ok(),
        None => None,
    };
    let Some(mut file) = opened else {
        banc_proto::control::write_frame(send, &packages::Answer::NotFound).await?;
        return Ok(());
    };
    let size = file.metadata().await?.len().saturating_sub(from);
    file.seek(std::io::SeekFrom::Start(from)).await?;
    banc_proto::control::write_frame(send, &packages::Answer::Found { size }).await?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            return Ok(());
        }
        send.write_all(&buffer[..read]).await?;
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::SecretKey;

    use super::*;

    fn key(seed: u8) -> PublicKey {
        SecretKey::from_bytes(&[seed; 32]).public()
    }

    /// 2027-01-15 08:00:00 UTC.
    const NOW: i64 = 1_800_000_000;

    fn at(last: Option<Last>) -> Situation {
        Situation {
            now: NOW,
            key: Some(key(1)),
            depots: 1,
            last,
            failed_at: None,
        }
    }

    fn made(made_at: i64) -> Option<Last> {
        Some(Last {
            made_at,
            key: key(1),
            exists: true,
        })
    }

    #[test]
    fn one_backup_a_night() {
        assert_eq!(NOW.rem_euclid(DAY), 8 * 3600);
        let tonight = NOW - 6 * 3600;
        assert!(due(&at(None)), "the first one does not wait for the night");
        assert!(due(&at(made(tonight - 1))));
        assert!(!due(&at(made(tonight))));
        assert!(!due(&at(made(NOW))));
        // Before two in the morning, the one of the night before still counts.
        let early = Situation {
            now: tonight - 60,
            ..at(made(tonight - DAY))
        };
        assert!(!due(&early));
    }

    #[test]
    fn nothing_without_a_key_or_a_depot() {
        assert!(!due(&Situation {
            key: None,
            ..at(None)
        }));
        assert!(!due(&Situation {
            depots: 0,
            ..at(None)
        }));
    }

    #[test]
    fn a_new_admin_key_or_a_lost_backup_does_not_wait() {
        let changed = Situation {
            key: Some(key(2)),
            ..at(made(NOW))
        };
        assert!(due(&changed));
        let lost = made(NOW).map(|last| Last {
            exists: false,
            ..last
        });
        assert!(due(&at(lost)));
    }

    #[test]
    fn a_failure_waits_an_hour_and_a_wrong_clock_does_not_stop_the_backups() {
        let failed = |ago| Situation {
            failed_at: Some(NOW - ago),
            ..at(None)
        };
        assert!(!due(&failed(0)));
        assert!(!due(&failed(RETRY - 1)));
        assert!(due(&failed(RETRY)));
        assert!(due(&failed(-DAY)), "failed in the future");
        assert!(due(&at(made(NOW + 300 * DAY))));
    }
}
