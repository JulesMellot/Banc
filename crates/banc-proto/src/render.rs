//! The queue of renders: which version of which project to render, with
//! which preset, and which machine does it (section 9 of the plan).
//!
//! A job is data. It names things that the machine already knows how to
//! find: a published version, a timeline, a preset of Resolve. It carries no
//! command, no script and no path, and nobody pushes it to a machine: the
//! machine asks with [`Request::Next`], and may refuse what it gets.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::hash::Hash;
use crate::machine::{named_enum, UnknownName};
use crate::project::MAX_RESOLVE_NAME;

/// How often a machine says that it still works on its job.
pub const RENEW_EVERY: Duration = Duration::from_secs(60);
/// After this long without a word, the machine lost its job.
pub const LEASE: Duration = Duration::from_secs(300);
/// How long an [`Offer`] counts. It is made again at each notice.
pub const OFFER_KEPT: Duration = Duration::from_secs(120);
/// How far ahead a render can be asked.
pub const MAX_AHEAD: Duration = Duration::from_secs(30 * 86_400);
/// Jobs that are not over: for the team, and for each machine that asks.
pub const MAX_OPEN: usize = 100;
pub const MAX_OPEN_EACH: usize = 20;
/// Jobs that are over and still listed.
pub const HISTORY: usize = 200;
/// Jobs per page: with the longest names, a page fits in a control frame.
pub const JOBS_PAGE: usize = 16;
/// Most names in [`Outcome::Failed`], and the longest one, in bytes. There
/// may be more things missing than that.
pub const MAX_MISSING: usize = 3;
pub const MAX_MISSING_NAME: usize = 80;
/// Most machines in a [`Reply::Machines`].
pub const MAX_MACHINES: usize = 64;

/// What someone wants rendered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub project: i64,
    /// The published version, exactly: the project may change meanwhile.
    pub version: u32,
    pub timeline: String,
    /// The name of a render preset, as Resolve lists it.
    pub preset: String,
    /// Not before this time, in Unix seconds on the server's clock. Without
    /// it, as soon as a machine is idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before: Option<i64>,
    /// Only on the machine that asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_only: bool,
}

impl Order {
    /// Whether the names can be names of Resolve. They are compared with
    /// those that Resolve gives. A `/` is allowed, because Resolve allows it:
    /// never make a path of them.
    pub fn is_valid(&self) -> bool {
        self.project > 0
            && self.version > 0
            && valid_label(&self.timeline)
            && valid_label(&self.preset)
    }
}

fn valid_label(name: &str) -> bool {
    (1..=MAX_RESOLVE_NAME).contains(&name.len())
        && !name.trim().is_empty()
        && !name.chars().any(char::is_control)
}

named_enum! {
    /// Where a job stands. The steps from one to another are in
    /// `banc_server::renders`.
    State {
        Waiting => "waiting",
        Running => "running",
        Done => "done",
        Failed => "failed",
        Cancelled => "cancelled",
    }
}

