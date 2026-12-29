//! A Mac updated from a version that asked launchd for a slow service: the
//! file is right since, but launchd keeps the old one until the job is loaded
//! again, and a Mac can stay on for weeks.
//!
//! The service has itself taken out and brought back, once, by a job of its
//! own (`banc_platform::service::reload`), when nobody would notice. Nothing
//! runs here on a machine that does not need it.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use banc_proto::local::{Request, UpdatePhase};
use tokio::time::Instant;

use crate::{lock, update, Shared};

/// The argument that makes the agent reload its service.
pub const COMMAND: &str = "service-reload";
/// The version of Banc that tried: once each, whatever came out of it.
const TRIED: &str = "service-reload";
const EVERY: Duration = Duration::from_secs(60);
/// Quiet looks in a row before the service is cut: a synchronization rests
/// between two files.
const CALM: u32 = 3;
/// How long after the last request of a person's program.
const SINCE_USED: Duration = Duration::from_secs(300);

/// The requests of the programs of this machine, those that only wait or ask
/// for news aside.
#[derive(Debug, Default)]
pub(crate) struct Usage {
    running: AtomicUsize,
    last: Mutex<Option<Instant>>,
}

pub(crate) struct InUse<'a>(&'a Usage);

impl Usage {
    /// Until the value is dropped. `None` for a request that repeats by
    /// itself all day.
    pub fn start(&self, request: &Request) -> Option<InUse<'_>> {
        let idle = matches!(
            request,
            Request::Status
                | Request::Diagnostics { .. }
                | Request::NextChange { .. }
                | Request::NextRender { .. }
                | Request::NextNews { .. }
                | Request::News { .. }
        );
        (!idle).then(|| {
            self.running.fetch_add(1, Ordering::Relaxed);
            InUse(self)
        })
    }

    fn is_over(&self, since: Duration) -> bool {
        self.running.load(Ordering::Relaxed) == 0
            && lock(&self.last).is_none_or(|last| last.elapsed() >= since)
    }
}

impl Drop for InUse<'_> {
    fn drop(&mut self) {
        *lock(&self.0.last) = Some(Instant::now());
        self.0.running.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Why cutting the service for a few seconds would disturb something, or
/// `None`.
fn busy_with(shared: &Shared, program: &Path) -> Option<&'static str> {
    let updating = shared.update.as_ref().is_some_and(|update| {
        matches!(
            update.status().phase,
            UpdatePhase::Downloading | UpdatePhase::WaitingForResolve | UpdatePhase::Installing
        )
    });
    let files = lock(&shared.files).clone();
    if updating || update::is_in_progress(program) {
        Some("an update")
    } else if shared.resolve.is_installing() {
        Some("the installation of Resolve")
    } else if shared.resolve.work.try_lock().is_err() {
        Some("the packages")
    } else if *lock(&shared.enrolling) {
        Some("the enrollment")
    } else if !shared.usage.is_over(SINCE_USED) {
        Some("a program of Banc")
    } else if files.is_some_and(|files| !files.is_calm()) {
        Some("the transfers")
    } else if (shared.resolve_open)() {
        // Last, it reads the list of the processes.
        Some("Resolve")
    } else {
        None
    }
}

/// Returns once `busy` gave no reason enough times in a row. Says each new
/// reason once: this may last for days.
async fn wait_for_calm(every: Duration, mut busy: impl FnMut() -> Option<&'static str>) {
    let mut calm = 0;
    let mut said = None;
    while calm < CALM {
        tokio::time::sleep(every).await;
        let reason = busy();
        calm = if reason.is_none() { calm + 1 } else { 0 };
        if reason.is_some() && reason != said {
            tracing::info!(
                "the service keeps running slowly for now, because of {}",
                reason.unwrap_or_default()
            );
            said = reason;
        }
    }
}

/// `false` if this version already tried here. Written first: a reload that
/// does not help must not start again at each start of the service.
fn first_try(state_dir: &Path, version: &str) -> std::io::Result<bool> {
    let file = state_dir.join(TRIED);
    if std::fs::read_to_string(&file).is_ok_and(|text| text.trim() == version) {
        return Ok(false);
    }
    // Creates the folder: a machine that never joined a team has none.
    banc_platform::fs::write_private(&file, version.as_bytes())?;
    Ok(true)
}

pub(crate) async fn run(shared: Arc<Shared>, program: &Path) {
    let needed = tokio::task::spawn_blocking(banc_platform::service::needs_reload);
    if !needed.await.unwrap_or(false) {
        return;
    }
    tracing::info!("the service waits for a quiet moment to run at full speed");
    wait_for_calm(update::test_interval().unwrap_or(EVERY), || {
        busy_with(&shared, program)
    })
    .await;
    let slow = "the service stays slow until this Mac restarts";
    match first_try(&shared.state_dir, banc_proto::VERSION) {
        Ok(true) => {}
        Ok(false) => {
            tracing::info!("this version already tried to load the service again: {slow}");
            return;
        }
        Err(error) => {
            tracing::warn!(name: "service_reload_failed", "writing that the service is loaded again: {error}, {slow}");
            return;
        }
    }
    tracing::info!("loading the service again");
    if let Err(error) = banc_platform::service::launch_reload(program, &[COMMAND.into()]) {
        tracing::warn!(name: "service_reload_failed", "loading the service again: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn calm_must_last() {
        let busy = Some("Resolve");
        let answers = [None, None, busy, None, busy, None, None, None];
        let mut looks = 0;
        let started = Instant::now();
        wait_for_calm(EVERY, || {
            looks += 1;
            answers[looks - 1]
        })
        .await;
        assert_eq!(looks, answers.len());
        assert_eq!(started.elapsed(), EVERY * 8);
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_at_work_counts_until_a_while_after() {
        let usage = Usage::default();
        assert!(usage.is_over(SINCE_USED));
        assert!(usage.start(&Request::Status).is_none());
        let work = usage.start(&Request::Disks);
        tokio::time::advance(SINCE_USED * 2).await;
        assert!(!usage.is_over(SINCE_USED), "still running");
        drop(work);
        assert!(!usage.is_over(SINCE_USED));
        tokio::time::advance(SINCE_USED).await;
        assert!(usage.is_over(SINCE_USED));
    }

    #[test]
    fn once_per_version() {
        let tmp = tempfile::tempdir().unwrap();
        // Not there yet on a machine that never joined a team.
        let dir = tmp.path().join("Banc");
        assert!(first_try(&dir, "1.0.0").unwrap());
        assert!(!first_try(&dir, "1.0.0").unwrap());
        assert!(first_try(&dir, "1.0.1").unwrap());
        // Without a trace, it would start again and again: not at all then.
        let file = tmp.path().join("file");
        std::fs::write(&file, b"").unwrap();
        assert!(first_try(&file, "1.0.1").is_err());
    }
}
