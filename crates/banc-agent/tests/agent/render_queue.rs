//! The render queue between two real agents and a real server: who may give
//! a render to whom. What the server decides alone is tested there.

use banc_proto::render::{self, Failure, Job, Offer, Order, Outcome, Refusal, Reply};

use super::*;

/// Paul's workstation, and a machine enrolled for renders: it does not wait
/// for a better one.
pub(super) struct Farm {
    server: Server,
    pub dir: tempfile::TempDir,
    pub paul: Agent,
    pub farm: Agent,
    project: Project,
}

impl Farm {
    pub(super) async fn open() -> Self {
        let server = Server::start().await;
        let dir = tempfile::tempdir().unwrap();
        let mut agents = Vec::new();
        for (token, name, role) in [
            (1, "paul", MachineRole::Workstation),
            (2, "farm", MachineRole::Render),
        ] {
            let agent = Agent::start(&dir.path().join(name));
            let joined = agent
                .ask(&enroll_link(&server.invite_for(token, role)))
                .await;
            assert!(matches!(joined, Response::Status(_)), "{joined:?}");
            agent.wait_connection(Connection::Connected).await;
            agents.push(agent);
        }
        let (farm, paul) = (agents.pop().unwrap(), agents.pop().unwrap());
        let project = project::create(&paul.socket, "Film", None).await.unwrap();
        server
            .running
            .state
            .db()
            .execute_batch(&format!(
                "INSERT INTO blobs (id, hash, size, published_at) VALUES (1, '{}', 3, 0);
                 INSERT INTO project_versions VALUES ({}, 1, 1, 1, 0, '', NULL);",
                banc_proto::hash::Hash::of(b"drp"),
                project.id,
            ))
            .unwrap();
        Self {
            server,
            dir,
            paul,
            farm,
            project,
        }
    }

    pub(super) fn order(&self, preset: &str) -> Order {
        Order {
            project: self.project.id,
            version: 1,
            timeline: "Montage".to_owned(),
            preset: preset.to_owned(),
            not_before: None,
            own_only: false,
        }
    }

    pub(super) async fn close(self) {
        self.paul.stop().await;
        self.farm.stop().await;
        self.server.running.shutdown().await.unwrap();
    }
}

async fn send(agent: &Agent, request: render::Request) -> Reply {
    match agent.ask(&Request::Render { request }).await {
        Response::Render { reply } => reply,
        other => panic!("{other:?}"),
    }
}

pub(super) async fn ask(agent: &Agent, order: Order) -> Job {
    match send(agent, render::Request::Ask { order }).await {
        Reply::Job { job } => *job,
        other => panic!("{other:?}"),
    }
}

/// The helper always claims the permission: the agent knows better.
pub(super) async fn next(agent: &Agent) -> Reply {
    let offer = Offer {
        idle: true,
        for_others: true,
    };
    send(agent, render::Request::Next { offer }).await
}

async fn consent(agent: &Agent, allow: Option<bool>) -> bool {
    match agent.ask(&Request::RenderConsent { allow }).await {
        Response::RenderConsent { allowed } => allowed,
        other => panic!("{other:?}"),
    }
}

pub(super) fn report(job: &Job, outcome: Outcome) -> render::Request {
    let lease = job.lease();
    render::Request::Report { lease, outcome }
}

const NOTHING: Reply = Reply::Nothing { again_secs: None };
const NOT_ALLOWED: Reply = Reply::Refused {
    reason: Refusal::NotAllowed,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_machine_renders_for_others_only_with_its_owners_consent() {
    let studio = Farm::open().await;
    let (paul, farm) = (&studio.paul, &studio.farm);
    let asked = ask(paul, studio.order("ProRes")).await;
    assert!(!consent(farm, None).await, "nobody decided yet");
    assert_eq!(next(farm).await, NOTHING);

    assert!(consent(farm, Some(true)).await);
    let Reply::Job { job } = next(farm).await else {
        panic!("a job expected");
    };
    assert_eq!((job.id, &job.order), (asked.id, &asked.order));
    let running = report(&job, Outcome::Running);
    assert_eq!(send(farm, running.clone()).await, Reply::Noted);

    // Withdrawn during the render: the job goes back to the queue.
    assert!(!consent(farm, Some(false)).await);
    assert_eq!(send(farm, running).await, NOT_ALLOWED);
    assert_eq!(next(farm).await, NOTHING);
    assert!(consent(farm, Some(true)).await);
    let Reply::Job { job } = next(farm).await else {
        panic!("a job expected");
    };
    assert_eq!(job.attempt, 2);
    assert_eq!(send(farm, report(&job, Outcome::Done)).await, Reply::Noted);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_server_cannot_pass_a_job_off_as_the_machines_own() {
    let studio = Farm::open().await;
    let farm = &studio.farm;
    // Its own renders need no permission.
    let own = ask(farm, studio.order("ProRes")).await;
    let Reply::Job { job } = next(farm).await else {
        panic!("a job expected");
    };
    assert_eq!(job.id, own.id);
    let reason = Failure::PresetMissing;
    let failed = report(
        &job,
        Outcome::Failed {
            reason,
            missing: Vec::new(),
        },
    );
    assert_eq!(send(farm, failed).await, Reply::Noted);

    let row = |sql: &str| {
        let db = studio.server.running.state.db();
        db.execute(sql, []).unwrap();
    };
    // A job that this machine never asked, in its name.
    row("INSERT INTO render_jobs (project_id, version, timeline, preset, own_only, asked_by, asked_at)
         SELECT project_id, version, 'Other', preset, own_only, asked_by, asked_at FROM render_jobs");
    assert_eq!(next(farm).await, NOT_ALLOWED);
    row("DELETE FROM render_jobs WHERE timeline = 'Other'");
    // One that it did ask, with something else in it.
    ask(farm, studio.order("H.264")).await;
    row("UPDATE render_jobs SET preset = 'Other' WHERE preset = 'H.264'");
    assert_eq!(next(farm).await, NOT_ALLOWED);
    studio.close().await;
}

/// The notice of the server reaches the session helper, which asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_waiting_helper_learns_that_a_render_waits() {
    let studio = Farm::open().await;
    let farm = &studio.farm;
    let wait = |after| async move {
        match farm.ask(&Request::NextRender { after }).await {
            Response::Changes { position, projects } => (position, projects),
            other => panic!("{other:?}"),
        }
    };
    let (start, projects) = wait(None).await;
    assert_eq!(projects, None, "once at connection");
    let order = studio.order("ProRes");
    let (_, (_, projects)) = tokio::join!(ask(&studio.paul, order), wait(Some(start)));
    assert_eq!(projects, None);
    studio.close().await;
}

#[tokio::test]
async fn without_a_team_there_is_no_queue() {
    let dir = tempfile::tempdir().unwrap();
    let alone = Agent::start(dir.path());
    let request = render::Request::List { before: None };
    for request in [
        Request::Render { request },
        Request::RenderConsent { allow: Some(true) },
    ] {
        assert_eq!(error_code(&alone.ask(&request).await), "not_enrolled");
    }
    alone.stop().await;
}
