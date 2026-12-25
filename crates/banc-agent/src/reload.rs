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

/// Whether cutting the service for a few seconds disturbs nothing.
fn is_quiet(shared: &Shared, program: &Path) -> bool {
    let updating = shared.update.as_ref().is_some_and(|update| {
        matches!(
            update.status().phase,
            UpdatePhase::Downloading | UpdatePhase::WaitingForResolve | UpdatePhase::Installing
        )
    });
    let files = lock(&shared.files).clone();
    !updating
        && !update::is_in_progress(program)
        && !shared.resolve.is_installing()
        // Held while packages are looked at and installed.
        && shared.resolve.work.try_lock().is_ok()
        && !*lock(&shared.enrolling)
        && shared.usage.is_over(SINCE_USED)
        && files.is_none_or(|files| files.is_calm())
        // Last, it reads the list of the processes.
        && !(shared.resolve_open)()
}

/// Returns once `quiet` said yes enough times in a row.
async fn wait_for_calm(every: Duration, mut quiet: impl FnMut() -> bool) {
    let mut calm = 0;
    while calm < CALM {
        tokio::time::sleep(every).await;
        calm = if quiet() { calm + 1 } else { 0 };
    }
}

/// `false` if this version already tried here. Written first: a reload that
/// does not help must not start again at each start of the service.
fn first_try(state_dir: &Path, version: &str) -> bool {
    let file = state_dir.join(TRIED);
    let tried = std::fs::read_to_string(&file).is_ok_and(|text| text.trim() == version);
    !tried && std::fs::write(file, version).is_ok()
}

pub(crate) async fn run(shared: Arc<Shared>, program: &Path) {
    let needed = tokio::task::spawn_blocking(banc_platform::service::needs_reload);
    if !needed.await.unwrap_or(false) {
        return;
    }
    tracing::info!("the service waits for a quiet moment to run at full speed");
    wait_for_calm(update::test_interval().unwrap_or(EVERY), || {
        is_quiet(&shared, program)
    })
    .await;
    if !first_try(&shared.state_dir, banc_proto::VERSION) {
        return;
    }
    if let Err(error) = banc_platform::service::launch_reload(program, &[COMMAND.into()]) {
        tracing::warn!(name: "service_reload_failed", "loading the service again: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn calm_must_last() {
        let answers = [true, true, false, true, false, true, true, true];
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
        assert!(first_try(tmp.path(), "1.0.0"));
        assert!(!first_try(tmp.path(), "1.0.0"));
        assert!(first_try(tmp.path(), "1.0.1"));
        assert!(!first_try(&tmp.path().join("missing"), "1.0.1"));
    }
}
