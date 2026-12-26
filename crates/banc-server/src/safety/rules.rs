//! What the copies of a content are worth. Without database, network or
//! clock.
//!
//! The catalog holds what machines said, sometimes long ago. A copy counts
//! while something still speaks for it: its machine was heard lately, its
//! disk is plugged in, and a depot read the file again in the last months.
//! The others are not nothing, but nobody can promise them.

use banc_proto::folders::Layout;
use banc_proto::machine::Storage;
use banc_proto::project::Class;
use serde::Serialize;

const DAY: i64 = 24 * 3600;
/// A depot never sleeps: the same limit as for the backups it keeps.
pub const DEPOT_SILENT: i64 = crate::backup::LATE;
/// Longer than a weekend and a few days off.
pub const WORKSTATION_SILENT: i64 = 7 * DAY;
/// A depot reads each file again every 30 days: two checks were missed.
pub const UNCHECKED: i64 = 90 * DAY;

/// What the loss of a content would mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Made again from its original.
    Proxy,
    /// Media, exports, and versions of a project.
    Work,
    /// A rush: nobody can shoot it again.
    Original,
}

impl Kind {
    pub fn of(layout: Layout, path: &str) -> Self {
        match layout.class_of(path) {
            Class::Original => Self::Original,
            Class::Proxy => Self::Proxy,
            Class::Media | Class::Export => Self::Work,
        }
    }
}

/// A machine of the team, as far as its copies are concerned.
#[derive(Debug, Clone, Copy)]
pub struct Witness {
    pub depot: bool,
    pub last_seen_at: Option<i64>,
    pub storage: Option<Storage>,
}

/// Whether a machine was not heard for too long to speak for its files.
/// `restored`: when this server was last rebuilt from a backup. What it knew
/// before is only a memory until the machine comes back.
pub fn is_silent(machine: &Witness, now: i64, restored: i64) -> bool {
    let limit = if machine.depot {
        DEPOT_SILENT
    } else {
        WORKSTATION_SILENT
    };
    machine
        .last_seen_at
        .is_none_or(|seen| seen < restored || now - seen > limit)
}

/// Whether a copy on this machine counts today. `confirmed_at`: when it was
/// last announced or read again.
pub fn counts(machine: &Witness, confirmed_at: i64, now: i64, restored: i64) -> bool {
    let unplugged = machine.storage.is_some_and(|storage| storage.missing);
    let unchecked = machine.depot && now - confirmed_at > UNCHECKED;
    !is_silent(machine, now, restored) && !unplugged && !unchecked
}

/// The copy of one machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copy {
    pub machine: i64,
    pub depot: bool,
    /// See [`counts`].
    pub counts: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Safe,
    /// A rush that only a depot has, because the workstations gave theirs up
    /// through [`crate::release`]. Losing that depot would lose it, and the
    /// team knows.
    Offloaded,
    /// Enough copies were announced, but not enough of them count today.
    Unsure,
    /// One machine holds it, and losing that machine would lose it.
    Alone,
    /// The depot found its copy damaged, and nobody else has it.
    Damaged,
    /// No machine says that it has it.
    Missing,
}

/// An original needs two machines. For the rest the depot alone is enough:
/// this is what freeing space leaves (section 5 of the plan). `offloaded`: the
/// last workstation that had it gave it up on purpose. It only excuses an
/// original whose one copy is a good one, on a depot.
pub fn standing(kind: Kind, copies: &[Copy], damaged: bool, offloaded: bool) -> Standing {
    let enough = |counted: bool| {
        let mut found = copies.iter().filter(|copy| copy.counts || !counted);
        let depot = kind != Kind::Original && found.clone().any(|copy| copy.depot);
        depot || found.nth(1).is_some()
    };
    if kind == Kind::Proxy || enough(true) {
        Standing::Safe
    } else if enough(false) {
        Standing::Unsure
    } else if !copies.is_empty() {
        let promised = copies.iter().all(|copy| copy.depot && copy.counts);
        if offloaded && promised && !damaged {
            Standing::Offloaded
        } else {
            Standing::Alone
        }
    } else if damaged {
        Standing::Damaged
    } else {
        Standing::Missing
    }
}

