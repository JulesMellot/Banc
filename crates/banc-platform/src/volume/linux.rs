//! `/Volumes/Banc` is a folder on the system disk, or a link to the folder
//! `Banc` at the root of another disk. A mount or a link that the
//! administrator made beforehand is used as is.

use std::fs::Permissions;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

use banc_proto::local::Disk;
use rustix::fs::{mkdirat, open, openat, statvfs, Mode, OFlags};
use rustix::io::Errno;

use super::disks::{Candidate, Kind};
use super::{is_reusable, read_id, Place, VolumeError};

pub(super) const PATH: &str = super::UNIX_PATH;
/// On another disk than the system's.
const FOLDER: &str = "Banc";
const SYS_BLOCK: &str = "/sys/class/block";
const BY_UUID: &str = "/dev/disk/by-uuid";
const FILE_SYSTEMS: &[&str] = &["ext2", "ext3", "ext4", "xfs", "btrfs", "f2fs"];
/// Partitions made for the system, not for rushes.
const SYSTEM_MOUNTS: &[&str] = &[
    "/boot",
    "/efi",
    "/etc",
    "/nix",
    "/opt",
    "/recovery",
    "/snap",
    "/tmp",
    "/usr",
    "/var",
];

pub(super) fn look(_thorough: bool) -> Result<Place> {
    let expected = std::fs::read_to_string("/etc/fstab").is_ok_and(|text| in_fstab(&text, PATH));
    let mounted = || Ok::<_, Error>(mounts()?.iter().any(|mount| mount.point == Path::new(PATH)));
    look_at(Path::new(PATH), expected && !mounted()?)
}

/// `unmounted`: a disk should be mounted here, and is not. Its mount point
/// is then an ordinary folder of the system disk.
fn look_at(path: &Path, unmounted: bool) -> Result<Place> {
    let found = match path.symlink_metadata() {
        Ok(found) => found,
        Err(error) if error.kind() == ErrorKind::NotFound && !unmounted => return Ok(Place::Free),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Place::Away),
        Err(error) => return Err(error),
    };
    Ok(if unmounted {
        Place::Away
    } else if path.is_dir() {
        Place::Volume { id: read_id(path) }
    } else if found.is_symlink() {
        Place::Away
    } else {
        Place::Taken
    })
}

fn in_fstab(text: &str, point: &str) -> bool {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_whitespace().nth(1))
        .any(|field| unescape(field).trim_end_matches('/') == point)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Mount {
    point: PathBuf,
    read_only: bool,
    file_system: String,
    source: String,
}

fn mounts() -> Result<Vec<Mount>> {
    Ok(parse_mounts(&std::fs::read_to_string(
        "/proc/self/mountinfo",
    )?))
}

/// `36 35 98:0 / /mnt/data rw,noatime master:1 - ext4 /dev/sdb1 rw`
fn parse_mounts(text: &str) -> Vec<Mount> {
    let parse = |line: &str| {
        let (before, after) = line.split_once(" - ")?;
        let before: Vec<&str> = before.split(' ').collect();
        let after: Vec<&str> = after.split(' ').collect();
        let read_only = |options: &str| options.split(',').any(|option| option == "ro");
        Some(Mount {
            point: unescape(before.get(4)?).into(),
            read_only: read_only(before.get(5)?) || after.get(2).is_some_and(|o| read_only(o)),
            file_system: (*after.first()?).to_owned(),
            source: unescape(after.get(1)?),
        })
    };
    text.lines().filter_map(parse).collect()
}

/// Spaces and the like are written `\040`.
fn unescape(field: &str) -> String {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = (*first == b'\\')
            .then(|| tail.get(..3))
            .flatten()
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        match code {
            Some(code) => {
                bytes.push(code);
                rest = &tail[3..];
            }
            None => {
                bytes.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The device behind a mount and the identifier of its file system.
fn uuids() -> Vec<(PathBuf, String)> {
    let entries = std::fs::read_dir(BY_UUID).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let device = entry.path().canonicalize().ok()?;
            Some((device, entry.file_name().into_string().ok()?))
        })
        .collect()
}

fn uuid_of<'a>(uuids: &'a [(PathBuf, String)], source: &str) -> Option<&'a str> {
    let device = Path::new(source).canonicalize().ok()?;
    let found = uuids.iter().find(|(path, _)| *path == device)?;
    Some(&found.1)
}

