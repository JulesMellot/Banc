use banc_proto::project::{self, Reply as ProjectReply};
use banc_proto::render::{Obstacle, RENEW_EVERY};

use super::*;
use crate::projects::tests::{key, Team as Studio, NOW};

const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;
const FARM: u8 = 4;

const FREE: Offer = Offer {
    idle: true,
    for_others: true,
};

/// Paul, Léa and a render machine, all connected, with the same Resolve. The
/// project has a version 1.
struct Queue {
    studio: Studio,
    board: Board,
    start: Instant,
    /// Seconds since the start, on the clock that only goes forward.
    elapsed: u64,
    date: i64,
    offline: Vec<u8>,
    /// Whether the last request, or look, was to be announced.
    notice: bool,
}

impl Queue {
    fn new() -> Self {
        let mut studio = Studio::new();
        studio
            .db
            .execute(
                "INSERT INTO machines (id, name, public_key, os, arch, role, user_name,
                 person_role, enrolled_at, agent_version)
                 VALUES (4, 'Farm', ?1, 'linux', 'x86_64', 'render', 'Farm', 'editor', 0, '0.0.0')",
                [key(FARM).as_bytes()],
            )
            .unwrap();
        studio
            .db
            .execute("UPDATE machines SET resolve_version = '21.1'", [])
            .unwrap();
        let hash = studio.announce(PAUL, b"version 1");
        let request = project::Request::PublishVersion {
            project: studio.project,
            hash,
            base: None,
            comment: String::new(),
        };
        let reply = studio.ask(PAUL, request);
        assert!(matches!(reply, ProjectReply::Published { .. }));
        Self {
            studio,
            board: Board::default(),
            start: Instant::now(),
            elapsed: 0,
            date: NOW,
            offline: Vec::new(),
            notice: false,
        }
    }

    fn now(&self) -> Moment {
        Moment {
            date: self.date,
            steady: self.start + Duration::from_secs(self.elapsed),
        }
    }

    fn wait(&mut self, time: Duration) {
        self.elapsed += time.as_secs();
        self.date += time.as_secs() as i64;
    }

    fn send(&mut self, who: u8, request: Request) -> Reply {
        let machine = store::active_machine(&self.studio.db, &key(who))
            .unwrap()
            .unwrap();
        let offline: Vec<_> = self.offline.iter().map(|seed| key(*seed)).collect();
        let context = Context {
            board: &self.board,
            manifest: 0,
            held: false,
            connected: &|key| !offline.contains(key),
        };
        let now = self.now();
        let (reply, notice) =
            answer(&mut self.studio.db, &context, &machine, request, now).unwrap();
        self.notice = notice;
        reply
    }

    fn look(&mut self) -> bool {
        let now = self.now();
        tick(&mut self.studio.db, &self.board, now).unwrap()
    }

    fn order(&self) -> Order {
        Order {
            project: self.studio.project,
            version: 1,
            timeline: "Montage".to_owned(),
            preset: "H.264 Master".to_owned(),
            not_before: None,
            own_only: false,
        }
    }

    fn ask(&mut self, who: u8, order: Order) -> i64 {
        job_of(self.send(who, Request::Ask { order })).id
    }

    fn next(&mut self, who: u8) -> Reply {
        self.send(who, Request::Next { offer: FREE })
    }

    /// A job asked by Paul and taken by the render machine.
    fn taken(&mut self) -> Job {
        self.ask(PAUL, self.order());
        job_of(self.next(FARM))
    }

    fn report(&mut self, who: u8, lease: Lease, outcome: Outcome) -> Reply {
        self.send(who, Request::Report { lease, outcome })
    }

    fn job(&mut self, id: i64) -> Job {
        let tx = self.studio.db.transaction().unwrap();
        job(&tx, id).unwrap().unwrap()
    }

    fn state(&mut self, id: i64) -> (State, Option<Failure>) {
        let job = self.job(id);
        assert_eq!(job.ended_at.is_some(), job.state.is_over());
        (job.state, job.failure)
    }

    fn revoke(&mut self, who: u8) {
        self.studio
            .db
            .execute("UPDATE machines SET revoked_at = 1 WHERE id = ?1", [who])
            .unwrap();
    }
}

