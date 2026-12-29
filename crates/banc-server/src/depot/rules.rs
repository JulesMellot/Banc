//! Where a file stands on one depot. Without database, network or clock.
//!
//! What a copy is worth is not decided here: see [`crate::safety::rules`].

use banc_proto::folders::Layout;
use banc_proto::project::Class;
use serde::Serialize;

/// Where a file that the depot should hold stands there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Held,
    /// The depot said it had it, and nothing speaks for that copy today.
    Unsure,
    /// Not there. The depot and somebody who has it are connected.
    Coming,
    /// Not there, and the depot or everyone who has it is away.
    Waiting,
    /// Not there: the depot found its copy damaged, and nobody has another.
    Damaged,
    /// Not there, and nobody says that they have it.
    Missing,
}

/// `here`: whether the copy of the depot counts, `None` without one.
/// `others`: whether each other place that has the file can give it now.
pub fn state(here: Option<bool>, connected: bool, others: &[bool], damaged: bool) -> State {
    match here {
        Some(true) => State::Held,
        Some(false) => State::Unsure,
        None if others.is_empty() && damaged => State::Damaged,
        None if others.is_empty() => State::Missing,
        None if connected && others.contains(&true) => State::Coming,
        None => State::Waiting,
    }
}

/// What a content of the depot is there for. The first of two wins, when a
/// content has two places in the same project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    Original,
    Media,
    Export,
    Proxy,
    /// A version of the project.
    Version,
    /// A replaced revision or a retired file.
    Past,
}

impl Use {
    pub fn of(layout: Layout, path: &str) -> Self {
        match layout.class_of(path) {
            Class::Original => Self::Original,
            Class::Media => Self::Media,
            Class::Export => Self::Export,
            Class::Proxy => Self::Proxy,
        }
    }
}

/// What the disk of the depot holds besides what the catalog knows: `None`
/// when the depot does not tell, or tells less than what Banc keeps there. Its
/// figure is only sent again when it moved by a tenth.
pub fn elsewhere(disk: Option<banc_proto::machine::Storage>, known: u64) -> Option<u64> {
    let disk = disk.filter(|disk| !disk.missing && disk.total > 0)?;
    disk.total.checked_sub(disk.available)?.checked_sub(known)
}

#[cfg(test)]
mod tests {
    use banc_proto::machine::Storage;

    use super::*;

    #[test]
    fn a_file_that_is_not_there_says_what_it_waits_for() {
        for (connected, others, damaged, expected) in [
            (true, &[true][..], false, State::Coming),
            (true, &[false, true], false, State::Coming),
            // The good copy replaces the damaged one.
            (true, &[true], true, State::Coming),
            (true, &[false], false, State::Waiting),
            (false, &[true], false, State::Waiting),
            (true, &[], false, State::Missing),
            (false, &[], false, State::Missing),
            (true, &[], true, State::Damaged),
        ] {
            assert_eq!(
                state(None, connected, others, damaged),
                expected,
                "{connected} {others:?} {damaged}"
            );
        }
    }

    #[test]
    fn a_copy_that_does_not_count_is_never_said_to_be_there() {
        for connected in [true, false] {
            assert_eq!(state(Some(true), connected, &[], false), State::Held);
            assert_eq!(state(Some(false), connected, &[true], false), State::Unsure);
        }
    }

    #[test]
    fn what_matters_most_names_a_content() {
        let uses = [
            Use::of(Layout::Classic, "Rushes/a.mov"),
            Use::of(Layout::Classic, "Audio/a.wav"),
            Use::of(Layout::Classic, "Exports/a.mov"),
            Use::of(Layout::Classic, "Rushes/Proxy/a.mov"),
            Use::Version,
            Use::Past,
        ];
        assert!(uses.is_sorted(), "{uses:?}");
    }

    #[test]
    fn the_rest_of_the_disk_is_only_told_when_it_adds_up() {
        let disk = |available, total| {
            Some(Storage {
                missing: false,
                available,
                total,
            })
        };
        assert_eq!(elsewhere(disk(40, 100), 50), Some(10));
        assert_eq!(elsewhere(disk(40, 100), 60), Some(0));
        assert_eq!(elsewhere(disk(40, 100), 61), None);
        assert_eq!(elsewhere(disk(0, 0), 0), None);
        assert_eq!(elsewhere(Some(Storage::MISSING), 0), None);
        assert_eq!(elsewhere(None, 0), None);
    }
}
