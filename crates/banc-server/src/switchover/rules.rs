//! What happens next in a change of version, and who gets into the library.
//! Pure decisions: `docs/server.md` has the table of the cases.

use banc_proto::manifest::{Manifest, NextResolve, RequiredResolve};
use banc_proto::switchover::{Step, CLOCK_SKEW};
use serde::{Deserialize, Serialize};

/// A connection that ended less than this ago may come back: Resolve opens
/// several, and a cut must not keep a person from saving.
pub(super) const GRACE: i64 = 60;
/// The library stays closed for a backup at most this long. More than an
/// hour: a database container from before the requests saves every hour.
pub(super) const PATIENCE: i64 = 90 * 60;
/// Without a connection for this long, the machine that upgrades the library
/// loses its turn.
pub(super) const TURN: i64 = 10 * 60;

/// Why a change cannot begin, or go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    NoAdminKey,
    NoDepot,
    DepotOffline,
    /// PostgreSQL's container made no backup of the closed library.
    NoDump,
    /// The server could not make its backup.
    BackupFailed,
    /// The depot did not take it.
    Refused,
    /// No depot confirmed it in time.
    TimedOut,
}

/// A row of `switchovers`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    pub id: i64,
    pub version: String,
    pub at: i64,
    pub postponed_to: Option<i64>,
    pub cancelled_at: Option<i64>,
    pub closing_at: Option<i64>,
    pub closed_at: Option<i64>,
    pub failure: Option<Failure>,
    pub dump: Option<String>,
    pub opened_at: Option<i64>,
    pub upgrader: Option<i64>,
    pub upgrading_at: Option<i64>,
    pub upgraded_at: Option<i64>,
}

impl Change {
    pub fn step(&self) -> Step {
        if self.cancelled_at.is_some() {
            Step::Cancelled
        } else if self.upgraded_at.is_some() {
            Step::Done
        } else if self.upgrading_at.is_some() {
            Step::Upgrading
        } else if self.opened_at.is_some() {
            Step::Open
        } else if self.closed_at.is_some() {
            Step::BackingUp
        } else if self.closing_at.is_some() {
            Step::Closing
        } else {
            Step::Planned
        }
    }

    pub fn starts_at(&self) -> i64 {
        self.postponed_to.map_or(self.at, |to| to.max(self.at))
    }

    pub fn is_about(&self, next: &NextResolve) -> bool {
        self.version == next.resolve.version && self.at == next.at
    }

    /// No workstation has opened the library with the next version: the
    /// admin can still postpone or cancel.
    pub fn can_be_undone(&self) -> bool {
        !matches!(self.step(), Step::Upgrading | Step::Done | Step::Cancelled)
    }

    pub(super) fn accepts(&self, installed: &str) -> bool {
        version(&self.version).accepts(installed)
    }
}

