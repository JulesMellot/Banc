//! When to synchronize which project: pure decisions, without a clock, a
//! disk or a process.
//!
//! While Resolve is closed, only news of the server starts something, and the
//! end of Resolve. No round, and a few tries at most, except for the files
//! that have to go and wait for the depot.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// While Resolve is open, every project at least this often.
pub const EVERY: Duration = Duration::from_secs(300);
/// Changes this close to each other make one synchronization.
pub const GATHER: Duration = Duration::from_secs(3);
/// Projects synchronized at the same time: a long transfer in one does not
/// hold up the other.
const PARALLEL: usize = 2;
const FIRST_RETRY: Duration = Duration::from_secs(15);
/// Attempts to do a synchronization while Resolve is closed.
const LAST_TRIES: u32 = 5;
/// Between two tries to free files that wait for the depot, or for Resolve to
/// close: from the first to the last.
const FIRST_WAIT: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(1800);

/// The projects to look at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    pub all: bool,
    pub projects: BTreeSet<i64>,
}

impl Wanted {
    pub fn includes(&self, project: i64) -> bool {
        self.all || self.projects.contains(&project)
    }
}

/// How a synchronization ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    /// It went to its end, but left files for later: still being written,
    /// or without a source.
    Partial,
    /// All that could be done now is done. Files that this workstation does
    /// not keep wait for the depot to prove that it has them.
    Waiting,
    /// It could not start or was cut: someone else is synchronizing this
    /// project, the agent or the server does not answer.
    Failed,
}

#[derive(Debug, Default)]
pub struct Plan {
    open: bool,
    wanted: Wanted,
    due: Option<Instant>,
    round: Option<Instant>,
    /// When every project was last looked at.
    looked: Option<Instant>,
    /// Failed attempts to find out which projects are here.
    failed_looks: u32,
    /// Waiting for their turn. A project that also runs goes again after.
    ready: BTreeSet<i64>,
    running: BTreeSet<i64>,
    retries: BTreeMap<i64, Retry>,
}

#[derive(Debug, Default)]
struct Retry {
    tries: u32,
    at: Option<Instant>,
    /// After [`Outcome::Waiting`], tried again for as long as it takes.
    waits: bool,
}

fn doubled(first: Duration, tries: u32, longest: Duration) -> Duration {
    (first * 2u32.saturating_pow(tries.saturating_sub(1).min(8))).min(longest)
}

fn retry_after(tries: u32) -> Duration {
    doubled(FIRST_RETRY, tries, EVERY)
}

impl Plan {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Resolve was seen open or closed.
    pub fn resolve(&mut self, open: bool, now: Instant) {
        if open == self.open {
            return;
        }
        self.open = open;
        // Files that waited may go now, and are looked at like the others.
        self.retries.clear();
        self.failed_looks = 0;
        self.wanted.all = true;
        // At the end nothing more is to be gathered.
        self.due = Some(if open { now + GATHER } else { now });
        self.round = open.then_some(now + EVERY);
    }