fn job_of(reply: Reply) -> Job {
    match reply {
        Reply::Job { job } => *job,
        other => panic!("a job expected: {other:?}"),
    }
}

const LOST: Reply = Reply::Refused {
    reason: Refusal::LeaseLost,
};
const NOTHING: Reply = Reply::Nothing { again_secs: None };

#[test]
fn a_render_goes_from_the_asker_to_the_render_machine() {
    let mut queue = Queue::new();
    let order = queue.order();
    let id = queue.ask(PAUL, order.clone());
    assert!(queue.notice, "the machines are told");
    // The same request again makes no second job, and wakes nobody up.
    assert_eq!(queue.ask(PAUL, order.clone()), id);
    assert!(!queue.notice);

    let job = job_of(queue.next(FARM));
    assert_eq!(
        (job.id, &job.order, job.state),
        (id, &order, State::Running)
    );
    assert_eq!((job.asked_by, job.user.as_str()), (1, "Paul"));
    assert_eq!(job.renderer.as_ref().map(|r| r.id), Some(4));
    assert_eq!(job.hash, Some(banc_proto::hash::Hash::of(b"version 1")));

    let lease = job.lease();
    assert_eq!(queue.report(FARM, lease, Outcome::Running), Reply::Noted);
    assert_eq!(queue.report(FARM, lease, Outcome::Done), Reply::Noted);
    assert_eq!(queue.state(id), (State::Done, None));
    // Said twice, and nothing else after it.
    assert_eq!(queue.report(FARM, lease, Outcome::Done), Reply::Noted);
    assert_eq!(queue.report(FARM, lease, Outcome::GivenBack), LOST);
    assert_eq!(queue.report(FARM, lease, Outcome::Running), LOST);
    assert_eq!(queue.state(id), (State::Done, None));
    // The order is free again once it is over.
    assert_ne!(queue.ask(PAUL, order), id);
}

#[test]
fn two_machines_cannot_have_the_same_job() {
    let mut queue = Queue::new();
    queue.ask(PAUL, queue.order());
    queue.wait(SETTLE);
    let first = job_of(queue.next(LEA));
    for who in [FARM, PAUL, LEA] {
        assert_eq!(queue.next(who), NOTHING);
    }
    // Nor can another machine speak for the one that has it.
    assert_eq!(queue.report(FARM, first.lease(), Outcome::Done), LOST);
    assert_eq!(queue.state(first.id), (State::Running, None));
}

#[test]
fn a_better_machine_has_the_time_to_show_up() {
    let mut queue = Queue::new();
    let (first, second) = (queue.order(), queue.order());
    let first = queue.ask(PAUL, first);
    assert_eq!(
        queue.next(PAUL),
        Reply::Nothing {
            again_secs: Some(10)
        }
    );
    queue.wait(Duration::from_secs(4));
    assert_eq!(
        queue.next(LEA),
        Reply::Nothing {
            again_secs: Some(6)
        }
    );
    let second = queue.ask(
        LEA,
        Order {
            timeline: "Bande-annonce".to_owned(),
            ..second
        },
    );
    queue.wait(SETTLE);
    // Paul's goes to Léa, so Léa's goes to Paul: one each.
    assert_eq!(job_of(queue.next(PAUL)).id, second);
    assert_eq!(job_of(queue.next(LEA)).id, first);
}

#[test]
fn a_chosen_machine_that_does_not_come_gives_way() {
    let mut queue = Queue::new();
    // The render machine offers itself, then hears nothing any more.
    assert_eq!(queue.next(FARM), NOTHING);
    let id = queue.ask(PAUL, queue.order());
    queue.wait(SETTLE);
    assert_eq!(queue.next(LEA), NOTHING);
    queue.wait(OFFER_KEPT);
    assert_eq!(job_of(queue.next(LEA)).id, id);
}