impl State {
    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

named_enum! {
    /// Why a job failed.
    Failure {
        // Said by the machine.
        VersionUnavailable => "version_unavailable",
        TimelineMissing => "timeline_missing",
        PresetMissing => "preset_missing",
        OriginalsMissing => "originals_missing",
        /// Clips are on the proxies of a camera, without their originals.
        OnProxies => "on_proxies",
        PluginMissing => "plugin_missing",
        DiskFull => "disk_full",
        ResolveFailed => "resolve_failed",
        NotPublished => "not_published",
        // Said by the server.
        MachineLost => "machine_lost",
        GivenBackTooOften => "given_back_too_often",
        VersionMissing => "version_missing",
        AskerRevoked => "asker_revoked",
        ProjectArchived => "project_archived",
        /// From a later version of Banc.
        #[serde(other)]
        Unknown => "unknown",
    }
}

impl Failure {
    /// Whether a machine may give this reason, rather than the server.
    pub fn is_from_machine(self) -> bool {
        !matches!(
            self,
            Self::MachineLost
                | Self::GivenBackTooOften
                | Self::VersionMissing
                | Self::AskerRevoked
                | Self::ProjectArchived
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: i64,
    pub order: Order,
    /// The `.drp` of the version. `None` once it no longer exists.
    pub hash: Option<Hash>,
    /// The machine that asked, and its person.
    pub asked_by: i64,
    pub user: String,
    pub machine: String,
    pub asked_at: i64,
    pub state: State,
    /// The machine that renders it, or that did.
    #[serde(default)]
    pub renderer: Option<Renderer>,
    /// Grows each time a machine takes it. See [`Lease`].
    pub attempt: u32,
    #[serde(default)]
    pub failure: Option<Failure>,
    /// See [`Outcome::Failed`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    #[serde(default)]
    pub ended_at: Option<i64>,
}

impl Job {
    pub fn lease(&self) -> Lease {
        Lease {
            job: self.id,
            attempt: self.attempt,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Renderer {
    pub id: i64,
    pub name: String,
}

/// What a machine says of itself, at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// Nobody uses Resolve here.
    pub idle: bool,
    /// The owner of this machine allowed renders for the others. The service
    /// of the machine corrects it on the way.
    pub for_others: bool,
}

/// The names of what a render lacks, ready to be read by a person: the name
/// of a file without its folder, no control character, [`MAX_MISSING`] of
/// them. They are shown, and never used for anything else.
pub fn missing_names<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names {
        let name = name.as_ref();
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let mut short = String::new();
        for c in name.trim().chars().filter(|c| !c.is_control()) {
            if short.len() + c.len_utf8() > MAX_MISSING_NAME {
                break;
            }
            short.push(c);
        }
        if !short.is_empty() && !kept.contains(&short) {
            kept.push(short);
        }
        if kept.len() == MAX_MISSING {
            break;
        }
    }
    kept
}

/// The right to work on a job. A word from an earlier attempt means nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub job: i64,
    pub attempt: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    /// Still at work: said every [`RENEW_EVERY`].
    Running,
    /// Not now, or not here: someone came back to this machine.
    GivenBack,
    /// Rendered and published.
    Done,
    Failed {
        reason: Failure,
        /// What is missing, as [`missing_names`] gives it. The server cleans
        /// it again.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The same order again, while the first is not over, answers with the
    /// first.
    Ask { order: Order },
    /// The jobs before this number, latest first, one page.
    List {
        #[serde(default)]
        before: Option<i64>,
    },
    /// Which machine would take the job, and why the others cannot.
    Machines { job: i64 },
    /// By the machine that asked, or by the machine of an admin.
    Cancel { job: i64 },
    /// This machine offers itself. Answered with a job, or [`Reply::Nothing`].
    /// Asked after a notice and at connection, never in a loop.
    Next { offer: Offer },
    /// How the job goes. Refused with [`Refusal::LeaseLost`], the machine
    /// stops: the job was cancelled, or went elsewhere.
    Report { lease: Lease, outcome: Outcome },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    NotAllowed,
    BadOrder,
    UnknownProject,
    UnknownVersion,
    /// Too many jobs wait, for the team or for this machine.
    QueueFull,
    UnknownJob,
    /// Too late to cancel it.
    Over,
    LeaseLost,
    ProjectArchived,
    /// From a later version of Banc.
    #[serde(other)]
    Unknown,
}

/// Why a machine cannot take a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obstacle {
    Offline,
    NoResolve,
    ResolveVersion,
    /// It does not follow the latest manifest yet, or refused it.
    ManifestBehind,
    /// A required package is not installed.
    Packages,
    /// Connected, but it did not offer itself lately: no session is open, or
    /// its Banc is too old.
    Silent,
    /// Its owner did not allow renders for the others.
    NotAllowed,
    Rendering,
    InUse,
    /// The team changes its version of Resolve.
    Switchover,
    /// From a later version of Banc.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub id: i64,
    pub name: String,
    pub user: String,
    /// `None`: it can take the job.
    pub obstacle: Option<Obstacle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Job {
        job: Box<Job>,
    },
    Jobs {
        jobs: Vec<Job>,
    },
    /// `chosen` is one of `machines`.
    Machines {
        chosen: Option<i64>,
        machines: Vec<Machine>,
    },
    /// No job for this machine. With `again_secs`, ask once more after that
    /// time: a better machine may still show up. Otherwise, wait for the next
    /// notice.
    Nothing {
        again_secs: Option<u32>,
    },
    Noted,
    Refused {
        reason: Refusal,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order() -> Order {
        Order {
            project: 1,
            version: 3,
            timeline: "Montage v2".to_owned(),
            preset: "H.264 Master".to_owned(),
            not_before: None,
            own_only: false,
        }
    }

    #[test]
    fn orders_with_impossible_names_are_refused() {
        let with = |change: fn(&mut Order)| {
            let mut order = order();
            change(&mut order);
            order.is_valid()
        };
        assert!(with(|_| {}));
        assert!(with(|o| o.timeline = "Pub 16/9 🎬".to_owned()));
        assert!(with(|o| o.preset = "é".repeat(MAX_RESOLVE_NAME / 2)));
        assert!(!with(|o| o.preset = "é".repeat(MAX_RESOLVE_NAME / 2 + 1)));
        assert!(!with(|o| o.timeline = String::new()));
        assert!(!with(|o| o.preset = "  ".to_owned()));
        assert!(!with(|o| o.timeline = "a\nb".to_owned()));
        assert!(!with(|o| o.preset = "a\0".to_owned()));
        assert!(!with(|o| o.version = 0));
        assert!(!with(|o| o.project = -1));
    }

    #[test]
    fn names_of_missing_things_are_only_names() {
        let names = [
            "/Volumes/Banc/Film/A001.mov",
            r"B:\Film\Son\voix.wav",
            "autre/A001.mov",
            "a\u{1b}[2J",
            "  ",
            "Dossier/",
        ];
        assert_eq!(missing_names(names), ["A001.mov", "voix.wav", "a[2J"]);
        let long = missing_names(["é".repeat(500)]);
        assert_eq!(long[0].len(), MAX_MISSING_NAME);
        let many: Vec<_> = (0..50).map(|n| n.to_string()).collect();
        assert_eq!(missing_names(many).len(), MAX_MISSING);
    }

    #[test]
    fn an_older_peer_refuses_and_a_newer_one_is_understood() {
        #[derive(Debug, Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum Old {
            LibraryPassword,
        }
        let request = crate::services::Request::Render {
            request: Request::List { before: None },
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(serde_json::from_str::<Old>(&json).is_err());
        let known = serde_json::from_str(r#"{"type":"library_password"}"#).unwrap();
        assert!(matches!(known, Old::LibraryPassword));

        let least = r#"{"project":1,"version":3,"timeline":"Montage v2","preset":"H.264 Master"}"#;
        assert_eq!(serde_json::from_str::<Order>(least).unwrap(), order());
        assert_eq!(serde_json::to_string(&order()).unwrap(), least);
        let later = "\"invented_later\"";
        assert_eq!(
            serde_json::from_str::<Failure>(later).unwrap(),
            Failure::Unknown
        );
        assert_eq!(
            serde_json::from_str::<Obstacle>(later).unwrap(),
            Obstacle::Unknown
        );
        assert_eq!(
            serde_json::from_str::<Refusal>(later).unwrap(),
            Refusal::Unknown
        );
    }

    #[test]
    fn full_pages_of_the_longest_names_fit_in_a_frame() {
        // A quote takes two bytes in JSON: worse than any other character.
        let label = "\"".repeat(MAX_RESOLVE_NAME);
        let name = "🎬".repeat(crate::enroll::MAX_NAME_LEN);
        let job = Job {
            id: i64::MAX,
            order: Order {
                project: i64::MAX,
                version: u32::MAX,
                timeline: label.clone(),
                preset: label,
                not_before: Some(i64::MAX),
                own_only: true,
            },
            hash: Some(Hash::of(b"x")),
            asked_by: i64::MAX,
            user: name.clone(),
            machine: name.clone(),
            asked_at: i64::MAX,
            state: State::Cancelled,
            renderer: Some(Renderer {
                id: i64::MAX,
                name: name.clone(),
            }),
            attempt: u32::MAX,
            failure: Some(Failure::GivenBackTooOften),
            missing: (0..MAX_MISSING)
                .map(|n| format!("{n}{}", "\"".repeat(MAX_MISSING_NAME - 1)))
                .collect(),
            ended_at: Some(i64::MAX),
        };
        let machine = Machine {
            id: i64::MAX,
            name: name.clone(),
            user: name,
            obstacle: Some(Obstacle::ResolveVersion),
        };
        for reply in [
            Reply::Jobs {
                jobs: vec![job; JOBS_PAGE],
            },
            Reply::Machines {
                chosen: Some(i64::MAX),
                machines: vec![machine; MAX_MACHINES],
            },
        ] {
            let json = serde_json::to_vec(&crate::services::Reply::Render { reply }).unwrap();
            assert!(json.len() < 60 * 1024, "{}", json.len());
        }
    }
}
