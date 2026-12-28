//! The server's backups, on a depot.
//!
//! The server says that one waits; the depot decides whether to take it. A
//! backup is sealed for the admin key: nobody can read it here. It has its
//! own folder, outside the store: no catalog lists it, no workstation can ask
//! for it, and nothing frees it.
//!
//! The server is not trusted to be the server of yesterday. It never names
//! what to delete: the depot keeps what [`retention`] says, by its own clock,
//! and refuses what looks wrong ([`refusal`]).

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, ensure, Context};
use banc_backup::dates;
use banc_backup::seal;
use banc_blobs::Hash;
use banc_proto::backup::{Offer, Refusal, Reply, Request, MAX_SIZE};
use banc_proto::packages;
use banc_proto::services;
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;

use super::{unix_now, Files, HANDSHAKE, RETRY};

mod retention;

const EXTENSION: &str = "backup";
/// New backups accepted in 24 hours. All of them are kept at first, so that
/// they are also what is counted.
const PER_DAY: usize = retention::RECENT;
/// Left free on the disk for the rest.
const MARGIN: u64 = 1024 * 1024 * 1024;
/// Nothing arrives for this long: the connection is gone.
const SILENCE: Duration = Duration::from_secs(60);

/// A backup this depot holds: `20270115T080000Z-<hash>.backup`, dated when it
/// arrived.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Kept {
    pub received: i64,
    pub hash: Hash,
    pub path: PathBuf,
}

/// The backups in this folder, oldest first.
pub(super) fn list(folder: &Path) -> io::Result<Vec<Kept>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut kept = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let parsed = path
            .extension()
            .filter(|extension| *extension == EXTENSION)
            .and_then(|_| path.file_stem()?.to_str()?.split_once('-'))
            .and_then(|(date, hash)| Some((dates::parse(date)?, hash.parse().ok()?)));
        if let Some((received, hash)) = parsed {
            kept.push(Kept {
                received,
                hash,
                path,
            });
        }
    }
    kept.sort();
    Ok(kept)
}

/// Why not to take this one, from what is already here.
fn refusal(offer: &Offer, kept: &[Kept], now: i64, free: u64) -> Option<Refusal> {
    // Those of the same second are dated a little ahead, see [`shelve`].
    let ahead = now + PER_DAY as i64;
    let today = kept
        .iter()
        .filter(|kept| kept.received > now - 24 * 3600 && kept.received <= ahead)
        .count();
    if offer.size > MAX_SIZE {
        Some(Refusal::TooLarge)
    } else if today >= PER_DAY {
        Some(Refusal::TooMany)
    } else if free < offer.size.saturating_add(MARGIN) {
        Some(Refusal::NoSpace)
    } else {
        None
    }
}

/// Reads a file from the disk, whole, and says whether it is this one.
fn is_intact(path: &Path, hash: Hash) -> io::Result<bool> {
    let mut hasher = blake3::Hasher::new();
    banc_platform::fs::read_back(path, |piece| {
        hasher.update(piece);
    })?;
    Ok(Hash::from(hasher.finalize()) == hash)
}

/// Gives a complete, synced download its name, then removes the backups that
/// are no longer worth keeping: never before the new one is safe.
fn shelve(folder: &Path, partial: &Path, hash: Hash, now: i64) -> anyhow::Result<()> {
    // Two in the same second: the names still give the order.
    let taken: Vec<i64> = list(folder)?.iter().map(|kept| kept.received).collect();
    let date = (now..).find(|date| !taken.contains(date)).unwrap_or(now);
    let path = folder.join(format!("{}-{hash}.{EXTENSION}", dates::format(date)));
    banc_platform::fs::rename_new(partial, &path)?;
    let kept = list(folder)?;
    let dates: Vec<i64> = kept.iter().map(|kept| kept.received).collect();
    for (kept, stays) in kept.iter().zip(retention::keep(&dates)) {
        if !stays && kept.path != path {
            fs::remove_file(&kept.path)?;
        }
    }
    Ok(())
}

impl Files {
    /// Takes the backups that the server announces. At rest, waits.
    pub(super) async fn keep_backups(&self) {
        loop {
            self.link.backup_ready.notified().await;
            while *self.link.backups.borrow() {
                match self.take_backup().await {
                    Ok(()) => break,
                    Err(error) => {
                        tracing::warn!(name: "backup_failed", "fetching the server's backup: {error:#}");
                    }
                }
                tokio::select! {
                    () = self.link.backup_ready.notified() => {}
                    () = tokio::time::sleep(RETRY) => {}
                }
            }
        }
    }