#[test]
fn a_silent_machine_returns_the_job_once() {
    let mut queue = Queue::new();
    let job = queue.taken();
    // Its word every minute keeps it for as long as it takes.
    for _ in 0..30 {
        queue.wait(RENEW_EVERY);
        assert!(!queue.look());
        let reply = queue.report(FARM, job.lease(), Outcome::Running);
        assert_eq!(reply, Reply::Noted);
    }
    queue.wait(LEASE - Duration::from_secs(1));
    assert!(!queue.look());
    queue.wait(Duration::from_secs(1));
    assert!(queue.look(), "the others are told");
    assert_eq!(queue.state(job.id), (State::Waiting, None));

    // It wakes up: too late, whatever it says.
    for outcome in [Outcome::Running, Outcome::Done, Outcome::GivenBack] {
        assert_eq!(queue.report(FARM, job.lease(), outcome), LOST);
    }
    assert_eq!(queue.state(job.id), (State::Waiting, None));

    // The same machine takes it again. Its word of before still says nothing.
    let again = job_of(queue.next(FARM));
    assert_eq!((again.id, again.attempt), (job.id, 2));
    assert_eq!(queue.report(FARM, job.lease(), Outcome::Done), LOST);
    queue.wait(LEASE);
    // Late by one second and before any look: the request itself notices.
    assert_eq!(queue.report(FARM, again.lease(), Outcome::Done), LOST);
    let lost = Some(Failure::MachineLost);
    assert_eq!(queue.state(job.id), (State::Failed, lost));
}

#[test]
fn a_restart_of_the_server_costs_nobody_a_render() {
    let mut queue = Queue::new();
    let job = queue.taken();
    queue.board = Board::default();
    queue.wait(LEASE * 10);
    assert!(!queue.look());
    queue.wait(RENEW_EVERY);
    let reply = queue.report(FARM, job.lease(), Outcome::Running);
    assert_eq!(reply, Reply::Noted);
    // The machine did not come back with the server.
    queue.board = Board::default();
    queue.look();
    queue.wait(LEASE);
    assert!(queue.look());
    assert_eq!(queue.state(job.id), (State::Waiting, None));
}

#[test]
fn a_clock_that_is_set_only_moves_the_times_chosen() {
    let mut queue = Queue::new();
    let job = queue.taken();
    let later = Order {
        not_before: Some(NOW + 3_600),
        preset: "ProRes".to_owned(),
        ..queue.order()
    };
    let later = queue.ask(PAUL, later);
    assert!(!queue.notice, "not its time yet");
    assert_eq!(queue.next(LEA), NOTHING);
    for date in [NOW - 86_400 * 365, NOW + 3_599, NOW] {
        queue.date = date;
        assert!(!queue.look());
        assert_eq!(queue.state(job.id), (State::Running, None));
    }
    queue.date = NOW + 3_600;
    assert!(queue.look());
    // Set back before anyone took it: it waits again.
    queue.date = NOW;
    queue.wait(SETTLE);
    assert_eq!(queue.next(LEA), NOTHING);
    queue.date = NOW + 86_400;
    assert!(queue.look());
    queue.wait(SETTLE);
    assert_eq!(job_of(queue.next(LEA)).id, later);
}

#[test]
fn revoked_machines() {
    let mut queue = Queue::new();
    let job = queue.taken();
    queue.revoke(FARM);
    assert!(queue.look(), "it goes back at once");
    assert_eq!(queue.state(job.id), (State::Waiting, None));
    queue.revoke(PAUL);
    queue.look();
    let gone = Some(Failure::AskerRevoked);
    assert_eq!(queue.state(job.id), (State::Failed, gone));

    // A render already started for someone who left goes to its end.
    let mut queue = Queue::new();
    let job = queue.taken();
    queue.revoke(PAUL);
    assert_eq!(queue.report(FARM, job.lease(), Outcome::Done), Reply::Noted);
}

