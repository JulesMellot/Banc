//! The monthly check of a depot: every file is read whole, slowly, and
//! compared with its hash.
//!
//! One piece at a time, a quarter of the time, after the transfers. How far
//! it is lives in the store ([`banc_blobs::check`]), so that a restart goes
//! on. Between two files that are due, the depot sleeps.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use banc_blobs::check::Progress;
use banc_blobs::{Hash, StoreError};
use banc_proto::diagnostics::item_tag;
use banc_proto::services::{Request, PAGE};
use tokio::time::Instant;

use super::{unix_now, Files, PARALLEL, RETRY};

/// A file is read again this long after its last check.
const EVERY: i64 = 30 * DAY;
const DAY: i64 = 24 * 3600;
/// A file that could not be read, or that someone was writing, is tried again.
const AGAIN: i64 = 3600;
/// A transfer that lasts does not stop the check for ever.
const PATIENCE: Duration = Duration::from_secs(60);
/// Rest after a piece, in times it took to read: a quarter of the disk's
/// time at most.
const REST: u32 = 3;
/// How long the dates of the files wait before they are sent together.
const REPORT: Duration = Duration::from_secs(60);

/// In how long a file is due, 0 for now. A date in the future comes from a
/// clock that was wrong.
fn due_in(checked: Option<i64>, now: i64) -> i64 {
    match checked {
        Some(at) if at <= now => (at + EVERY - now).max(0),
        _ => 0,
    }
}

/// Counts the files being sent.
#[derive(Default)]
pub(super) struct Sending(AtomicUsize);

pub(super) struct Upload<'a>(&'a Sending);

impl Sending {
    pub fn start(&self) -> Upload<'_> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Upload(self)
    }
}

impl Drop for Upload<'_> {
    fn drop(&mut self) {
        self.0 .0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Files found intact, not yet told to the server.
struct Report {
    files: Vec<(Hash, i64)>,
    sent: Instant,
}

impl Files {
    /// Never ends. An older server would not understand what it says.
    pub(super) async fn check_files(&self) {
        let mut known = self.link.backups.subscribe();
        loop {
            if known.wait_for(|known| *known).await.is_err() {
                return;
            }
            let wait = match self.check_due().await {
                Ok(wait) => wait,
                Err(error) => {
                    tracing::warn!(name: "depot_failed", "checking the files: {error:#}");
                    RETRY
                }
            };
            tokio::time::sleep(wait).await;
        }
    }

    /// Checks what is due, and returns when to look again: once a day at
    /// most, since a look reads the record of every file.
    async fn check_due(&self) -> anyhow::Result<Duration> {
        let mut again = false;
        let mut next = EVERY;
        let mut count = 0_u64;
        let mut report = Report {
            files: Vec::new(),
            sent: Instant::now(),
        };
        for hash in self.store.hashes()? {
            let Some(known) = self.store.known(hash)? else {
                continue;
            };
            if known.damaged {
                // Said again: an agent cut at the wrong time did not say it.
                self.report_damage(hash).await?;
                continue;
            }
            let wait = due_in(known.checked, unix_now());
            if wait > 0 {
                next = next.min(wait);
                continue;
            }
            match self.check(hash).await {
                Ok(Progress::Damaged) => {
                    tracing::error!(name: "file_damaged", item = item_tag(hash.as_bytes()), size = known.size, "a file is damaged on this disk");
                    self.repair(hash).await?;
                }
                Ok(Progress::Intact) => {
                    count += 1;
                    report.files.push((hash, unix_now()));
                }
                Ok(_) => {}
                // Someone writes it, or the disk hiccups: later.
                Err(error) => {
                    again = true;
                    if !matches!(error, StoreError::Busy) {
                        tracing::warn!(name: "depot_failed", item = item_tag(hash.as_bytes()), "checking a file: {error:#}");
                    }
                }
            }
            if report.files.len() == PAGE || report.sent.elapsed() > REPORT {
                self.send_report(&mut report).await?;
            }
        }
        self.send_report(&mut report).await?;
        if count > 0 {
            tracing::info!(name: "files_checked", number = count, "files read again and found intact");
        }
        let marker = self.backups.join("checked");
        let checked = fs::read_to_string(&marker).ok();
        let checked = checked.and_then(|text| text.trim().parse().ok());
        if self.backups.exists() && due_in(checked, unix_now()) == 0 {
            self.check_backups().await?;
            fs::write(&marker, unix_now().to_string())?;
        }
        let wait = if again { AGAIN } else { next.max(DAY) };
        Ok(Duration::from_secs(wait.unsigned_abs()))
    }

    async fn check(&self, hash: Hash) -> Result<Progress, StoreError> {
        loop {
            self.wait_for_calm().await;
            let started = Instant::now();
            let progress = self.store.check_next(hash, unix_now()).await?;
            tokio::time::sleep(started.elapsed() * REST).await;
            if progress != Progress::More {
                return Ok(progress);
            }
        }
    }

    /// Whether nothing is received or sent, nor read to be published.
    pub(crate) fn is_calm(&self) -> bool {
        self.transfers.available_permits() == PARALLEL
            && self.hashing.available_permits() > 0
            && self.sending.0.load(Ordering::Relaxed) == 0
    }

    /// Returns once nothing is received or sent, or after a while.
    pub(super) async fn wait_for_calm(&self) {
        let started = Instant::now();
        while !self.is_calm() && started.elapsed() < PATIENCE {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn send_report(&self, report: &mut Report) -> anyhow::Result<()> {
        report.sent = Instant::now();
        if !report.files.is_empty() {
            let files = std::mem::take(&mut report.files);
            self.link.request(Request::Checked { files }).await?;
        }
        Ok(())
    }

    /// The store no longer counts it, nor proves it. If only its hashes were
    /// damaged, it is good again. Otherwise the team learns it, and this
    /// depot looks for another copy, like for any file it does not have.
    ///
    /// In this order: once it is withdrawn, the replication may be writing
    /// it, and the two would get in each other's way.
    async fn repair(&self, hash: Hash) -> anyhow::Result<()> {
        // A disk that cannot read it any more cannot repair it either.
        let repaired = self.store.repair_here(hash, unix_now()).await;
        if !repaired.unwrap_or(false) {
            // The server's notice of the withdrawal wakes the replication.
            return self.report_damage(hash).await;
        }
        if let Some(entry) = self.announce_held(hash).await? {
            tracing::info!(name: "file_repaired", item = item_tag(hash.as_bytes()), size = entry.size, "a damaged file is good again");
        }
        Ok(())
    }

    /// Withdraws a copy that is damaged. Its data stays on the disk until a
    /// good one replaces it: it may be the last.
    pub(super) async fn report_damage(&self, hash: Hash) -> anyhow::Result<()> {
        let _catalog = self.catalog.lock().await;
        // Received again in the meantime.
        if self.store.entry(hash)?.is_some() {
            return Ok(());
        }
        self.link.request(Request::Withdraw { hash }).await?;
        if *self.link.backups.borrow() {
            self.link.request(Request::Damaged { hash }).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_due_a_month_after_its_last_check() {
        let now = 1_800_000_000;
        assert_eq!(due_in(None, now), 0);
        assert_eq!(due_in(Some(now), now), EVERY);
        assert_eq!(due_in(Some(now - EVERY + 5), now), 5);
        assert_eq!(due_in(Some(now - 2 * EVERY), now), 0);
        assert_eq!(due_in(Some(now + 1), now), 0, "from a wrong clock");
    }
}
