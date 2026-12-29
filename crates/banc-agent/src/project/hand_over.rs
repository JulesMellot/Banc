//! "Publish and shut down": leaves to the others what they need before this
//! workstation is turned off.
//!
//! Every project of the workstation is published, then the proxies and the
//! media go to the cache of the server, whether a depot answers or not: it
//! may be slow. The rushes and the exports never do, and wait for the depot
//! here. Banc only says when the computer can be turned off. It never does
//! it.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use banc_proto::cache::{Amount, Fill, HandOver, Stop};
use banc_proto::local::{CacheFill, Request, Response};
use serde::Serialize;

use super::{ask, folder_of, list, sync, Options, Progress, ProjectError, Result};

/// Another synchronization of the same project ends first.
const RETRY: Duration = Duration::from_secs(2);
const WAIT: Duration = Duration::from_secs(120);
/// Between two looks at the sending.
const LOOK: Duration = Duration::from_millis(500);

/// Whether the others have what they need without this workstation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The proxies and the media are on the depot or in the cache.
    Ready,
    /// Some files could not be published: they are only here.
    Unpublished,
    /// The server has no cache.
    CacheOff,
    CacheFull,
    /// The server receives too many files at once.
    CacheBusy,
    /// Resolve renders here: nothing leaves meanwhile.
    Rendering,
    /// The sending was cut.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub state: State,
    pub left: HandOver,
    /// To the cache, this time.
    pub sent: Amount,
    /// Projects with files that could not be published.
    pub unpublished: Vec<String>,
}

/// Where a workstation stands once everything was tried.
fn state(left: &HandOver, stopped: Option<Stop>, unpublished: bool) -> State {
    if unpublished {
        return State::Unpublished;
    }
    if left.waiting.files == 0 {
        return State::Ready;
    }
    match stopped {
        _ if !left.cache => State::CacheOff,
        Some(Stop::Off) => State::CacheOff,
        Some(Stop::Full) => State::CacheFull,
        Some(Stop::Busy) => State::CacheBusy,
        Some(Stop::Rendering) => State::Rendering,
        _ => State::Interrupted,
    }
}

pub async fn hand_over(
    socket: &Path,
    volume: &Path,
    options: &Options,
    mut progress: impl FnMut(Progress),
) -> Result<Report> {
    let options = Options {
        publish_only: true,
        ..options.clone()
    };
    let mut unpublished = BTreeSet::new();
    for project in list(socket).await? {
        // An erased one takes nothing any more: its files are the user's.
        // Never opened on this workstation: nothing of it is only here.
        if project.erased || !folder_of(volume, &project.name)?.is_dir() {
            continue;
        }
        let start = Instant::now();
        let report = loop {
            match sync(socket, volume, &project, &options, &mut progress).await {
                Err(error) if error.code == "project_syncing" && start.elapsed() < WAIT => {
                    tokio::time::sleep(RETRY).await;
                }
                result => break result,
            }
        };
        match report {
            // The rushes held back are only here too.
            Ok(report) if report.issues.is_empty() && report.held == 0 => {}
            // The window names the project, and shows its files there.
            Ok(_) => {
                unpublished.insert(project.name);
            }
            Err(error) if error.code == "agent_unreachable" => return Err(error),
            Err(error) => {
                tracing::warn!(name: "project_sync_failed", "publishing before this machine stops: {error}");
                unpublished.insert(project.name);
            }
        }
    }

    let total = standing(socket).await?.waiting.files;
    let everything = Some(CacheFill::Everything);
    let mut fill = look(socket, everything).await?;
    while fill.running {
        progress(Progress {
            frees: false,
            done: usize::try_from(fill.sent.files).unwrap_or(usize::MAX),
            total: usize::try_from(total.max(fill.sent.files)).unwrap_or(usize::MAX),
            path: String::new(),
        });
        tokio::time::sleep(LOOK).await;
        fill = look(socket, None).await?;
        // One that ran already may have stopped for a depot before it heard
        // that everything has to go.
        if !fill.running && fill.stopped == Some(Stop::DepotReachable) {
            fill = look(socket, everything).await?;
        }
    }
    let left = standing(socket).await?;
    Ok(Report {
        state: state(&left, fill.stopped, !unpublished.is_empty()),
        left,
        sent: fill.sent,
        unpublished: unpublished.into_iter().collect(),
    })
}

async fn standing(socket: &Path) -> Result<HandOver> {
    match ask(socket, &Request::HandOver).await? {
        Response::HandOver { standing } => Ok(standing),
        _ => Err(ProjectError::unexpected()),
    }
}

async fn look(socket: &Path, start: Option<CacheFill>) -> Result<Fill> {
    match ask(socket, &Request::FillCache { start }).await? {
        Response::FillCache { fill } => Ok(fill),
        _ => Err(ProjectError::unexpected()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workstation_can_stop_only_when_the_others_have_everything() {
        let amount = |files| Amount { files, bytes: 7 };
        let left = |cache, waiting, for_depot| HandOver {
            cache,
            waiting: amount(waiting),
            for_depot: amount(for_depot),
            ..HandOver::default()
        };
        // The rushes wait for the depot whatever happens: the report says it.
        assert_eq!(state(&left(true, 0, 3), None, false), State::Ready);
        assert_eq!(
            state(&left(false, 0, 0), Some(Stop::Off), false),
            State::Ready
        );
        assert_eq!(state(&left(true, 0, 0), None, true), State::Unpublished);
        assert_eq!(
            state(&left(false, 1, 0), Some(Stop::Off), false),
            State::CacheOff
        );
        for (stopped, expected) in [
            (Some(Stop::Full), State::CacheFull),
            (Some(Stop::Busy), State::CacheBusy),
            (Some(Stop::Rendering), State::Rendering),
            (Some(Stop::Unreachable), State::Interrupted),
            (Some(Stop::DepotReachable), State::Interrupted),
            (None, State::Interrupted),
        ] {
            assert_eq!(state(&left(true, 1, 0), stopped, false), expected);
        }
    }
}
