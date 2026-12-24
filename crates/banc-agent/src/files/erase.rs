//! Deletes the content of an erased project from a depot.
//!
//! This is the only code of a depot that deletes a file of the team, and
//! nothing brings the file back. So the server cannot order it: the order is
//! signed by the admin key that this machine recorded when it joined the
//! team, and it holds a digest of the exact list. Until both are checked,
//! nothing is touched.
//!
//! An order is written down before the first file goes and once the last one
//! is gone. A depot cut in the middle goes on, one that lost its answer says
//! it again, and a server restored from an older backup learns what is not
//! here any more.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, ensure, Context};
use banc_blobs::{Hash, StoreError};
use banc_proto::diagnostics::item_tag;
use banc_proto::erase::{Reply, Request, SignedOrder, ORDERS_PAGE, PAGE};
use banc_proto::services;
use serde::{Deserialize, Serialize};

use super::{Files, RETRY};

/// Something reads or receives one of the files.
const BUSY_RETRY: Duration = Duration::from_secs(10);

/// An order whose signature and list were checked, in `erasures/<id>.json`.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    order: SignedOrder,
    files: Vec<(Hash, u64)>,
    done: bool,
}

/// What an order left to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    Finished,
    /// Some files are in use.
    Busy,
}

impl Files {
    /// At rest, waits. An older server has no order to give.
    pub(super) async fn erase(&self) {
        // Said once: the server may repeat it for ever.
        let mut refused = HashSet::new();
        loop {
            self.link.erase_ready.notified().await;
            while *self.link.erasures.borrow() {
                let wait = match self.carry_out(&mut refused).await {
                    Ok(Progress::Finished) => break,
                    Ok(Progress::Busy) => BUSY_RETRY,
                    Err(error) => {
                        tracing::warn!(name: "erasure_failed", "deleting an erased project: {error:#}");
                        RETRY
                    }
                };
                tokio::select! {
                    () = self.link.erase_ready.notified() => {}
                    () = tokio::time::sleep(wait) => {}
                }
            }
        }
    }

    async fn tell_erase(&self, request: Request) -> anyhow::Result<Reply> {
        let request = services::Request::Erase { request };
        match self.link.request(request).await? {
            services::Reply::Erase { reply } => Ok(reply),
            _ => bail!("the server refused this machine"),
        }
    }

    async fn carry_out(&self, refused: &mut HashSet<Hash>) -> anyhow::Result<Progress> {
        self.tell_past().await?;
        let mut last = None;
        loop {
            let order = match self.tell_erase(Request::Next).await? {
                Reply::Order { order } => order,
                Reply::Nothing => return Ok(Progress::Finished),
                _ => bail!("unexpected answer about the erased projects"),
            };
            let id = order.id();
            ensure!(last != Some(id), "the server repeats an order carried out");
            last = Some(id);
            let checked = match order.open(&self.team.admin_key) {
                Ok(checked) => checked,
                Err(error) => {
                    if refused.insert(id) {
                        tracing::error!(name: "erasure_refused", "order to erase a project refused: {error}");
                    }
                    return Ok(Progress::Finished);
                }
            };
            let mut record = match self.read_record(id)? {
                Some(record) => record,
                None => {
                    let files = self.list_of(id, checked.files).await?;
                    ensure!(
                        checked.lists(&files),
                        "this is not the list that was signed"
                    );
                    let record = Record {
                        order,
                        files,
                        done: false,
                    };
                    self.write_record(&record)?;
                    record
                }
            };
            if !record.done {
                if self.delete(id, &record.files).await? == Progress::Busy {
                    return Ok(Progress::Busy);
                }
                record.done = true;
                self.write_record(&record)?;
                tracing::warn!(name: "erasure_finished", number = checked.files, size = checked.bytes, "the content of an erased project is deleted");
            }
            let orders = vec![record.order];
            self.tell_erase(Request::Done { orders }).await?;
            // What was added to another project meanwhile comes back.
            self.link.catalog.notify_one();
        }
    }