#[test]
fn a_version_or_a_project_that_disappears() {
    let mut queue = Queue::new();
    let waiting = queue.ask(PAUL, queue.order());
    let db = &queue.studio.db;
    db.execute("DELETE FROM project_versions", []).unwrap();
    assert_eq!(queue.next(FARM), NOTHING);
    let missing = Some(Failure::VersionMissing);
    assert_eq!(queue.state(waiting), (State::Failed, missing));

    let mut queue = Queue::new();
    let job = queue.taken();
    let db = &queue.studio.db;
    db.execute("DELETE FROM project_versions", []).unwrap();
    db.execute("DELETE FROM projects", []).unwrap();
    assert_eq!(queue.report(FARM, job.lease(), Outcome::Done), LOST);
}

#[test]
fn a_job_given_back_goes_elsewhere_but_not_for_ever() {
    let mut queue = Queue::new();
    let mut job = queue.taken();
    for attempt in 1..=MAX_ATTEMPTS {
        assert_eq!(job.attempt, attempt);
        let reply = queue.report(FARM, job.lease(), Outcome::GivenBack);
        assert_eq!(reply, Reply::Noted);
        assert_eq!(queue.report(FARM, job.lease(), Outcome::GivenBack), LOST);
        if attempt < MAX_ATTEMPTS {
            assert_eq!(queue.state(job.id), (State::Waiting, None));
            job = job_of(queue.next(FARM));
        }
    }
    let often = Some(Failure::GivenBackTooOften);
    assert_eq!(queue.state(job.id), (State::Failed, often));
}

#[test]
fn a_failure_says_why() {
    let mut queue = Queue::new();
    let job = queue.taken();
    let reason = Failure::PluginMissing;
    let failed = Outcome::Failed {
        reason,
        missing: vec!["/etc/Titres.ofx".to_owned(), "\n".to_owned()],
    };
    let reply = queue.report(FARM, job.lease(), failed.clone());
    assert_eq!(reply, Reply::Noted);
    assert_eq!(queue.report(FARM, job.lease(), failed), Reply::Noted);
    assert_eq!(queue.state(job.id), (State::Failed, Some(reason)));
    assert_eq!(queue.job(job.id).missing, ["Titres.ofx"]);
    // A machine does not speak in the name of the server.
    let job = queue.taken();
    let reason = Failure::AskerRevoked;
    queue.report(
        FARM,
        job.lease(),
        Outcome::Failed {
            reason,
            missing: Vec::new(),
        },
    );
    let unknown = Some(Failure::Unknown);
    assert_eq!(queue.state(job.id), (State::Failed, unknown));
}

#[test]
fn looking_at_the_machines_asks_them_again() {
    let mut queue = Queue::new();
    let job = queue.ask(PAUL, queue.order());
    assert!(queue.notice);
    let look = Request::Machines { job };
    queue.send(PAUL, look.clone());
    assert!(!queue.notice, "they were asked just before");
    queue.wait(OFFER_KEPT);
    queue.send(PAUL, look.clone());
    assert!(queue.notice, "their offers no longer count");
    queue.send(PAUL, look);
    assert!(!queue.notice);
}

#[test]
fn who_may_cancel() {
    let mut queue = Queue::new();
    let job = queue.taken();
    let cancel = Request::Cancel { job: job.id };
    let refusal = |reason| Reply::Refused { reason };
    let not_allowed = refusal(Refusal::NotAllowed);
    assert_eq!(queue.send(LEA, cancel.clone()), not_allowed);
    let cancelled = job_of(queue.send(PAUL, cancel.clone()));
    assert_eq!(cancelled.state, State::Cancelled);
    job_of(queue.send(PAUL, cancel));
    // Its machine learns it the next time it speaks.
    assert_eq!(queue.report(FARM, job.lease(), Outcome::Running), LOST);

    let job = queue.taken();
    queue.report(FARM, job.lease(), Outcome::Done);
    let cancel = Request::Cancel { job: job.id };
    assert_eq!(queue.send(PAUL, cancel), refusal(Refusal::Over));
    let unknown = Request::Cancel { job: 999 };
    assert_eq!(queue.send(PAUL, unknown), refusal(Refusal::UnknownJob));

    let db = &queue.studio.db;
    db.execute("UPDATE machines SET person_role = 'admin' WHERE id = 2", [])
        .unwrap();
    let job = queue.ask(PAUL, queue.order());
    let cancelled = job_of(queue.send(LEA, Request::Cancel { job }));
    assert_eq!(cancelled.state, State::Cancelled);
}

