//! Which projects changed, for the notices to the connected workstations.
//!
//! Only the last changes matter: a workstation that reads slowly gets one
//! notice per project, however many files were published meanwhile.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

/// Shortest time between two rounds of notices to a workstation. Someone who
/// publishes a thousand files does not wake up the others a thousand times.
pub const QUIET: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default)]
pub struct ProjectChanges {
    latest: u64,
    projects: BTreeMap<i64, Last>,
}

/// The last change of a project, and the last one by another machine than
/// that: enough to tell anyone whether someone else changed it.
#[derive(Debug, Clone, Copy)]
struct Last {
    machine: i64,
    change: u64,
    by_another: u64,
}

impl ProjectChanges {
    pub fn latest(&self) -> u64 {
        self.latest
    }

    pub fn record(&mut self, project: i64, machine: i64) {
        self.latest += 1;
        let last = self.projects.entry(project).or_insert(Last {
            machine,
            change: 0,
            by_another: 0,
        });
        if last.machine != machine {
            last.by_another = last.change;
            last.machine = machine;
        }
        last.change = self.latest;
    }

    /// The projects that another machine than `reader` changed after `seen`.
    pub fn since(&self, seen: u64, reader: i64) -> Vec<i64> {
        self.projects
            .iter()
            .filter(|(_, last)| {
                let change = if last.machine == reader {
                    last.by_another
                } else {
                    last.change
                };
                change > seen
            })
            .map(|(project, _)| *project)
            .collect()
    }
}

/// The changes after `seen`, not before `quiet_until`. `None` when the server
/// stops. Dropping the future loses nothing.
pub(crate) async fn next(
    changes: &mut watch::Receiver<ProjectChanges>,
    seen: u64,
    quiet_until: Instant,
) -> Option<ProjectChanges> {
    changes.wait_for(|c| c.latest > seen).await.ok()?;
    tokio::time::sleep_until(quiet_until).await;
    Some(changes.borrow_and_update().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_but_the_author_is_told() {
        let mut changes = ProjectChanges::default();
        changes.record(7, 1);
        changes.record(7, 1);
        changes.record(8, 2);
        assert_eq!(changes.since(0, 1), [8]);
        assert_eq!(changes.since(0, 2), [7]);
        assert_eq!(changes.since(0, 3), [7, 8]);
        assert_eq!(changes.since(changes.latest(), 3), [] as [i64; 0]);
    }

    #[test]
    fn a_later_change_by_the_reader_hides_nothing() {
        let mut changes = ProjectChanges::default();
        changes.record(7, 1);
        changes.record(7, 2);
        changes.record(7, 2);
        assert_eq!(changes.since(0, 2), [7], "the change of machine 1");
        assert_eq!(changes.since(1, 2), [] as [i64; 0], "already told");
        changes.record(7, 3);
        changes.record(7, 2);
        assert_eq!(changes.since(3, 2), [7], "the change of machine 3");
    }

    #[tokio::test]
    async fn a_burst_is_one_round_and_an_abandoned_wait_loses_nothing() {
        let sender = watch::Sender::new(ProjectChanges::default());
        let mut receiver = sender.subscribe();
        for _ in 0..50 {
            sender.send_modify(|changes| changes.record(7, 1));
        }
        // Far enough that a slow machine does not reach it.
        let later = Instant::now() + Duration::from_secs(3600);
        let wait = next(&mut receiver, 0, later);
        assert!(tokio::time::timeout(Duration::from_millis(5), wait)
            .await
            .is_err());
        let changes = next(&mut receiver, 0, Instant::now()).await.unwrap();
        assert_eq!(changes.since(0, 2), [7]);
        let wait = next(&mut receiver, changes.latest(), Instant::now());
        assert!(tokio::time::timeout(Duration::from_millis(5), wait)
            .await
            .is_err());
    }
}