    /// Someone else changed these projects. `None`: any of them, as after a
    /// connection to the server.
    pub fn changed(&mut self, projects: Option<Vec<i64>>, now: Instant) {
        let mut at = now + GATHER;
        match projects {
            Some(projects) if projects.is_empty() => return,
            Some(projects) => self.wanted.projects.extend(projects),
            None => {
                self.wanted.all = true;
                // A network that comes and goes is no reason to look at
                // everything each time.
                if let (false, Some(looked)) = (self.open, self.looked) {
                    at = at.max(looked + EVERY);
                }
            }
        }
        // From the first change: a steady flow does not put it off.
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// When [`Plan::take`] will have something.
    pub fn wake(&self) -> Option<Instant> {
        let retries = self.retries.values().filter_map(|retry| retry.at);
        retries.chain(self.due).chain(self.round).min()
    }

    /// What is due. The caller answers with [`Plan::found`] or
    /// [`Plan::not_found`].
    pub fn take(&mut self, now: Instant) -> Option<Wanted> {
        let reached = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        for (project, retry) in &mut self.retries {
            if reached(retry.at) {
                retry.at = None;
                self.wanted.projects.insert(*project);
                self.due = Some(now);
            }
        }
        if reached(self.round) {
            self.round = Some(now + EVERY);
            self.wanted.all = true;
            self.due = Some(now);
        }
        if !reached(self.due) {
            return None;
        }
        self.due = None;
        if self.wanted.all {
            self.looked = Some(now);
        }
        Some(std::mem::take(&mut self.wanted))
    }

    /// The projects of the last [`Plan::take`] that are on this workstation.
    pub fn found(&mut self, projects: impl IntoIterator<Item = i64>) {
        self.failed_looks = 0;
        self.ready.extend(projects);
    }

    /// Nobody could tell which projects are here.
    pub fn not_found(&mut self, wanted: Wanted, now: Instant) {
        self.failed_looks += 1;
        if !self.open && self.failed_looks >= LAST_TRIES {
            return;
        }
        self.wanted.all |= wanted.all;
        self.wanted.projects.extend(wanted.projects);
        self.due = Some(now + retry_after(self.failed_looks));
    }

    /// The next project to synchronize now. Never one that is running.
    pub fn start(&mut self) -> Option<i64> {
        if self.running.len() >= PARALLEL {
            return None;
        }
        let project = *self.ready.difference(&self.running).next()?;
        self.ready.remove(&project);
        self.running.insert(project);
        if let Some(retry) = self.retries.get_mut(&project) {
            retry.at = None;
        }
        Some(project)
    }

    pub fn finished(&mut self, project: i64, outcome: Outcome, now: Instant) {
        self.running.remove(&project);
        let waits = outcome == Outcome::Waiting;
        let last = self.retries.get(&project);
        let tries = last.map_or(0, |r| if r.waits == waits { r.tries } else { 0 }) + 1;
        let again = match outcome {
            Outcome::Complete => false,
            Outcome::Partial | Outcome::Failed => self.open || tries < LAST_TRIES,
            Outcome::Waiting => true,
        };
        if again {
            let after = if waits {
                doubled(FIRST_WAIT, tries, LONGEST_WAIT)
            } else {
                retry_after(tries)
            };
            let at = Some(now + after);
            self.retries.insert(project, Retry { tries, at, waits });
        } else {
            self.retries.remove(&project);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: i64 = 1;
    const CLIP: i64 = 2;

    /// Takes what is due at `now`, with both projects on the workstation.
    fn look(plan: &mut Plan, now: Instant) -> Vec<i64> {
        let Some(wanted) = plan.take(now) else {
            return Vec::new();
        };
        let here = [FILM, CLIP].into_iter().filter(|id| wanted.includes(*id));
        plan.found(here);
        std::iter::from_fn(|| plan.start()).collect()
    }

    /// Resolve open for a while, both projects up to date.
    fn at_work(now: Instant) -> Plan {
        let mut plan = Plan::default();
        plan.resolve(true, now);
        assert_eq!(look(&mut plan, now + GATHER), [FILM, CLIP]);
        plan.finished(FILM, Outcome::Complete, now + GATHER);
        plan.finished(CLIP, Outcome::Complete, now + GATHER);
        plan
    }

    #[test]
    fn without_news_nothing_happens_while_resolve_is_closed() {
        let now = Instant::now();
        let mut plan = Plan::default();
        plan.resolve(false, now);
        plan.changed(Some(vec![]), now);
        assert_eq!(plan.wake(), None);
        assert_eq!(plan.take(now + EVERY * 10), None);
    }

    #[test]
    fn a_notice_is_enough_while_resolve_is_closed() {
        let now = Instant::now();
        let mut plan = Plan::default();
        // The workstation was just connected.
        plan.changed(None, now);
        assert_eq!(look(&mut plan, now + GATHER), [FILM, CLIP]);
        plan.finished(FILM, Outcome::Complete, now);
        plan.finished(CLIP, Outcome::Complete, now);
        assert_eq!(plan.wake(), None, "then nothing, and no round");

        let later = now + EVERY * 3;
        plan.changed(Some(vec![FILM]), later);
        assert_eq!(look(&mut plan, later + GATHER), [FILM]);
        plan.finished(FILM, Outcome::Complete, later);
        assert_eq!(plan.wake(), None);
    }

    #[test]
    fn a_network_that_comes_and_goes_does_not_look_at_everything_each_time() {
        let start = Instant::now();
        let mut plan = Plan::default();
        plan.changed(None, start);
        let now = start + GATHER;
        assert_eq!(look(&mut plan, now), [FILM, CLIP]);
        plan.finished(FILM, Outcome::Complete, now);
        plan.finished(CLIP, Outcome::Complete, now);
        plan.changed(None, now);
        assert_eq!(plan.wake(), Some(now + EVERY));
        // A notice does not wait for that.
        plan.changed(Some(vec![FILM]), now);
        assert_eq!(plan.wake(), Some(now + GATHER));
        assert_eq!(look(&mut plan, now + GATHER), [FILM, CLIP], "both at once");
    }

    #[test]
    fn a_file_left_while_resolve_is_closed_is_tried_a_few_times() {
        let mut now = Instant::now();
        let mut plan = Plan::default();
        plan.changed(Some(vec![FILM]), now);
        let mut runs = 0;
        while let Some(wake) = plan.wake() {
            now = wake;
            assert_eq!(look(&mut plan, now), [FILM]);
            plan.finished(FILM, Outcome::Partial, now);
            runs += 1;
        }
        assert_eq!(runs, LAST_TRIES);
    }

    #[test]
    fn files_that_have_to_go_wait_for_the_depot() {
        let mut now = Instant::now();
        let mut plan = Plan::default();
        plan.changed(Some(vec![FILM]), now);
        now += GATHER;
        // Tries of another kind do not count.
        assert_eq!(look(&mut plan, now), [FILM]);
        plan.finished(FILM, Outcome::Failed, now);
        now = plan.wake().unwrap();
        let mut waits = Vec::new();
        for _ in 0..8 {
            assert_eq!(look(&mut plan, now), [FILM]);
            plan.finished(FILM, Outcome::Waiting, now);
            let wake = plan.wake().unwrap();
            waits.push((wake - now).as_secs() / 60);
            now = wake;
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
        // Resolve closes: at once, from the start.
        plan.resolve(true, now);
        plan.resolve(false, now);
        assert_eq!(look(&mut plan, now), [FILM, CLIP]);
        plan.finished(FILM, Outcome::Complete, now);
        plan.finished(CLIP, Outcome::Complete, now);
        assert_eq!(plan.wake(), None);
    }

    #[test]
    fn opening_every_five_minutes_and_closing() {
        let now = Instant::now();
        let mut plan = at_work(now);
        assert_eq!(plan.wake(), Some(now + EVERY));
        assert_eq!(look(&mut plan, now + EVERY / 2), [] as [i64; 0]);
        assert_eq!(look(&mut plan, now + EVERY), [FILM, CLIP]);
        plan.finished(FILM, Outcome::Complete, now + EVERY);
        plan.finished(CLIP, Outcome::Complete, now + EVERY);
        assert_eq!(plan.wake(), Some(now + EVERY * 2));

        let end = now + EVERY + GATHER;
        plan.resolve(false, end);
        assert_eq!(look(&mut plan, end), [FILM, CLIP], "one last time");
        plan.finished(FILM, Outcome::Complete, end);
        plan.finished(CLIP, Outcome::Complete, end);
        assert_eq!(plan.wake(), None, "then nothing");
    }

    #[test]
    fn close_changes_make_one_run() {
        let start = Instant::now();
        let mut plan = at_work(start);
        let now = start + GATHER * 2;
        plan.changed(Some(vec![FILM]), now);
        plan.changed(Some(vec![FILM]), now + GATHER / 2);
        assert_eq!(plan.wake(), Some(now + GATHER), "not put off");
        assert_eq!(look(&mut plan, now + GATHER), [FILM]);
        plan.finished(FILM, Outcome::Complete, now + GATHER);
        assert_eq!(plan.wake(), Some(start + EVERY));
        plan.changed(Some(vec![]), now + GATHER);
        assert_eq!(plan.wake(), Some(start + EVERY), "a wait without news");
    }

    #[test]
    fn a_notice_during_a_run_makes_another_one_after_it() {
        let start = Instant::now();
        let mut plan = at_work(start);
        plan.changed(Some(vec![FILM]), start);
        let now = start + GATHER;
        assert_eq!(look(&mut plan, now), [FILM]);
        plan.changed(Some(vec![FILM]), now);
        let later = now + GATHER;
        assert_eq!(look(&mut plan, later), [] as [i64; 0], "never two at once");
        plan.finished(FILM, Outcome::Complete, later);
        assert_eq!(plan.start(), Some(FILM));
        assert_eq!(plan.start(), None);
    }

    #[test]
    fn closing_during_a_run_makes_the_last_one_after_it() {
        let start = Instant::now();
        let mut plan = at_work(start);
        plan.changed(Some(vec![FILM]), start);
        let now = start + GATHER;
        assert_eq!(look(&mut plan, now), [FILM]);
        plan.resolve(false, now);
        assert_eq!(look(&mut plan, now), [CLIP]);
        plan.finished(FILM, Outcome::Complete, now);
        assert_eq!(plan.start(), Some(FILM));
    }

    #[test]
    fn what_is_left_is_tried_again_less_and_less_often() {
        let start = Instant::now();
        let mut plan = at_work(start);
        plan.round = None;
        plan.changed(Some(vec![FILM]), start);
        let mut now = start + GATHER;
        let mut waits = Vec::new();
        for _ in 0..7 {
            assert_eq!(look(&mut plan, now), [FILM]);
            plan.finished(FILM, Outcome::Partial, now);
            let wake = plan.wake().unwrap();
            waits.push((wake - now).as_secs());
            now = wake;
        }
        assert_eq!(waits, [15, 30, 60, 120, 240, 300, 300]);
        assert_eq!(look(&mut plan, now), [FILM]);
        plan.finished(FILM, Outcome::Complete, now);
        assert_eq!(plan.wake(), None);
        plan.changed(Some(vec![FILM]), now);
        now += GATHER;
        assert_eq!(look(&mut plan, now), [FILM]);
        plan.finished(FILM, Outcome::Failed, now);
        assert_eq!(plan.wake(), Some(now + FIRST_RETRY), "from the start");
    }

    #[test]
    fn the_last_run_gives_up_in_the_end() {
        let start = Instant::now();
        let mut plan = at_work(start);
        let mut now = start + GATHER;
        plan.resolve(false, now);
        // The server does not even answer which projects exist.
        let wanted = plan.take(now).unwrap();
        plan.not_found(wanted, now);
        now = plan.wake().unwrap();
        assert_eq!(look(&mut plan, now), [FILM, CLIP]);
        plan.finished(CLIP, Outcome::Complete, now);
        let mut runs = 1;
        loop {
            plan.finished(FILM, Outcome::Failed, now);
            let Some(wake) = plan.wake() else { break };
            now = wake;
            assert_eq!(look(&mut plan, now), [FILM]);
            runs += 1;
        }
        assert_eq!(runs, LAST_TRIES);

        plan.resolve(true, now);
        plan.resolve(false, now);
        for _ in 0..LAST_TRIES {
            let wanted = plan.take(now).unwrap();
            plan.not_found(wanted, now);
            now = plan.wake().unwrap_or(now);
        }
        assert_eq!(plan.wake(), None);
    }

    #[test]
    fn two_projects_at_a_time() {
        let now = Instant::now();
        let mut plan = Plan::default();
        plan.resolve(true, now);
        plan.take(now + GATHER).unwrap();
        plan.found([1, 2, 3]);
        assert_eq!((plan.start(), plan.start()), (Some(1), Some(2)));
        assert_eq!(plan.start(), None);
        plan.finished(2, Outcome::Complete, now);
        assert_eq!(plan.start(), Some(3));
    }
}