#[test]
fn a_camera_assistant_neither_asks_for_a_render_nor_makes_one() {
    let mut queue = Queue::new();
    let job = queue.ask(PAUL, queue.order());
    let camera = "UPDATE machines SET person_role = 'camera' WHERE id = 1";
    queue.studio.db.execute(camera, []).unwrap();
    let not_allowed = Reply::Refused {
        reason: Refusal::NotAllowed,
    };
    let order = queue.order();
    assert_eq!(queue.send(PAUL, Request::Ask { order }), not_allowed);
    // What they asked for before stays theirs.
    let cancelled = job_of(queue.send(PAUL, Request::Cancel { job }));
    assert_eq!(cancelled.state, State::Cancelled);
}

#[test]
fn orders_that_are_refused() {
    let mut queue = Queue::new();
    let refusal = |reason| Reply::Refused { reason };
    type Change = fn(&mut Order);
    let cases: [(Refusal, Change); 5] = [
        (Refusal::BadOrder, |o| o.timeline = "a\nb".to_owned()),
        (Refusal::BadOrder, |o| o.preset = "x".repeat(1_000)),
        (Refusal::BadOrder, |o| o.not_before = Some(i64::MAX)),
        (Refusal::UnknownProject, |o| o.project = 99),
        (Refusal::UnknownVersion, |o| o.version = 2),
    ];
    for (reason, change) in cases {
        let mut order = queue.order();
        change(&mut order);
        assert_eq!(queue.send(PAUL, Request::Ask { order }), refusal(reason));
    }
    let not_allowed = refusal(Refusal::NotAllowed);
    let order = queue.order();
    assert_eq!(queue.send(DEPOT, Request::Ask { order }), not_allowed);
    assert_eq!(queue.next(DEPOT), not_allowed);
}