    /// Every content of an order. A list that does not end is not read to
    /// its end.
    async fn list_of(&self, order: Hash, expected: u64) -> anyhow::Result<Vec<(Hash, u64)>> {
        let mut files: Vec<(Hash, u64)> = Vec::new();
        loop {
            let after = files.last().map(|(hash, _)| *hash);
            let request = Request::Files { order, after };
            let Reply::Files { files: page } = self.tell_erase(request).await? else {
                bail!("the server has no list for its order");
            };
            if page.is_empty() {
                return Ok(files);
            }
            files.extend(page);
            ensure!(
                files.len() as u64 <= expected,
                "longer than the signed list"
            );
        }
    }

    async fn delete(&self, order: Hash, files: &[(Hash, u64)]) -> anyhow::Result<Progress> {
        let mut progress = Progress::Finished;
        for page in files.chunks(PAGE) {
            let page: Vec<Hash> = page.iter().map(|(hash, _)| *hash).collect();
            // Between the server's answer and the last deletion, nothing here
            // announces one of these files again.
            let _catalog = self.catalog.lock().await;
            let request = Request::Release {
                order,
                files: page.clone(),
            };
            let Reply::Released { files: released } = self.tell_erase(request).await? else {
                bail!("the server takes back its order");
            };
            let released: HashSet<Hash> = released.into_iter().collect();
            // Only what was signed, whatever the server answers.
            for hash in page.into_iter().filter(|hash| released.contains(hash)) {
                match self.store.set_aside(hash) {
                    Ok(aside) => self.store.drop_aside(aside)?,
                    Err(StoreError::Busy) => progress = Progress::Busy,
                    Err(error) => return Err(error.into()),
                }
                tracing::debug!(
                    item = item_tag(hash.as_bytes()),
                    "content of an erased project"
                );
            }
        }
        Ok(progress)
    }

    /// Repeats what was done, for a server that does not know it any more.
    async fn tell_past(&self) -> anyhow::Result<()> {
        let (done, unfinished): (Vec<_>, Vec<_>) =
            self.records()?.into_iter().partition(|record| record.done);
        for page in done.chunks(ORDERS_PAGE) {
            let orders = page.iter().map(|record| record.order.clone()).collect();
            let Reply::Noted { unknown } = self.tell_erase(Request::Done { orders }).await? else {
                bail!("unexpected answer about the erased projects");
            };
            for record in page.iter().filter(|r| unknown.contains(&r.order.id())) {
                self.tell_gone(&record.files).await?;
            }
        }
        for record in unfinished {
            let order = record.order.id();
            let request = Request::Files { order, after: None };
            if self.tell_erase(request).await? == Reply::Refused {
                // Its project is back as it was: what is still here stays.
                self.tell_gone(&record.files).await?;
                fs::remove_file(self.record_of(order))?;
            }
        }
        Ok(())
    }

    /// The catalog must not count on this depot for what it deleted.
    async fn tell_gone(&self, files: &[(Hash, u64)]) -> anyhow::Result<()> {
        for page in files.chunks(PAGE) {
            let _catalog = self.catalog.lock().await;
            let mut gone = Vec::new();
            for (hash, _) in page {
                if self.store.entry(*hash)?.is_none() {
                    gone.push(*hash);
                }
            }
            if !gone.is_empty() {
                self.tell_erase(Request::Gone { files: gone }).await?;
            }
        }
        self.link.catalog.notify_one();
        Ok(())
    }

    fn record_of(&self, order: Hash) -> PathBuf {
        self.erasures.join(format!("{order}.json"))
    }

    fn read_record(&self, order: Hash) -> anyhow::Result<Option<Record>> {
        match fs::read(self.record_of(order)) {
            Ok(json) => Ok(Some(
                serde_json::from_slice(&json).context("reading an order to erase")?,
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).context("reading an order to erase"),
        }
    }

    fn write_record(&self, record: &Record) -> anyhow::Result<()> {
        banc_platform::fs::ensure_private_dir(&self.erasures)?;
        let path = self.record_of(record.order.id());
        banc_platform::fs::write_private(&path, &serde_json::to_vec(record)?)
            .context("writing an order to erase")
    }

    fn records(&self) -> anyhow::Result<Vec<Record>> {
        let entries = match fs::read_dir(&self.erasures) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut records = Vec::new();
        for entry in entries {
            let order = entry?
                .path()
                .file_name()
                .and_then(|name| name.to_str()?.strip_suffix(".json")?.parse().ok());
            if let Some(order) = order {
                records.extend(self.read_record(order)?);
            }
        }
        Ok(records)
    }
}
