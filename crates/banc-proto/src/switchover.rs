//! The day a team changes its version of Resolve.
//!
//! The signed manifest carries the next version, its installers and a date.
//! The server says how far the change is: whether the shared library is
//! closed, saved, and open to the next version. That word is not signed, and
//! can only hold a workstation back: [`in_force`] never gives a version
//! before its signed date.

use serde::{Deserialize, Serialize};

use crate::manifest::{Manifest, NextResolve, RequiredResolve};

/// How far the clocks of a workstation and of the server may be apart.
pub const CLOCK_SKEW: i64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The date has not come, or something is missing to begin.
    Planned,
    /// People finish and quit Resolve. Nobody new gets in.
    Closing,
    /// The library is closed, until a depot confirms its backup.
    BackingUp,
    /// Workstations install the next version.
    Open,
    /// One workstation opens the library, and Resolve upgrades it.
    Upgrading,
    Done,
    Cancelled,
    /// From a later server: nothing to conclude.
    #[serde(other)]
    Unknown,
}

impl Step {
    /// The next version is the one to have.
    fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::Upgrading | Self::Done)
    }
}

/// What the server says of a change, to one workstation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// With `at`, the change of the manifest this is about.
    pub version: String,
    pub at: i64,
    pub step: Step,
    /// The signed date, or a later one if the admin postponed it.
    pub starts_at: i64,
    /// The server's clock.
    pub now: i64,
    /// The workstation that upgrades the library while this one waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<String>,
}

impl Notice {
    fn is_about(&self, next: &NextResolve) -> bool {
        self.version == next.resolve.version && self.at == next.at
    }
}

/// Where a workstation stands in the change, for its window and the admin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    pub version: String,
    pub starts_at: i64,
    pub step: Step,
    /// The next version is installed, or its installer waits here.
    #[serde(default)]
    pub ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<String>,
    /// The clock of this workstation is wrong. If it is late, the change
    /// waits for it here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clock_off: bool,
}

/// The version to have now, and the one to prepare.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InForce {
    pub now: Option<RequiredResolve>,
    pub next: Option<RequiredResolve>,
    /// `None` without a change, or once it is cancelled.
    pub standing: Option<Standing>,
    /// In how many seconds the date comes on this clock, if that alone
    /// holds the change back here.
    pub again_in: Option<u64>,
}