fn version(version: &str) -> RequiredResolve {
    RequiredResolve {
        version: version.to_owned(),
        ..RequiredResolve::default()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct World {
    pub now: i64,
    /// The team has a shared library: there is something to protect.
    pub library: bool,
    /// What keeps a backup from reaching a depot.
    pub missing: Option<Failure>,
    /// A workstation is in the library, or was a moment ago.
    pub in_use: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// Ask people to quit Resolve, and let nobody new in.
    Close,
    /// The backup could not reach a depot any more: people work meanwhile.
    StepBack,
    /// Nobody is left in the library.
    Shut,
    /// The clock went back: the library was closed later than now.
    ShutAgain,
    /// Too long without a backup: the library opens again on its version.
    GiveUp,
    /// No library to protect, so nothing to wait for.
    OpenAtOnce,
}

/// The next move, `None` to wait. While the library is closed, making the
/// backup is the work of the caller.
pub fn next(change: &Change, world: World) -> Option<Move> {
    match change.step() {
        Step::Planned if world.now < change.starts_at() => None,
        Step::Planned if !world.library => Some(Move::OpenAtOnce),
        // Closing the library again is for a person to decide.
        Step::Planned if change.failure.is_some() || world.missing.is_some() => None,
        Step::Planned => Some(Move::Close),
        Step::Closing if world.missing.is_some() => Some(Move::StepBack),
        Step::Closing if world.in_use => None,
        Step::Closing => Some(Move::Shut),
        Step::BackingUp => {
            let closed = world.now - change.closed_at.unwrap_or(world.now);
            if closed < -CLOCK_SKEW {
                Some(Move::ShutAgain)
            } else {
                (closed >= PATIENCE).then_some(Move::GiveUp)
            }
        }
        _ => None,
    }
}

/// A workstation that opens a connection to the library.
#[derive(Debug, Clone, Copy)]
pub struct Caller<'a> {
    pub machine: i64,
    /// `None`: Banc does not find Resolve there.
    pub installed: Option<&'a str>,
    /// It is in the library, or was a moment ago.
    pub inside: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    In,
    /// In, alone, to upgrade the library.
    InToUpgrade,
    /// Its Resolve would upgrade the library before the backup.
    TooEarly,
    Closed,
    /// Its Resolve is not the version of the library.
    Outdated,
    /// Another workstation upgrades the library.
    WaitForTurn,
}

/// Whether to let it in. `turn_lost`: the machine that had the turn has been
/// away for too long.
pub fn admit(
    change: &Change,
    manifest: Option<&Manifest>,
    caller: Caller<'_>,
    turn_lost: bool,
) -> Gate {
    let in_force = in_force(Some(change), manifest);
    let fits = |wanted: &RequiredResolve| {
        caller
            .installed
            .is_some_and(|installed| wanted.accepts(installed))
    };
    match change.step() {
        // Any other version was let in before there was a change to protect.
        Step::Planned | Step::Closing | Step::Cancelled
            if caller.installed.is_some_and(|found| change.accepts(found))
                && !in_force.as_ref().is_some_and(&fits) =>
        {
            Gate::TooEarly
        }
        Step::Planned | Step::Cancelled => Gate::In,
        Step::Closing if caller.inside => Gate::In,
        Step::Closing | Step::BackingUp | Step::Unknown => Gate::Closed,
        Step::Open | Step::Upgrading => match change.upgrader {
            _ if !fits(&version(&change.version)) => Gate::Outdated,
            Some(machine) if machine == caller.machine => Gate::In,
            Some(_) if !turn_lost => Gate::WaitForTurn,
            _ => Gate::InToUpgrade,
        },
        Step::Done if in_force.as_ref().is_none_or(fits) => Gate::In,
        Step::Done => Gate::Outdated,
    }
}

/// The version of the shared library, as far as the manifests say.
pub fn in_force(change: Option<&Change>, manifest: Option<&Manifest>) -> Option<RequiredResolve> {
    let manifest = manifest?;
    let upgraded = change.filter(|change| {
        let about = |next| change.is_about(next);
        matches!(change.step(), Step::Upgrading | Step::Done)
            && manifest.resolve_next.as_ref().is_some_and(about)
    });
    match upgraded {
        Some(change) => Some(version(&change.version)),
        None => manifest.resolve.clone(),
    }
}

/// Why a manifest cannot be published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Another version for a library that has no backup yet.
    NeedsSwitchover,
    /// The library is being upgraded: the change goes to its end first.
    Running,
    /// This very change was cancelled.
    Cancelled,
}

/// Whether `new` leaves the shared library alone, or changes its version the
/// long way.
pub fn may_publish(
    library: bool,
    change: Option<&Change>,
    published: Option<&Manifest>,
    new: &Manifest,
) -> Result<(), Refused> {
    let same = new
        .resolve_next
        .as_ref()
        .zip(change)
        .is_some_and(|(next, change)| change.is_about(next));
    match change.map(Change::step) {
        Some(Step::Cancelled) if same => return Err(Refused::Cancelled),
        Some(Step::Upgrading) if !same => return Err(Refused::Running),
        Some(Step::Upgrading | Step::Done) if same => return Ok(()),
        _ => {}
    }
    let kept = match (in_force(change, published), &new.resolve) {
        (Some(before), Some(after)) => before.same_as(after),
        // The team chooses its first version, or gives up choosing.
        _ => true,
    };
    if kept || !library {
        Ok(())
    } else {
        Err(Refused::NeedsSwitchover)
    }
}

/// What the next manifest should say of Resolve: a change that is over
/// leaves the new version in force, or no trace.
pub fn settle(change: Option<&Change>, manifest: &mut Manifest) {
    let about = |next: &NextResolve| change.is_some_and(|change| change.is_about(next));
    if !manifest.resolve_next.as_ref().is_some_and(about) {
        return;
    }
    match change.map(Change::step) {
        Some(Step::Done) => {
            manifest.resolve = manifest.resolve_next.take().map(|next| next.resolve);
        }
        Some(Step::Cancelled) => manifest.resolve_next = None,
        _ => {}
    }
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
