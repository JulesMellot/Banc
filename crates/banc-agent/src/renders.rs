//! The render queue, seen from this machine: the requests of the session
//! helper go to the server through here, and the owner's permission is
//! checked on the way.
//!
//! The permission is a file of this machine, tied to its identity: a machine
//! that joins another team starts without it. Only a local request changes
//! it. The server is not believed either when it says that a job is this
//! machine's own: the orders sent from here are remembered, and a job that
//! matches none of them is somebody else's.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use banc_proto::hash::Hash;
use banc_proto::local::Response;
use banc_proto::render::{Job, Lease, Order, Outcome, Refusal, Reply, Request, MAX_OPEN_EACH};
use banc_proto::services;
use serde::{Deserialize, Serialize};

use crate::files::Files;

const FILE: &str = "renders.json";
/// Orders remembered. Enough for those that wait and those that render.
const REMEMBERED: usize = 2 * MAX_OPEN_EACH;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    for_others: bool,
    own: Vec<Own>,
}

/// A job asked from this machine, as it was accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Own {
    job: i64,
    order: Order,
    hash: Hash,
}

impl Kept {
    /// Whether this machine may work on the job.
    fn allows(&self, job: &Job) -> bool {
        self.for_others
            || self.own.iter().any(|own| {
                own.job == job.id && own.order == job.order && Some(own.hash) == job.hash
            })
    }

    fn allows_number(&self, job: i64) -> bool {
        self.for_others || self.own.iter().any(|own| own.job == job)
    }

    fn remember(&mut self, own: Own) {
        self.own.retain(|known| known.job != own.job);
        self.own.push(own);
        let extra = self.own.len().saturating_sub(REMEMBERED);
        self.own.drain(..extra);
    }
}

/// Read again at each request: nothing of it stays in memory at rest.
pub(crate) struct Permission {
    path: PathBuf,
    changing: Mutex<()>,
}

impl Permission {
    pub fn new(root: &Path) -> Self {
        Self {
            path: root.join(FILE),
            changing: Mutex::new(()),
        }
    }

    /// An unreadable file allows nothing.
    fn read(&self) -> Kept {
        match std::fs::read(&self.path) {
            Ok(json) => serde_json::from_slice(&json).unwrap_or_else(|error| {
                tracing::error!(name: "storage_failed", fault = "unreadable", "the render permission: {error}");
                Kept::default()
            }),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    tracing::error!(name: "storage_failed", fault = "io", "the render permission: {error}");
                }
                Kept::default()
            }
        }
    }

    fn change(&self, change: impl FnOnce(&mut Kept)) -> std::io::Result<Kept> {
        let _alone = crate::lock(&self.changing);
        let before = self.read();
        let mut kept = before.clone();
        change(&mut kept);
        if kept != before {
            banc_platform::fs::write_private(&self.path, &serde_json::to_vec(&kept)?)?;
        }
        Ok(kept)
    }
}

fn error(code: &str, message: impl Into<String>) -> Response {
    Response::Error {
        code: code.to_owned(),
        message: message.into(),
    }
}

/// Whether this machine renders for the others, after the decision of a
/// person if there is one.
pub(crate) fn consent(files: &Files, allow: Option<bool>) -> Response {
    let Some(allow) = allow else {
        let allowed = files.renders.read().for_others;
        return Response::RenderConsent { allowed };
    };
    match files.renders.change(|kept| kept.for_others = allow) {
        Ok(kept) => {
            tracing::info!(name: "render_consent_changed", number = i64::from(allow), "renders for the others: {allow}");
            Response::RenderConsent {
                allowed: kept.for_others,
            }
        }
        Err(e) => error("storage", e.to_string()),
    }
}