    pub(super) async fn tell_backup(&self, request: Request) -> anyhow::Result<Reply> {
        match self
            .link
            .request(services::Request::Backup { request })
            .await?
        {
            services::Reply::Backup { reply } => Ok(reply),
            _ => bail!("the server gives no backup to this machine"),
        }
    }

    async fn take_backup(&self) -> anyhow::Result<()> {
        let Reply::Latest { offer: Some(offer) } = self.tell_backup(Request::Latest).await? else {
            return Ok(());
        };
        // Keep the depot running through a backup, including its confirmation.
        let _busy = self.sending.start();
        let hash = offer.hash;
        banc_platform::fs::ensure_private_dir(&self.backups)?;
        let kept = list(&self.backups)?;
        // Its confirmation was lost on the way.
        if let Some(here) = kept.iter().find(|kept| kept.hash == hash) {
            let path = here.path.clone();
            if blocking(move || Ok(is_intact(&path, hash)?)).await? {
                self.tell_backup(Request::Stored { hash }).await?;
                return Ok(());
            }
        }
        let free = banc_platform::fs::available_space(&self.backups)?;
        if let Some(reason) = refusal(&offer, &kept, unix_now(), free) {
            return self.refuse_backup(hash, reason).await;
        }
        let partial = self.download(&offer).await?;
        let sealed = {
            let mut header = Vec::new();
            fs::File::open(&partial)?
                .take(seal::HEADER as u64)
                .read_to_end(&mut header)?;
            seal::sealed_for(&header).is_ok()
        };
        if !sealed {
            fs::remove_file(&partial)?;
            return self.refuse_backup(hash, Refusal::NotABackup).await;
        }
        let folder = self.backups.clone();
        blocking(move || {
            if !is_intact(&partial, hash)? {
                fs::remove_file(&partial)?;
                bail!("the backup received is not the one announced");
            }
            shelve(&folder, &partial, hash, unix_now())
        })
        .await?;
        tracing::info!(name: "backup_stored", size = offer.size, "backup of the server stored");
        self.tell_backup(Request::Stored { hash }).await?;
        Ok(())
    }

    async fn refuse_backup(&self, hash: Hash, reason: Refusal) -> anyhow::Result<()> {
        tracing::error!(name: "backup_refused", ?reason, "backup of the server refused");
        self.tell_backup(Request::Refused { hash, reason }).await?;
        Ok(())
    }