/// The worst first. `None`: nothing to list.
pub fn rank(kind: Kind, standing: Standing) -> Option<u8> {
    let first = match standing {
        Standing::Safe => return None,
        Standing::Missing => 0,
        Standing::Damaged => 2,
        Standing::Alone => 4,
        Standing::Unsure => 6,
        Standing::Offloaded => 8,
    };
    Some(first + u8::from(kind != Kind::Original))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1000 * DAY;

    fn copy(machine: i64, depot: bool, counts: bool) -> Copy {
        Copy {
            machine,
            depot,
            counts,
        }
    }

    #[test]
    fn a_rush_needs_two_machines_and_the_rest_the_depot() {
        use Standing::{Alone, Missing, Safe};
        let (desk, other, depot) = (
            copy(1, false, true),
            copy(2, false, true),
            copy(3, true, true),
        );
        for (copies, rush, work) in [
            (vec![], Missing, Missing),
            (vec![desk], Alone, Alone),
            (vec![depot], Alone, Safe),
            (vec![desk, other], Safe, Safe),
            (vec![desk, depot], Safe, Safe),
        ] {
            assert_eq!(
                standing(Kind::Original, &copies, false, false),
                rush,
                "{copies:?}"
            );
            assert_eq!(
                standing(Kind::Work, &copies, false, false),
                work,
                "{copies:?}"
            );
            assert_eq!(standing(Kind::Proxy, &copies, false, false), Safe);
        }
    }

    #[test]
    fn a_copy_that_nobody_can_promise_is_never_safe() {
        let (gone, lost_depot) = (copy(1, false, false), copy(3, true, false));
        let desk = copy(2, false, true);
        for kind in [Kind::Original, Kind::Work] {
            assert_eq!(
                standing(kind, &[gone, desk], false, false),
                Standing::Unsure
            );
            assert_eq!(
                standing(kind, &[gone, lost_depot], false, false),
                Standing::Unsure
            );
            assert_eq!(standing(kind, &[gone], false, false), Standing::Alone);
            // A damaged copy is not one, and says where to look.
            assert_eq!(standing(kind, &[], true, false), Standing::Damaged);
            assert_eq!(standing(kind, &[desk], true, false), Standing::Alone);
        }
        assert_eq!(
            standing(Kind::Original, &[lost_depot], false, false),
            Standing::Alone
        );
        assert_eq!(
            standing(Kind::Work, &[lost_depot], false, false),
            Standing::Unsure
        );
    }

    #[test]
    fn only_a_good_copy_on_a_depot_is_there_by_choice() {
        use Standing::{Alone, Damaged, Missing, Offloaded, Safe, Unsure};
        let (desk, depot, second) = (
            copy(1, false, true),
            copy(3, true, true),
            copy(4, true, true),
        );
        let silent = copy(3, true, false);
        for (copies, damaged, expected) in [
            (&[depot][..], false, Offloaded),
            // Silent, unplugged or not read for months.
            (&[silent], false, Alone),
            // Another depot found its copy damaged.
            (&[depot], true, Alone),
            (&[], true, Damaged),
            (&[], false, Missing),
            (&[desk], false, Alone),
            (&[second, silent], false, Unsure),
            (&[second, depot], false, Safe),
            (&[desk, depot], false, Safe),
        ] {
            let found = standing(Kind::Original, copies, damaged, true);
            assert_eq!(found, expected, "{copies:?} {damaged}");
        }
        // Nothing to excuse.
        assert_eq!(standing(Kind::Original, &[depot], false, false), Alone);
        assert_eq!(standing(Kind::Work, &[depot], false, true), Safe);
        assert_eq!(standing(Kind::Work, &[desk], false, true), Alone);
        assert_eq!(standing(Kind::Work, &[silent], false, true), Unsure);
    }

    #[test]
    fn a_machine_speaks_for_its_files_for_a_while() {
        let machine = |depot, seen| Witness {
            depot,
            last_seen_at: seen,
            storage: None,
        };
        let silent = |depot, seen| is_silent(&machine(depot, seen), NOW, 0);
        assert!(silent(false, None));
        assert!(!silent(false, Some(NOW - WORKSTATION_SILENT)));
        assert!(silent(false, Some(NOW - WORKSTATION_SILENT - 1)));
        assert!(!silent(true, Some(NOW - DEPOT_SILENT)));
        assert!(silent(true, Some(NOW - DEPOT_SILENT - 1)));
        // Known from the backup only, however fresh.
        let known = machine(true, Some(NOW - 60));
        assert!(is_silent(&known, NOW, NOW - 30));
        assert!(!is_silent(&known, NOW, NOW - 60));
    }

    #[test]
    fn an_unplugged_disk_and_an_unread_file_do_not_count() {
        let mut machine = Witness {
            depot: false,
            last_seen_at: Some(NOW),
            storage: Some(Storage::default()),
        };
        let old = NOW - UNCHECKED - 1;
        // A workstation reads nothing again: its word is enough.
        assert!(counts(&machine, old, NOW, 0));
        machine.storage = Some(Storage::MISSING);
        assert!(!counts(&machine, NOW, NOW, 0));
        machine.storage = None;
        machine.depot = true;
        assert!(counts(&machine, old + 1, NOW, 0));
        assert!(!counts(&machine, old, NOW, 0));
    }

    #[test]
    fn rushes_come_first_among_equals() {
        let mut ranks = Vec::new();
        for standing in [
            Standing::Missing,
            Standing::Damaged,
            Standing::Alone,
            Standing::Unsure,
            Standing::Offloaded,
        ] {
            for kind in [Kind::Original, Kind::Work] {
                ranks.push(rank(kind, standing).unwrap());
            }
        }
        assert!(ranks.is_sorted(), "{ranks:?}");
        assert_eq!(rank(Kind::Original, Standing::Safe), None);
    }
}
