//! Which disks can hold the Banc volume.

use banc_proto::local::Disk;

/// A disk or a partition as the system describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Candidate {
    pub disk: Disk,
    /// What the system calls it at this moment: `disk3`, `D:\`, `/mnt/data`.
    pub place: String,
    pub kind: Kind,
    /// A file system that keeps permissions and survives a cable pulled out:
    /// APFS, NTFS, ReFS, ext4, XFS, Btrfs, F2FS.
    pub suitable: bool,
    pub read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Fixed,
    /// A USB stick, a camera card, an optical disc: made to be taken away.
    Removable,
    Network,
    /// The content of a file on another disk.
    Image,
    /// What the system needs to start, to repair itself or to back up.
    Reserved,
}

/// The candidates that can hold the volume, the preferred one first. The
/// Banc volume itself never is a candidate.
pub(super) fn usable(found: Vec<Candidate>) -> Vec<Candidate> {
    let mut usable: Vec<Candidate> = found
        .into_iter()
        .filter(|one| one.kind == Kind::Fixed && one.suitable && !one.read_only)
        .collect();
    usable.sort_by(|a, b| {
        let rank = |one: &Candidate| (one.disk.internal, one.disk.free);
        rank(b).cmp(&rank(a)).then(a.disk.id.cmp(&b.disk.id))
    });
    usable.dedup_by(|a, b| a.disk.id == b.disk.id);
    usable
}

/// The disk Banc takes when nobody chooses: the internal one with the most
/// free space, or an external one on a machine without any.
pub fn preferred(disks: &[Disk]) -> Option<&Disk> {
    disks.iter().max_by_key(|disk| (disk.internal, disk.free))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: &str, internal: bool, free: u64) -> Candidate {
        Candidate {
            disk: Disk {
                id: id.to_owned(),
                name: id.to_owned(),
                free,
                total: 1000,
                internal,
            },
            place: id.to_owned(),
            kind: Kind::Fixed,
            suitable: true,
            read_only: false,
        }
    }

    fn ids(found: Vec<Candidate>) -> Vec<String> {
        usable(found).into_iter().map(|one| one.disk.id).collect()
    }

    #[test]
    fn the_roomiest_internal_disk_comes_first() {
        let found = vec![
            candidate("system", true, 100),
            candidate("external", false, 900),
            candidate("data", true, 300),
        ];
        assert_eq!(ids(found.clone()), ["data", "system", "external"]);
        let disks: Vec<Disk> = found.into_iter().map(|one| one.disk).collect();
        assert_eq!(preferred(&disks).unwrap().id, "data");
        assert_eq!(preferred(&disks[1..2]).unwrap().id, "external");
        assert_eq!(preferred(&[]), None);
    }

    #[test]
    fn only_fixed_disks_that_can_be_written() {
        let with = |change: fn(&mut Candidate)| {
            let mut one = candidate("x", true, 1);
            change(&mut one);
            ids(vec![one]).len()
        };
        assert_eq!(with(|_| {}), 1);
        assert_eq!(with(|one| one.kind = Kind::Removable), 0);
        assert_eq!(with(|one| one.kind = Kind::Network), 0);
        assert_eq!(with(|one| one.kind = Kind::Image), 0);
        assert_eq!(with(|one| one.kind = Kind::Reserved), 0);
        assert_eq!(with(|one| one.suitable = false), 0);
        assert_eq!(with(|one| one.read_only = true), 0);
    }
}