    /// Receives it, from where an earlier try stopped, and syncs it.
    async fn download(&self, offer: &Offer) -> anyhow::Result<PathBuf> {
        let partial = self.backups.join(format!("{}.partial", offer.hash));
        // Of a backup that was replaced before it was received.
        for entry in fs::read_dir(&self.backups)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "partial") && path != partial {
                fs::remove_file(path)?;
            }
        }
        let mut file = tokio::fs::File::options()
            .create(true)
            .append(true)
            .open(&partial)
            .await?;
        let mut from = file.metadata().await?.len();
        if from > offer.size {
            file.set_len(0).await?;
            from = 0;
        }
        let server = self.server.clone();
        let connection =
            timeout(HANDSHAKE, self.endpoint.connect(server, packages::ALPN)).await??;
        let request = packages::Request::Backup {
            hash: offer.hash,
            from,
        };
        let (size, mut recv) = timeout(HANDSHAKE, crate::sync::ask(&connection, &request))
            .await??
            .context("the server no longer has this backup")?;
        ensure!(size == offer.size - from, "the backup has another size");
        let mut left = size;
        let mut buffer = vec![0; 64 * 1024];
        while left > 0 {
            let read = timeout(SILENCE, recv.read(&mut buffer))
                .await??
                .context("the backup was cut on its way")?;
            ensure!(read as u64 <= left, "more than the announced size");
            file.write_all(&buffer[..read]).await?;
            left -= read as u64;
        }
        file.flush().await?;
        file.sync_all().await?;
        connection.close(0u32.into(), b"done");
        Ok(partial)
    }

    /// Reads the backups again with the files, see [`super::check`].
    pub(super) async fn check_backups(&self) -> anyhow::Result<()> {
        for Kept { hash, path, .. } in list(&self.backups)? {
            self.wait_for_calm().await;
            let read = path.clone();
            if !blocking(move || Ok(is_intact(&read, hash).unwrap_or(false))).await? {
                tracing::error!(name: "backup_lost", file = %path.display(), "a backup of the server is damaged");
                self.tell_backup(Request::Lost { hash }).await?;
            }
        }
        Ok(())
    }
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    tokio::task::spawn_blocking(job).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 3600;
    const NOW: i64 = 1_800_000_000;

    fn offer(size: u64) -> Offer {
        Offer {
            hash: Hash::of(b"new"),
            size,
        }
    }

    fn kept(received: i64) -> Kept {
        Kept {
            received,
            hash: Hash::of(&received.to_be_bytes()),
            path: PathBuf::new(),
        }
    }

    #[test]
    fn a_server_that_sends_too_much_is_refused() {
        let plenty = u64::MAX;
        assert_eq!(refusal(&offer(100), &[], NOW, plenty), None);
        assert_eq!(
            refusal(&offer(MAX_SIZE + 1), &[], NOW, plenty),
            Some(Refusal::TooLarge)
        );
        assert_eq!(
            refusal(&offer(100), &[], NOW, MARGIN),
            Some(Refusal::NoSpace)
        );
        let day: Vec<Kept> = (0..PER_DAY as i64).map(|i| kept(NOW - i * 60)).collect();
        assert_eq!(
            refusal(&offer(1), &day, NOW, plenty),
            Some(Refusal::TooMany)
        );
        assert_eq!(refusal(&offer(1), &day[1..], NOW, plenty), None);
        assert_eq!(refusal(&offer(1), &day, NOW + DAY, plenty), None);
        // Files from a clock that was ahead do not close the door.
        let ahead: Vec<Kept> = (1..=PER_DAY as i64).map(|i| kept(NOW + i * DAY)).collect();
        assert_eq!(refusal(&offer(1), &ahead, NOW, plenty), None);
    }

    /// The whole life of the folder, with a hostile server: as many backups
    /// as it is allowed, every day for a month.
    #[test]
    fn a_month_of_nonsense_does_not_erase_the_good_backups() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let add = |content: String, now: i64| {
            let hash = Hash::of(content.as_bytes());
            let size = content.len() as u64;
            if refusal(&Offer { hash, size }, &list(folder).unwrap(), now, u64::MAX).is_some() {
                return false;
            }
            let partial = folder.join("x.partial");
            fs::write(&partial, content).unwrap();
            shelve(folder, &partial, hash, now).unwrap();
            true
        };
        for day in 0..365 {
            assert!(add(format!("good {day}"), NOW + day * DAY));
        }
        for hour in 0..30 * 24 {
            add(format!("bad {hour}"), NOW + 365 * DAY + hour * 3600);
        }
        let kept = list(folder).unwrap();
        let good = kept
            .iter()
            .filter(|kept| fs::read_to_string(&kept.path).unwrap().starts_with("good"))
            .count();
        assert!(good >= 10, "{good} good backups left of {}", kept.len());
        assert!(kept.len() <= 50, "{}", kept.len());
    }

    #[test]
    fn a_burst_in_one_second_keeps_its_order_and_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut sent = Vec::new();
        loop {
            let hash = Hash::of(&sent.len().to_le_bytes());
            let kept = list(dir.path()).unwrap();
            if refusal(&Offer { hash, size: 1 }, &kept, NOW, u64::MAX).is_some() {
                break;
            }
            let partial = dir.path().join("x.partial");
            fs::write(&partial, "x").unwrap();
            shelve(dir.path(), &partial, hash, NOW).unwrap();
            sent.push(hash);
        }
        assert_eq!(sent.len(), PER_DAY);
        let kept = list(dir.path()).unwrap();
        assert_eq!(kept.iter().map(|kept| kept.hash).collect::<Vec<_>>(), sent);
    }

    #[test]
    fn the_one_just_received_stays_even_with_a_clock_far_behind() {
        let dir = tempfile::tempdir().unwrap();
        for day in 0..60 {
            let partial = dir.path().join("x.partial");
            fs::write(&partial, format!("{day}")).unwrap();
            let hash = Hash::of(format!("{day}").as_bytes());
            shelve(dir.path(), &partial, hash, NOW + day * DAY).unwrap();
        }
        let partial = dir.path().join("x.partial");
        fs::write(&partial, "late").unwrap();
        shelve(dir.path(), &partial, Hash::of(b"late"), 0).unwrap();
        let kept = list(dir.path()).unwrap();
        assert_eq!(kept[0].hash, Hash::of(b"late"));
        assert!(is_intact(&kept[0].path, kept[0].hash).unwrap());
    }

    #[test]
    fn only_backups_are_listed_in_order() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list(&dir.path().join("none")).unwrap().is_empty());
        let hash = Hash::of(b"x");
        for name in [
            format!("20270115T080000Z-{hash}.backup"),
            format!("20260115T080000Z-{hash}.backup"),
            format!("{hash}.partial"),
            "20270115T080000Z.backup".to_owned(),
            "notes.txt".to_owned(),
        ] {
            fs::write(dir.path().join(name), b"").unwrap();
        }
        let kept = list(dir.path()).unwrap();
        let dates: Vec<i64> = kept.iter().map(|kept| kept.received).collect();
        assert_eq!(dates, [NOW - 365 * DAY, NOW]);
    }
}