/// Reads the manifest at this moment. `notice` is the last word of the
/// server. Without one, or about another change, nothing changes.
pub fn in_force(manifest: &Manifest, notice: Option<&Notice>, now: i64) -> InForce {
    let current = manifest.resolve.clone();
    let Some(next) = &manifest.resolve_next else {
        return InForce {
            now: current,
            ..InForce::default()
        };
    };
    let notice = notice.filter(|notice| notice.is_about(next));
    let mut standing = Standing {
        version: next.resolve.version.clone(),
        starts_at: next.at,
        step: Step::Planned,
        ready: false,
        waits_for: None,
        clock_off: false,
    };
    if let Some(notice) = notice {
        if notice.step == Step::Cancelled {
            return InForce {
                now: current,
                ..InForce::default()
            };
        }
        standing.step = notice.step;
        standing.starts_at = notice.starts_at.max(next.at);
        standing.waits_for.clone_from(&notice.waits_for);
    }
    // The signature gives the date: before it, no word of the server counts.
    let early = next.at - now;
    if standing.step.is_open() && early <= CLOCK_SKEW {
        return InForce {
            now: Some(next.resolve.clone()),
            next: None,
            standing: Some(standing),
            again_in: None,
        };
    }
    let held = standing.step.is_open();
    if held {
        standing.step = Step::Planned;
        standing.clock_off = true;
    }
    InForce {
        now: current,
        next: Some(next.resolve.clone()),
        standing: Some(standing),
        again_in: held.then(|| (early - CLOCK_SKEW).unsigned_abs()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: i64 = 1_800_000_000;

    fn resolve(version: &str) -> RequiredResolve {
        RequiredResolve {
            version: version.to_owned(),
            ..RequiredResolve::default()
        }
    }

    fn manifest() -> Manifest {
        Manifest {
            version: 3,
            resolve: Some(resolve("21.1")),
            resolve_next: Some(NextResolve {
                at: AT,
                resolve: resolve("21.2"),
            }),
            packages: Vec::new(),
            limits: Default::default(),
        }
    }

    fn notice(step: Step) -> Notice {
        Notice {
            version: "21.2".to_owned(),
            at: AT,
            step,
            starts_at: AT,
            now: AT,
            waits_for: None,
        }
    }

    fn versions(found: &InForce) -> (Option<&str>, Option<&str>) {
        let version = |of: &Option<RequiredResolve>| of.as_ref().map(|r| r.version.clone());
        let of = |of: Option<String>| match of.as_deref() {
            Some("21.1") => Some("21.1"),
            Some("21.2") => Some("21.2"),
            _ => None,
        };
        (of(version(&found.now)), of(version(&found.next)))
    }

    const BEFORE: (Option<&str>, Option<&str>) = (Some("21.1"), Some("21.2"));
    const AFTER: (Option<&str>, Option<&str>) = (Some("21.2"), None);

    #[test]
    fn without_a_change_the_manifest_is_the_answer() {
        let mut plain = manifest();
        plain.resolve_next = None;
        let found = in_force(&plain, Some(&notice(Step::Open)), AT);
        assert_eq!(versions(&found), (Some("21.1"), None));
        assert_eq!(found.standing, None);
    }

    #[test]
    fn the_date_alone_changes_nothing() {
        for now in [AT - 1, AT, AT + 7 * 86_400] {
            assert_eq!(versions(&in_force(&manifest(), None, now)), BEFORE);
            for step in [Step::Planned, Step::Closing, Step::BackingUp, Step::Unknown] {
                let found = in_force(&manifest(), Some(&notice(step)), now);
                assert_eq!(versions(&found), BEFORE, "{step:?}");
                assert_eq!(found.standing.unwrap().step, step);
            }
        }
    }

    #[test]
    fn an_open_change_brings_the_next_version_even_weeks_later() {
        for step in [Step::Open, Step::Upgrading, Step::Done] {
            for now in [AT, AT + 7 * 86_400] {
                let found = in_force(&manifest(), Some(&notice(step)), now);
                assert_eq!(versions(&found), AFTER, "{step:?}");
                assert_eq!(found.standing.unwrap().step, step);
            }
        }
    }

    #[test]
    fn the_server_cannot_bring_the_signed_date_forward() {
        let found = in_force(&manifest(), Some(&notice(Step::Open)), AT - 86_400);
        assert_eq!(versions(&found), BEFORE);
        let standing = found.standing.unwrap();
        assert!(standing.clock_off, "or this clock is a day late");
        assert_eq!(standing.step, Step::Planned);
        assert_eq!(found.again_in, Some(86_400 - 300));
        // Two clocks are never quite the same.
        let found = in_force(&manifest(), Some(&notice(Step::Open)), AT - CLOCK_SKEW);
        assert_eq!(versions(&found), AFTER);
        // Nor can it show an earlier one.
        let early = Notice {
            starts_at: 1,
            ..notice(Step::Planned)
        };
        let shown = in_force(&manifest(), Some(&early), AT).standing.unwrap();
        assert_eq!(shown.starts_at, AT);
    }

    #[test]
    fn a_word_about_another_change_does_not_count() {
        let mut other = notice(Step::Done);
        other.version = "21.3".to_owned();
        assert_eq!(versions(&in_force(&manifest(), Some(&other), AT)), BEFORE);
        let mut moved = notice(Step::Done);
        moved.at = AT - 1;
        assert_eq!(versions(&in_force(&manifest(), Some(&moved), AT)), BEFORE);
    }

    #[test]
    fn a_cancelled_change_leaves_nothing_to_prepare() {
        let found = in_force(&manifest(), Some(&notice(Step::Cancelled)), AT);
        assert_eq!(versions(&found), (Some("21.1"), None));
        assert_eq!(found.standing, None);
    }
}
