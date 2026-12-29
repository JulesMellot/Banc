//! The rules of the render queue, without a database nor a clock: how a job
//! goes from one state to another, and which machine takes it.

use banc_proto::manifest::RequiredResolve;
use banc_proto::packages::{PackageState, WorkstationReport};
use banc_proto::render::{Obstacle, Offer, State};

/// What can happen to a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// A machine takes it.
    Take,
    /// Its machine gave it back or disappeared: another one may take it.
    Return,
    Finish,
    Fail,
    Cancel,
}

impl Step {
    /// The state after this step, `None` if a job in that state cannot make
    /// it. A job that is over stays as it is.
    pub(crate) fn from(self, state: State) -> Option<State> {
        match (state, self) {
            (State::Waiting, Self::Take) => Some(State::Running),
            (State::Running, Self::Return) => Some(State::Waiting),
            (State::Running, Self::Finish) => Some(State::Done),
            (State::Waiting | State::Running, Self::Fail) => Some(State::Failed),
            (State::Waiting | State::Running, Self::Cancel) => Some(State::Cancelled),
            _ => None,
        }
    }
}

/// What a job asks of a machine.
#[derive(Debug)]
pub(crate) struct Wanted<'a> {
    pub asker: i64,
    pub own_only: bool,
    /// The version of Resolve of the asker, which counts when the team does
    /// not require one.
    pub resolve: Option<&'a str>,
    /// The latest manifest, 0 before the first one.
    pub manifest: u64,
    /// The team changes its version of Resolve: a render would keep people
    /// waiting, or upgrade the shared library with nobody there.
    pub held: bool,
    /// The project has the numbered folders.
    pub numbered: bool,
}

/// A machine, as the server knows it at this moment.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub id: i64,
    /// Enrolled as a render machine. It comes first, and needs the permission
    /// of its owner like any other.
    pub dedicated: bool,
    pub connected: bool,
    /// Its last offer, if it is recent.
    pub offer: Option<Offer>,
    pub rendering: bool,
    pub resolve: Option<String>,
    pub report: Option<WorkstationReport>,
    /// Its Banc knows the numbered folders.
    pub numbered: bool,
}

/// Why this machine cannot take the job, `None` if it can.
pub(crate) fn obstacle(wanted: &Wanted<'_>, machine: &Candidate) -> Option<Obstacle> {
    if !machine.connected {
        return Some(Obstacle::Offline);
    }
    // Too old to see the project at all.
    if wanted.numbered && !machine.numbered {
        return Some(Obstacle::Silent);
    }
    if wanted.held {
        return Some(Obstacle::Switchover);
    }
    if let Some(setup) = setup(wanted, machine) {
        return Some(setup);
    }
    let Some(offer) = machine.offer else {
        return Some(Obstacle::Silent);
    };
    if machine.id != wanted.asker && !offer.for_others {
        Some(Obstacle::NotAllowed)
    } else if machine.rendering {
        Some(Obstacle::Rendering)
    } else if !offer.idle {
        Some(Obstacle::InUse)
    } else {
        None
    }
}

/// The version of Resolve and the packages. A package that the manifest
/// requires but cannot install on this system counts as missing: the render
/// would not have it.
fn setup(wanted: &Wanted<'_>, machine: &Candidate) -> Option<Obstacle> {
    let Some(installed) = machine.resolve.as_deref() else {
        return Some(Obstacle::NoResolve);
    };
    let mut team_version = false;
    if wanted.manifest > 0 {
        let report = machine
            .report
            .as_ref()
            .filter(|report| report.manifest_version == Some(wanted.manifest))
            .filter(|report| report.refused.is_none());
        let Some(report) = report else {
            return Some(Obstacle::ManifestBehind);
        };
        if report.resolve_mismatch {
            return Some(Obstacle::ResolveVersion);
        }
        team_version = report.resolve_required.is_some();
        let missing = |package: &banc_proto::packages::PackageReport| {
            package.required && package.state != PackageState::Installed
        };
        if report.packages.iter().any(missing) {
            return Some(Obstacle::Packages);
        }
    }
    let same = wanted.resolve.is_some_and(|version| {
        let required = RequiredResolve {
            version: version.to_owned(),
            ..RequiredResolve::default()
        };
        required.accepts(installed)
    });
    (!team_version && !same).then_some(Obstacle::ResolveVersion)
}

/// The machine that takes the job: a free dedicated one, then an idle
/// volunteer, then the workstation of the person who asked. `None`: each one
/// has its [`obstacle`].
pub(crate) fn choose(wanted: &Wanted<'_>, machines: &[Candidate]) -> Option<i64> {
    let rank = |machine: &Candidate| match machine {
        machine if machine.dedicated => 0,
        machine if machine.id != wanted.asker => 1,
        _ => 2,
    };
    machines
        .iter()
        .filter(|machine| !wanted.own_only || machine.id == wanted.asker)
        .filter(|machine| obstacle(wanted, machine).is_none())
        .min_by_key(|machine| (rank(machine), machine.id))
        .map(|machine| machine.id)
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