/// What the kernel says about a block device, `sda1` or `dm-0`. `None`: made
/// by a driver Banc does not know.
fn kind_of(blocks: &Path, name: &str, depth: u8) -> Option<(Kind, bool)> {
    if name.starts_with("loop") {
        return Some((Kind::Image, false));
    }
    if ["nbd", "rbd", "drbd"].iter().any(|p| name.starts_with(p)) {
        return Some((Kind::Network, false));
    }
    let device = blocks.join(name).canonicalize().ok()?;
    // Encryption, volume groups, software RAID: as good as what is below.
    let below: Vec<_> = std::fs::read_dir(device.join("slaves"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    if !below.is_empty() && depth > 0 {
        let mut internal = true;
        for name in below {
            let (kind, inside) = kind_of(blocks, &name, depth - 1)?;
            if kind != Kind::Fixed {
                return Some((kind, false));
            }
            internal &= inside;
        }
        return Some((Kind::Fixed, internal));
    }
    let shown = device.to_string_lossy();
    if shown.contains("/virtual/") {
        return None;
    }
    // A partition does not say it, its disk does.
    let removable = [device.join("removable"), device.join("../removable")]
        .iter()
        .find_map(|file| std::fs::read_to_string(file).ok())
        .is_some_and(|text| text.trim() == "1");
    let external = ["/usb", "/firewire", "/mmc_host/"];
    let internal = !external.iter().any(|bus| shown.contains(bus));
    let kind = if shown.contains("/session") {
        // iSCSI.
        Kind::Network
    } else if removable {
        Kind::Removable
    } else {
        Kind::Fixed
    };
    Some((kind, internal))
}

pub(super) fn plugged() -> Vec<PathBuf> {
    super::mounted_in(&[Path::new("/media"), Path::new("/run/media")])
}

pub(super) fn candidates() -> Result<Vec<Candidate>> {
    let uuids = uuids();
    let mut mounts = mounts()?;
    // A file system mounted several times is known by its shortest path.
    mounts.sort_by_key(|mount| mount.point.as_os_str().len());
    let mut found: Vec<Candidate> = Vec::new();
    for mount in mounts {
        let Some(id) = uuid_of(&uuids, &mount.source) else {
            continue;
        };
        if mount.point == Path::new(PATH) || found.iter().any(|one| one.disk.id == id) {
            continue;
        }
        let Ok(space) = statvfs(&mount.point) else {
            continue;
        };
        let device = Path::new(&mount.source).canonicalize()?;
        let name = device.file_name().unwrap_or_default().to_string_lossy();
        let Some((kind, internal)) = kind_of(Path::new(SYS_BLOCK), &name, 4) else {
            continue;
        };
        let place = mount.point.to_string_lossy().into_owned();
        let reserved = SYSTEM_MOUNTS.iter().any(|one| mount.point.starts_with(one));
        found.push(Candidate {
            disk: Disk {
                id: id.to_owned(),
                name: place.clone(),
                free: space.f_bavail.saturating_mul(space.f_frsize),
                total: space.f_blocks.saturating_mul(space.f_frsize),
                internal,
            },
            place,
            kind: if reserved { Kind::Reserved } else { kind },
            suitable: FILE_SYSTEMS.contains(&mount.file_system.as_str()),
            read_only: mount.read_only,
        });
    }
    Ok(found)
}

pub(super) fn create(chosen: &Candidate) -> std::result::Result<(), VolumeError> {
    create_at(Path::new(PATH), Path::new(&chosen.place))
}

fn create_at(path: &Path, mount: &Path) -> std::result::Result<(), VolumeError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if mount == Path::new("/") {
        std::fs::create_dir(path)?;
        // The service creates it, the editors write to it.
        std::fs::set_permissions(path, Permissions::from_mode(0o777))?;
        return Ok(());
    }
    // A local user may own the root of a disk: the folder is opened without
    // following a link, and changed through what was opened.
    let folder = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let root = open(mount, folder, Mode::empty()).map_err(Error::from)?;
    let target = mount.join(FOLDER);
    let made = match mkdirat(&root, FOLDER, Mode::from_raw_mode(0o755)) {
        Ok(()) => true,
        Err(Errno::EXIST) => false,
        Err(error) => return Err(Error::from(error).into()),
    };
    let opened = match openat(&root, FOLDER, folder | OFlags::NOFOLLOW, Mode::empty()) {
        Err(Errno::LOOP | Errno::NOTDIR) => return Err(VolumeError::Occupied(target)),
        opened => std::fs::File::from(opened.map_err(Error::from)?),
    };
    if !made && !is_reusable(&target)? {
        return Err(VolumeError::Occupied(target));
    }
    opened.set_permissions(Permissions::from_mode(0o777))?;
    symlink(&target, path)?;
    Ok(())
}

/// The file system that holds the folder.
pub(super) fn home() -> Option<String> {
    let real = Path::new(PATH).canonicalize().ok()?;
    let mounts = mounts().ok()?;
    let mount = mounts
        .iter()
        // The last of those at the same place hides the others.
        .filter(|mount| real.starts_with(&mount.point))
        .max_by_key(|mount| mount.point.as_os_str().len())?;
    uuid_of(&uuids(), &mount.source).map(str::to_owned)
}

pub(super) fn attach(id: Option<&str>, home: Option<&str>, _asked: bool) -> Result<()> {
    let (Some(id), Some(home)) = (id, home) else {
        return Ok(());
    };
    let uuids = uuids();
    let places = mounts()?
        .into_iter()
        .filter(|mount| uuid_of(&uuids, &mount.source) == Some(home))
        .map(|mount| mount.point.join(FOLDER));
    relink(Path::new(PATH), id, places)
}

/// Points the link at the folder that carries the identifier. Only replaces
/// a link: a mount point left empty waits for its disk.
fn relink(path: &Path, id: &str, places: impl Iterator<Item = PathBuf>) -> Result<()> {
    if path
        .symlink_metadata()
        .is_ok_and(|found| !found.is_symlink())
    {
        return Ok(());
    }
    for place in places {
        let real = place.symlink_metadata().is_ok_and(|found| found.is_dir());
        if !real || read_id(&place).as_deref() != Some(id) {
            continue;
        }
        let new = path.with_extension("new");
        match std::fs::remove_file(&new) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        symlink(&place, &new)?;
        return std::fs::rename(&new, path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::{new_id, write_id};
    use super::*;

    #[test]
    fn on_the_system_disk_a_folder_everyone_can_write_to() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Volumes/Banc");
        create_at(&path, Path::new("/")).unwrap();
        let mode = path.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o777);
        assert_eq!(look_at(&path, false).unwrap(), Place::Volume { id: None });
    }

    #[test]
    fn on_another_disk_a_link_that_dies_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let (path, disk) = (dir.path().join("Volumes/Banc"), dir.path().join("data"));
        fs::create_dir(&disk).unwrap();
        fs::write(disk.join("other.txt"), b"x").unwrap();
        create_at(&path, &disk).unwrap();
        let mode = disk.join("Banc").metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o777);
        let id = new_id().unwrap();
        write_id(&path, &id).unwrap();
        assert_eq!(
            look_at(&path, false).unwrap(),
            Place::Volume {
                id: Some(id.clone())
            }
        );

        // Unplugged: the mount point stays, empty.
        let away = dir.path().join("away");
        fs::rename(&disk, &away).unwrap();
        fs::create_dir(&disk).unwrap();
        assert_eq!(look_at(&path, false).unwrap(), Place::Away);
        relink(&path, &id, [disk.join("Banc")].into_iter()).unwrap();
        assert_eq!(look_at(&path, false).unwrap(), Place::Away);

        // Back under another name, next to a disk that looks like it.
        fs::create_dir(disk.join("Banc")).unwrap();
        write_id(&disk.join("Banc"), &new_id().unwrap()).unwrap();
        let places = [disk.join("Banc"), away.join("Banc")];
        relink(&path, &id, places.into_iter()).unwrap();
        assert_eq!(
            look_at(&path, false).unwrap(),
            Place::Volume { id: Some(id) }
        );
        assert_eq!(fs::read_link(&path).unwrap(), away.join("Banc"));
    }

    #[test]
    fn a_mount_point_without_its_disk_is_not_a_volume() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Banc");
        assert_eq!(look_at(&path, false).unwrap(), Place::Free);
        assert_eq!(look_at(&path, true).unwrap(), Place::Away);
        fs::create_dir(&path).unwrap();
        assert_eq!(look_at(&path, true).unwrap(), Place::Away);
        assert_eq!(look_at(&path, false).unwrap(), Place::Volume { id: None });
        // Never replaced by a link.
        let other = dir.path().join("other");
        fs::create_dir(&other).unwrap();
        let id = new_id().unwrap();
        write_id(&other, &id).unwrap();
        relink(&path, &id, [other].into_iter()).unwrap();
        assert!(!path.is_symlink());

        let table = "# UUID=a /Volumes/Banc ext4\nUUID=b / ext4 defaults 0 1\n";
        assert!(!in_fstab(table, PATH));
        assert!(in_fstab("UUID=a\t/Volumes/Banc/  ext4 nofail 0 2", PATH));
    }

    #[test]
    fn a_file_a_link_or_a_full_folder_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (path, disk) = (dir.path().join("Volumes"), dir.path().join("disk"));
        fs::write(&path, b"x").unwrap();
        assert_eq!(look_at(&path, false).unwrap(), Place::Taken);
        fs::remove_file(&path).unwrap();

        let private = dir.path().join("private");
        fs::create_dir(&private).unwrap();
        fs::set_permissions(&private, Permissions::from_mode(0o700)).unwrap();
        fs::create_dir(&disk).unwrap();
        symlink(&private, disk.join("Banc")).unwrap();
        let occupied =
            |path: &Path| matches!(create_at(path, &disk), Err(VolumeError::Occupied(_)));
        assert!(occupied(&path));
        let mode = private.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);

        fs::remove_file(disk.join("Banc")).unwrap();
        fs::create_dir(disk.join("Banc")).unwrap();
        fs::write(disk.join("Banc/holidays.jpg"), b"x").unwrap();
        assert!(occupied(&path));
        assert!(!path.exists());
    }

    #[test]
    fn mounts_as_the_kernel_writes_them() {
        let text = "25 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw\n\
                    40 25 8:17 / /mnt/My\\040disk rw master:2 shared:3 - xfs /dev/sdb1 ro,attr2\n\
                    cut line\n";
        let found = parse_mounts(text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].point, Path::new("/mnt/My disk"));
        assert_eq!(found[1].file_system, "xfs");
        assert_eq!((found[0].read_only, found[1].read_only), (false, true));
        assert_eq!(unescape(r"a\"), r"a\");
    }

    #[test]
    fn what_a_block_device_is() {
        let dir = tempfile::tempdir().unwrap();
        let blocks = dir.path().join("class");
        fs::create_dir(&blocks).unwrap();
        let add = |name: &str, path: &str, removable: Option<&str>, slaves: &[&str]| {
            let device = dir.path().join("devices").join(path);
            fs::create_dir_all(device.join("slaves")).unwrap();
            if let Some(text) = removable {
                fs::write(device.join("removable"), text).unwrap();
            }
            for slave in slaves {
                fs::write(device.join("slaves").join(slave), b"").unwrap();
            }
            symlink(&device, blocks.join(name)).unwrap();
        };
        add("nvme0n1", "pci0/nvme0n1", Some("0\n"), &[]);
        add("nvme0n1p2", "pci0/nvme0n1/nvme0n1p2", None, &[]);
        add("sdb", "pci0/usb2/sdb", Some("0\n"), &[]);
        add("sdb1", "pci0/usb2/sdb/sdb1", None, &[]);
        add("sdc", "pci0/usb2/sdc", Some("1\n"), &[]);
        add("sdc1", "pci0/usb2/sdc/sdc1", None, &[]);
        add("dm-0", "virtual/block/dm-0", Some("0"), &["nvme0n1p2"]);
        add("dm-1", "virtual/block/dm-1", Some("0"), &["sdb1"]);
        add("dm-2", "virtual/block/dm-2", Some("0"), &["loop3"]);
        add("zram0", "virtual/block/zram0", Some("0"), &[]);
        let kind = |name| kind_of(&blocks, name, 4);
        assert_eq!(kind("nvme0n1p2"), Some((Kind::Fixed, true)));
        assert_eq!(kind("sdb1"), Some((Kind::Fixed, false)));
        assert_eq!(kind("sdc1"), Some((Kind::Removable, false)));
        assert_eq!(kind("dm-0"), Some((Kind::Fixed, true)));
        assert_eq!(kind("dm-1"), Some((Kind::Fixed, false)));
        assert_eq!(kind("dm-2"), Some((Kind::Image, false)));
        assert_eq!(kind("loop3"), Some((Kind::Image, false)));
        assert_eq!(kind("zram0"), None);
        assert_eq!(kind("missing"), None);
    }

    /// Only reads: on any machine, whatever its disks are.
    #[test]
    fn the_disks_of_this_machine_can_be_listed() {
        for one in super::super::disks().unwrap() {
            assert!(!one.id.is_empty() && one.free <= one.total, "{one:?}");
        }
    }
}
