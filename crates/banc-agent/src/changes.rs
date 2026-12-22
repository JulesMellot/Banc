//! The notices of the server about projects, kept for the session helper.
//!
//! The service only repeats them: it starts nothing. A caller of
//! [`Request::NextChange`](banc_proto::local::Request::NextChange) learns the
//! numbers of the projects, which any local user can already list.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::Duration;

use banc_proto::local::{Position, Response};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::{watch, Semaphore};

/// Local callers waiting at the same time: one session helper per open
/// session, and some room.
const WAITERS: usize = 8;
/// Beyond this many projects, "any of them" is a good enough answer.
const REMEMBERED: usize = 1024;

pub struct Changes {
    run: u64,
    state: watch::Sender<State>,
    waiters: Semaphore,
}

#[derive(Debug, Default)]
struct State {
    latest: u64,
    /// When all of them may have changed.
    any: u64,
    projects: BTreeMap<i64, u64>,
    stopping: bool,
}

impl State {
    /// What changed after `seen`. `None`: any project.
    fn since(&self, seen: u64) -> Option<Vec<i64>> {
        (self.any <= seen).then(|| {
            let changed = self.projects.iter().filter(|(_, change)| **change > seen);
            changed.map(|(project, _)| *project).collect()
        })
    }
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            run: RandomState::new().build_hasher().finish(),
            state: watch::Sender::default(),
            waiters: Semaphore::new(WAITERS),
        }
    }
}

impl Changes {
    pub fn project(&self, project: i64) {
        self.state.send_modify(|state| {
            state.latest += 1;
            if state.projects.len() >= REMEMBERED {
                state.projects.clear();
                state.any = state.latest;
            } else {
                state.projects.insert(project, state.latest);
            }
        });
    }

    /// Just connected to the server: the notices sent before are lost.
    pub fn any(&self) {
        self.state.send_modify(|state| {
            state.latest += 1;
            state.any = state.latest;
            state.projects.clear();
        });
    }

    /// Answers the callers: the agent stops.
    pub fn stop(&self) {
        self.state.send_modify(|state| state.stopping = true);
    }

    /// The answer to a local caller, `None` if it left. `caller` is only
    /// read to notice that.
    pub async fn next(
        &self,
        after: Option<Position>,
        limit: Duration,
        caller: &mut (impl AsyncRead + Unpin),
    ) -> Option<Response> {
        let Ok(_slot) = self.waiters.try_acquire() else {
            return Some(Response::Error {
                code: "busy".to_owned(),
                message: "too many programs wait for a change".to_owned(),
            });
        };
        let seen = after.filter(|after| after.run == self.run);
        if let Some(seen) = seen {
            let mut state = self.state.subscribe();
            let mut unexpected = [0];
            tokio::select! {
                _ = state.wait_for(|state| state.latest > seen.change || state.stopping) => {}
                () = tokio::time::sleep(limit) => {}
                // Closed, or something else than waiting.
                _ = caller.read(&mut unexpected) => return None,
            }
        }
        let state = self.state.borrow();
        Some(Response::Changes {
            position: Position {
                run: self.run,
                change: state.latest,
            },
            projects: seen.and_then(|seen| state.since(seen.change)),
        })
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;

    const SOON: Duration = Duration::from_millis(20);

    async fn next(changes: &Changes, after: Option<Position>) -> (Position, Option<Vec<i64>>) {
        let (_client, mut caller) = duplex(8);
        match changes.next(after, SOON, &mut caller).await {
            Some(Response::Changes { position, projects }) => (position, projects),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn changes_between_two_requests_are_not_lost() {
        let changes = Changes::default();
        let (start, projects) = next(&changes, None).await;
        assert_eq!(projects, None, "a new caller knows nothing");
        changes.project(4);
        changes.project(9);
        changes.project(4);
        let (then, projects) = next(&changes, Some(start)).await;
        assert_eq!(projects, Some(vec![4, 9]));
        assert_eq!(next(&changes, Some(then)).await, (then, Some(vec![])));
        changes.project(9);
        assert_eq!(next(&changes, Some(then)).await.1, Some(vec![9]));
    }

    #[tokio::test]
    async fn after_a_cut_or_a_restart_anything_may_have_changed() {
        let changes = Changes::default();
        let (start, _) = next(&changes, None).await;
        changes.project(4);
        changes.any();
        changes.project(5);
        let (then, projects) = next(&changes, Some(start)).await;
        assert_eq!(projects, None);
        assert_eq!(next(&changes, Some(then)).await.1, Some(vec![]));
        // The numbers of another agent mean nothing here.
        assert_eq!(next(&Changes::default(), Some(then)).await.1, None);
    }

    #[tokio::test]
    async fn the_memory_is_bounded() {
        let changes = Changes::default();
        let (start, _) = next(&changes, None).await;
        for project in 0..5_000 {
            changes.project(project);
        }
        assert!(changes.state.borrow().projects.len() <= REMEMBERED);
        assert_eq!(next(&changes, Some(start)).await.1, None);
    }

    #[tokio::test]
    async fn waiting_callers_are_counted_and_released_when_they_leave() {
        let changes = Changes::default();
        let (start, _) = next(&changes, None).await;
        let mut pipes: Vec<_> = (0..WAITERS).map(|_| duplex(8)).collect();
        let long = Duration::from_secs(60);
        {
            let mut waits: Vec<_> = pipes
                .iter_mut()
                .map(|(_, caller)| Box::pin(changes.next(Some(start), long, caller)))
                .collect();
            for wait in &mut waits {
                assert!(tokio::time::timeout(Duration::from_millis(1), wait)
                    .await
                    .is_err());
            }
            let (_client, mut caller) = duplex(8);
            let refused = changes.next(Some(start), long, &mut caller).await;
            assert!(matches!(refused, Some(Response::Error { code, .. }) if code == "busy"));
        }
        let (client, mut caller) = duplex(8);
        drop(client);
        assert!(changes.next(Some(start), long, &mut caller).await.is_none());
        assert_eq!(changes.waiters.available_permits(), WAITERS);
    }

    #[tokio::test]
    async fn a_stopping_agent_answers_at_once() {
        let changes = Changes::default();
        let (start, _) = next(&changes, None).await;
        let (_client, mut caller) = duplex(8);
        let wait = changes.next(Some(start), Duration::from_secs(60), &mut caller);
        let (answer, ()) = tokio::join!(wait, async { changes.stop() });
        assert!(answer.is_some());
    }
}