pub(crate) async fn answer(files: Arc<Files>, mut request: Request) -> Response {
    let kept = files.renders.read();
    match &mut request {
        Request::Next { offer } => offer.for_others &= kept.for_others,
        // The permission was withdrawn during the render.
        Request::Report {
            lease,
            outcome: Outcome::Running,
        } if !kept.allows_number(lease.job) => return refuse(&files, *lease).await,
        _ => {}
    }
    let reply = match send(&files, request.clone()).await {
        Ok(reply) => reply,
        Err(e) => return error("server_unreachable", e.to_string()),
    };
    match (&request, &reply) {
        (Request::Ask { order }, Reply::Job { job }) => {
            let Some(hash) = job.hash.filter(|_| job.order == *order) else {
                return error("bad_answer", "the server answered with another job");
            };
            let own = Own {
                job: job.id,
                order: order.clone(),
                hash,
            };
            // Without this record the job would be refused here. Asking again
            // finds the same job.
            if let Err(e) = files.renders.change(|kept| kept.remember(own)) {
                return error("storage", e.to_string());
            }
        }
        (Request::Next { .. }, Reply::Job { job }) => {
            // Read again: a person may have changed their mind meanwhile.
            if !job.order.is_valid() || !files.renders.read().allows(job) {
                return refuse(&files, job.lease()).await;
            }
        }
        _ => {}
    }
    Response::Render { reply }
}

/// Gives back a job that this machine may not do.
async fn refuse(files: &Files, lease: Lease) -> Response {
    let number = lease.job;
    tracing::warn!(name: "render_job_refused", number, "render {number} refused: this machine does not render for the others");
    let given_back = Request::Report {
        lease,
        outcome: Outcome::GivenBack,
    };
    if let Err(error) = send(files, given_back).await {
        // Its lease ends by itself.
        tracing::debug!("giving render {number} back: {error:#}");
    }
    Response::Render {
        reply: Reply::Refused {
            reason: Refusal::NotAllowed,
        },
    }
}

async fn send(files: &Files, request: Request) -> anyhow::Result<Reply> {
    match files
        .ask_server(services::Request::Render { request })
        .await?
    {
        services::Reply::Render { reply } => Ok(reply),
        _ => anyhow::bail!("the server refused this machine"),
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::render::State;

    use super::*;

    fn job(id: i64) -> Job {
        Job {
            id,
            order: Order {
                project: 1,
                version: 2,
                timeline: "Montage".to_owned(),
                preset: "ProRes".to_owned(),
                not_before: None,
                own_only: false,
            },
            hash: Some(Hash::of(b"drp")),
            asked_by: 1,
            user: String::new(),
            machine: String::new(),
            asked_at: 0,
            state: State::Running,
            renderer: None,
            attempt: 1,
            failure: None,
            missing: Vec::new(),
            ended_at: None,
        }
    }

    fn own(job: &Job) -> Own {
        Own {
            job: job.id,
            order: job.order.clone(),
            hash: job.hash.unwrap(),
        }
    }

    #[test]
    fn only_what_was_asked_here_is_our_own() {
        let mut kept = Kept::default();
        assert!(!kept.allows(&job(1)), "nothing is allowed at first");
        kept.remember(own(&job(1)));
        assert!(kept.allows(&job(1)));
        // The server says that it is ours, and it is not what we asked.
        let mut other = job(1);
        other.order.preset = "H.264".to_owned();
        assert!(!kept.allows(&other));
        let mut other = job(1);
        other.hash = Some(Hash::of(b"another project"));
        assert!(!kept.allows(&other));
        other.hash = None;
        assert!(!kept.allows(&other));
        assert!(!kept.allows(&job(2)) && !kept.allows_number(2));
        kept.for_others = true;
        assert!(kept.allows(&job(2)) && kept.allows_number(2));
    }

    #[test]
    fn the_permission_is_kept_and_a_damaged_file_allows_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let permission = Permission::new(dir.path());
        assert_eq!(permission.read(), Kept::default());
        permission.change(|kept| kept.for_others = true).unwrap();
        for id in 0..REMEMBERED as i64 + 5 {
            permission
                .change(|kept| kept.remember(own(&job(id))))
                .unwrap();
        }
        let kept = Permission::new(dir.path()).read();
        assert!(kept.for_others);
        assert_eq!(kept.own.len(), REMEMBERED);
        assert_eq!(kept.own[0].job, 5, "the oldest go first");
        std::fs::write(dir.path().join(FILE), b"{\"for_others\":tr").unwrap();
        assert_eq!(permission.read(), Kept::default());
    }
}
