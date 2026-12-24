//! What may stay and what may go, without disk, network or clock.
//!
//! A file that no depot has never appears here as one that can go, and even
//! then the caller asks the depot for a proof before it deletes anything.

use std::collections::HashSet;

/// Left free on the disk of the server: its database, the packages and the
/// backups are there too.
pub const RESERVE: u64 = 1024 * 1024 * 1024;

/// What a file takes on the disk, its outboard included: one pair of hashes
/// of 64 bytes per group of 16 KiB.
pub fn footprint(size: u64) -> u64 {
    size.saturating_add(size.div_ceil(256))
}

#[derive(Debug, Clone, Copy)]
pub struct Space {
    pub quota: u64,
    /// By every file of the cache, those on their way included.
    pub used: u64,
    /// What the disk still has to receive: files on their way to the cache,
    /// and packages.
    pub expected: u64,
    /// Free on the disk.
    pub available: u64,
}

/// How much has to go before this many more bytes fit, in the quota and on
/// the disk.
pub fn shortfall(space: &Space, more: u64) -> u64 {
    let quota = space.used.saturating_add(more).saturating_sub(space.quota);
    let needed = space.expected.saturating_add(more).saturating_add(RESERVE);
    quota.max(needed.saturating_sub(space.available))
}

/// Who uses a file of the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// A project that people work on shows it.
    Active,
    /// Only archived projects show it: nobody will ask for it.
    Archived,
    /// Nothing shows it any more: an older revision, a retired file.
    Past,
}

/// A complete file of the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub blob: i64,
    /// Its [`footprint`].
    pub bytes: u64,
    pub requests: i64,
    pub requested_at: i64,
    /// What the catalog says. Only a reason to ask the depot.
    pub at_depot: bool,
    pub used: Use,
}

impl Kept {
    /// Whether it has no reason to stay, even with room left.
    fn is_over(&self, now: i64, expire: i64) -> bool {
        match self.used {
            Use::Active => false,
            Use::Archived => true,
            Use::Past => now.saturating_sub(self.requested_at) >= expire,
        }
    }
}

/// The next file to ask the depot about, then to delete if it proves that it
/// has it. First those of the archived projects, and those that no project
/// shows and nobody asked for since `expire` seconds. Then, while `short`
/// bytes lack, the least requested. `tried`: the depot was asked, in vain.
///
/// Nothing goes for lack of space if that would not make enough of it.
pub fn next_to_leave(
    files: &[Kept],
    now: i64,
    expire: i64,
    short: u64,
    tried: &HashSet<i64>,
) -> Option<Kept> {
    let candidates = || {
        files
            .iter()
            .filter(|file| file.at_depot && !tried.contains(&file.blob))
    };
    let expired = candidates()
        .filter(|file| file.is_over(now, expire))
        .min_by_key(|file| (file.requested_at, file.blob));
    if expired.is_some() {
        return expired.copied();
    }
    let freed: u64 = candidates().map(|file| file.bytes).sum();
    if short == 0 || freed < short {
        return None;
    }
    candidates()
        .min_by_key(|file| (file.requests, file.requested_at, file.blob))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 3600;
    const NOW: i64 = 100 * DAY;

    fn kept(blob: i64, requests: i64, days: i64, at_depot: bool) -> Kept {
        Kept {
            blob,
            bytes: 10,
            requests,
            requested_at: NOW - days * DAY,
            at_depot,
            used: Use::Past,
        }
    }

    fn used(used: Use, kept: Kept) -> Kept {
        Kept { used, ..kept }
    }

    fn order(files: &[Kept], short: u64) -> Vec<i64> {
        let mut files = files.to_vec();
        let mut short = short;
        let mut gone = Vec::new();
        while let Some(next) = next_to_leave(&files, NOW, 30 * DAY, short, &HashSet::new()) {
            files.retain(|file| file.blob != next.blob);
            short = short.saturating_sub(next.bytes);
            gone.push(next.blob);
        }
        gone
    }

    #[test]
    fn the_least_requested_first_and_no_more_than_needed() {
        let files = [
            kept(1, 5, 1, true),
            kept(2, 0, 1, true),
            kept(3, 0, 2, true),
            kept(4, 1, 20, true),
        ];
        assert_eq!(order(&files, 0), [0; 0]);
        assert_eq!(order(&files, 1), [3]);
        assert_eq!(order(&files, 25), [3, 2, 4]);
        assert_eq!(order(&files, 40), [3, 2, 4, 1]);
    }

    #[test]
    fn nothing_goes_when_it_would_not_be_enough() {
        let files = [kept(1, 0, 1, true), kept(2, 0, 1, false)];
        assert_eq!(order(&files, 11), [0; 0]);
        assert_eq!(order(&files, u64::MAX), [0; 0]);
    }

    #[test]
    fn an_expired_file_goes_even_with_room_left() {
        let files = [
            kept(1, 50, 30, true),
            kept(2, 0, 29, true),
            kept(3, 0, 90, true),
        ];
        assert_eq!(order(&files, 0), [3, 1]);
    }

    #[test]
    fn the_files_of_active_projects_stay_and_those_of_archived_ones_go() {
        let files = [
            used(Use::Active, kept(1, 0, 900, true)),
            used(Use::Archived, kept(2, 50, 0, true)),
            kept(3, 0, 31, true),
            kept(4, 9, 1, true),
        ];
        assert_eq!(order(&files, 0), [3, 2]);
        // An active project gives way too when room is needed.
        assert_eq!(order(&files, 35), [3, 2, 1, 4]);
    }

    #[test]
    fn a_file_the_depot_does_not_have_never_goes() {
        let files = [
            kept(1, 0, 1000, false),
            used(Use::Archived, kept(2, 0, 0, false)),
        ];
        for short in [0, 1, 20, u64::MAX] {
            assert_eq!(order(&files, short), [0; 0]);
        }
    }

    #[test]
    fn a_file_the_depot_did_not_prove_is_skipped() {
        let files = [kept(1, 0, 40, true), kept(2, 0, 1, true)];
        let tried = HashSet::from([1]);
        let next = |short| next_to_leave(&files, NOW, 30 * DAY, short, &tried);
        assert_eq!(next(0), None);
        assert_eq!(next(10).map(|file| file.blob), Some(2));
        // What is left is no longer enough.
        assert_eq!(next(11), None);
    }

    #[test]
    fn the_quota_and_the_disk_both_count() {
        let space = Space {
            quota: 100,
            used: 60,
            expected: 0,
            available: RESERVE + 1000,
        };
        assert_eq!(shortfall(&space, 40), 0);
        assert_eq!(shortfall(&space, 41), 1);
        let packages = Space {
            expected: 990,
            ..space
        };
        assert_eq!(shortfall(&packages, 10), 0);
        assert_eq!(shortfall(&packages, 30), 20);
        // Nothing arrives, but the database needs the disk.
        let full = Space {
            available: RESERVE - 7,
            ..space
        };
        assert_eq!(shortfall(&full, 0), 7);
        assert_eq!(shortfall(&space, u64::MAX), u64::MAX - 100);
    }

    #[test]
    fn the_footprint_counts_the_outboard() {
        assert_eq!(footprint(0), 0);
        assert_eq!(footprint(16 * 1024), 16 * 1024 + 64);
        assert_eq!(footprint(u64::MAX), u64::MAX);
    }
}