#[test]
fn the_queue_and_its_history_are_bounded() {
    let mut queue = Queue::new();
    let numbered = |queue: &Queue, number: usize| Order {
        timeline: format!("Montage {number}"),
        ..queue.order()
    };
    for number in 0..MAX_OPEN_EACH {
        let order = numbered(&queue, number);
        queue.ask(PAUL, order);
    }
    let full = Reply::Refused {
        reason: Refusal::QueueFull,
    };
    let order = numbered(&queue, MAX_OPEN_EACH);
    assert_eq!(queue.send(PAUL, Request::Ask { order }), full);
    // Someone else still has room, until the queue of the team is full.
    let db = &queue.studio.db;
    db.execute(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
         INSERT INTO render_jobs (project_id, version, timeline, preset, own_only, asked_by, asked_at)
         SELECT 1, 1, 'x' || i, 'y', 0, 4, 0 FROM n",
        [(MAX_OPEN - MAX_OPEN_EACH - 1) as i64],
    )
    .unwrap();
    let order = numbered(&queue, 1);
    queue.ask(LEA, order);
    let order = numbered(&queue, 2);
    assert_eq!(queue.send(LEA, Request::Ask { order }), full);

    let mut queue = Queue::new();
    for number in 0..HISTORY + 3 {
        let order = numbered(&queue, number);
        let job = queue.ask(PAUL, order);
        queue.send(PAUL, Request::Cancel { job });
    }
    let kept: i64 = queue
        .studio
        .db
        .query_row("SELECT count(*) FROM render_jobs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, HISTORY as i64);
    let mut seen = Vec::new();
    let mut before = None;
    loop {
        let Reply::Jobs { jobs } = queue.send(LEA, Request::List { before }) else {
            panic!("jobs expected");
        };
        let Some(last) = jobs.last() else { break };
        assert!(jobs.len() <= JOBS_PAGE);
        before = Some(last.id);
        seen.extend(jobs.into_iter().map(|job| job.id));
    }
    assert_eq!(seen.len(), HISTORY);
    assert!(seen.is_sorted_by(|a, b| a > b), "the latest first");
}

#[test]
fn a_job_that_waits_says_why() {
    let mut queue = Queue::new();
    let id = queue.ask(PAUL, queue.order());
    let mine = Order {
        own_only: true,
        ..queue.order()
    };
    let mine = queue.ask(PAUL, mine);
    queue.offline = vec![FARM];
    let shy = Offer {
        idle: true,
        for_others: false,
    };
    queue.send(LEA, Request::Next { offer: shy });
    let mut machines = |job| match queue.send(PAUL, Request::Machines { job }) {
        Reply::Machines { chosen, machines } => {
            let mut seen: Vec<_> = machines.iter().map(|m| (m.id, m.obstacle)).collect();
            seen.sort_by_key(|(id, _)| *id);
            (chosen, seen)
        }
        other => panic!("{other:?}"),
    };
    let expected = vec![
        (1, Some(Obstacle::Silent)),
        (2, Some(Obstacle::NotAllowed)),
        (4, Some(Obstacle::Offline)),
    ];
    assert_eq!(machines(id), (None, expected));
    assert_eq!(machines(mine), (None, vec![(1, Some(Obstacle::Silent))]));
    queue.next(PAUL);
    let reply = queue.send(LEA, Request::Machines { job: id });
    let Reply::Machines { chosen, machines } = reply else {
        panic!("{reply:?}");
    };
    assert_eq!(
        (chosen, machines[0].id),
        (Some(1), 1),
        "the chosen one first"
    );
}

#[test]
fn waiting_jobs_are_said_again_now_and_then() {
    let mut queue = Queue::new();
    assert!(!queue.look(), "nothing waits");
    queue.ask(PAUL, queue.order());
    queue.wait(ROUND - Duration::from_secs(1));
    assert!(!queue.look());
    queue.wait(Duration::from_secs(1));
    assert!(queue.look());
    // A new round: everyone has the time to answer again.
    assert_eq!(
        queue.next(LEA),
        Reply::Nothing {
            again_secs: Some(10)
        }
    );
    assert!(!queue.look());
}

#[test]
fn the_one_who_asked_is_told_the_end_once() {
    use banc_proto::news::Event;

    let told = |queue: &Queue, who: u8| {
        let machine = store::active_machine(&queue.studio.db, &key(who))
            .unwrap()
            .unwrap();
        match crate::news::after(&queue.studio.db, &machine, 0).unwrap() {
            banc_proto::services::Reply::News { news, .. } => {
                news.into_iter().map(|news| news.event).collect::<Vec<_>>()
            }
            other => panic!("{other:?}"),
        }
    };
    let mut queue = Queue::new();
    let job = queue.taken();
    let reason = Failure::OriginalsMissing;
    let failed = Outcome::Failed {
        reason,
        missing: vec!["Rushes/A001.mov".to_owned()],
    };
    queue.report(FARM, job.lease(), failed.clone());
    // Its answer was lost on the way.
    queue.report(FARM, job.lease(), failed);
    let job = queue.taken();
    queue.report(FARM, job.lease(), Outcome::Done);
    queue.report(FARM, job.lease(), Outcome::Done);
    let (project, timeline) = ("Film".to_owned(), "Montage".to_owned());
    let expected = [
        Event::RenderFailed {
            project: project.clone(),
            timeline: timeline.clone(),
            reason,
            missing: vec!["A001.mov".to_owned()],
        },
        Event::RenderDone { project, timeline },
    ];
    assert_eq!(told(&queue, PAUL), expected);
    assert_eq!(told(&queue, FARM), []);
    // A cancelled one is nobody's news.
    let job = queue.ask(PAUL, queue.order());
    queue.send(PAUL, Request::Cancel { job });
    assert_eq!(told(&queue, PAUL), expected);
}
