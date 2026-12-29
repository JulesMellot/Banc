//! `B:` is a drive letter for the folder `Banc` at the root of the chosen
//! disk, the one of prototype P1. The registry only knows that disk by its
//! own letter, which can change: the identifier of its volume does not.

use std::io::{Error, ErrorKind, Result};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use banc_proto::local::Disk;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Storage::FileSystem::{
    BusType1394, BusTypeFibre, BusTypeFileBackedVirtual, BusTypeMmc, BusTypeSd, BusTypeUsb,
    BusTypeVirtual, BusTypeiScsi, DefineDosDeviceW, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, QueryDosDeviceW,
    DDD_EXACT_MATCH_ON_REMOVE, DDD_RAW_TARGET_PATH, DDD_REMOVE_DEFINITION, FILE_SHARE_READ,
    FILE_SHARE_WRITE, STORAGE_BUS_TYPE,
};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, IOCTL_DISK_GET_PARTITION_INFO_EX,
    IOCTL_STORAGE_QUERY_PROPERTY, PARTITION_INFORMATION_EX, PARTITION_STYLE_GPT,
    PARTITION_STYLE_MBR, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
};
use windows_sys::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::disks::{Candidate, Kind};
use super::{is_reusable, read_id, Place, VolumeError};

pub(super) const PATH: &str = super::WINDOWS_PATH;
const LETTER: &str = "B:";
const FOLDER: &str = "Banc";
/// The drive letters Windows creates at startup.
const DEVICES: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\DOS Devices";
/// Of `GetDriveTypeW`: a USB stick is removable, a USB hard disk is fixed.
const REMOVABLE: u32 = 2;
const FIXED: u32 = 3;
/// `FILE_READ_ONLY_VOLUME`.
const READ_ONLY: u32 = 0x0008_0000;
/// The only GPT partitions that people put files on: "basic data".
const BASIC_DATA: u32 = 0xebd0_a0a2;
/// Recovery partitions of an MBR disk: Windows', and those of the makers.
const MBR_RECOVERY: [u8; 2] = [0x27, 0x12];

pub(super) fn look(_thorough: bool) -> Result<Place> {
    let registered = registered();
    let Some(device) = device() else {
        return Ok(match registered {
            Some(_) => Place::Away,
            None => Place::Free,
        });
    };
    let folder = device.strip_prefix(r"\??\").unwrap_or_default();
    let path = Path::new(PATH);
    Ok(if registered.as_deref() != Some(folder) {
        Place::Taken
    } else if path.is_dir() {
        Place::Volume { id: read_id(path) }
    } else {
        Place::Away
    })
}

pub(super) fn create(chosen: &Candidate) -> std::result::Result<(), VolumeError> {
    let folder = format!("{}{FOLDER}", chosen.place);
    let target = PathBuf::from(&folder);
    match std::fs::create_dir(&target) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            // Not through a link: any account may have made one there.
            let real = target.symlink_metadata()?.is_dir();
            if !real || !is_reusable(&target)? {
                return Err(VolumeError::Occupied(target));
            }
        }
        made => made?,
    }
    register(&folder)?;
    define(&folder)?;
    Ok(())
}

/// The volume identifier of the disk, then the folder on it:
/// `Volume{...}\Banc`.
pub(super) fn home() -> Option<String> {
    let folder = registered()?;
    let (disk, inside) = folder.split_once('\\')?;
    Some(format!(r"{}\{inside}", volume_id(&format!(r"{disk}\"))?))
}

/// `B:` needs the registry and `DefineDosDevice`: the first for the next
/// startup, the second, called by the service, for every session now.
pub(super) fn attach(id: Option<&str>, home: Option<&str>, _asked: bool) -> Result<()> {
    let registered = registered();
    let device = device();
    // Written, and the computer did not restart.
    if let (None, Some(folder)) = (&device, &registered) {
        if Path::new(folder).is_dir()
            && (id.is_none() || read_id(Path::new(folder)).as_deref() == id)
        {
            return define(folder);
        }
    }
    let Some((id, (disk, inside))) = id.zip(home.and_then(|home| home.split_once('\\'))) else {
        return Ok(());
    };
    // The same disk under another letter.
    let folder = letters()
        .find(|root| volume_id(root).as_deref() == Some(disk))
        .map(|root| format!("{root}{inside}"))
        .filter(|folder| read_id(Path::new(folder)).as_deref() == Some(id));
    let Some(folder) = folder else {
        return Ok(());
    };
    match device {
        // Someone else's letter.
        Some(device) if device.strip_prefix(r"\??\") != registered.as_deref() => return Ok(()),
        Some(device) => undefine(&device)?,
        None => {}
    }
    register(&folder)?;
    define(&folder)
}

fn define(folder: &str) -> Result<()> {
    let (letter, target) = (wide(LETTER), wide(folder));
    // SAFETY: both strings end with a zero and outlive the call.
    if unsafe { DefineDosDeviceW(0, letter.as_ptr(), target.as_ptr()) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

fn undefine(device: &str) -> Result<()> {
    let (letter, target) = (wide(LETTER), wide(device));
    let flags = DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE | DDD_RAW_TARGET_PATH;
    // SAFETY: both strings end with a zero and outlive the call.
    if unsafe { DefineDosDeviceW(flags, letter.as_ptr(), target.as_ptr()) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// What the letter stands for now, `\??\D:\Banc` for ours.
fn device() -> Option<String> {
    let letter = wide(LETTER);
    let mut buffer = vec![0u16; 1024];
    // SAFETY: `buffer` holds the announced number of characters.
    let len = unsafe { QueryDosDeviceW(letter.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    (len > 0).then(|| text(&buffer))
}

/// The folder behind the letter at the next startup.
fn registered() -> Option<String> {
    let (path, name) = (wide(DEVICES), wide(LETTER));
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the buffers are valid and `size` is the length in bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let value = (status == ERROR_SUCCESS).then(|| text(&buffer))?;
    value.strip_prefix(r"\??\").map(str::to_owned)
}

fn register(folder: &str) -> Result<()> {
    let (path, name) = (wide(DEVICES), wide(LETTER));
    let value = wide(&format!(r"\??\{folder}"));
    // SAFETY: the strings end with a zero, and the size is in bytes.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::from_raw_os_error(status.cast_signed()))
    }
}

/// The roots of the drives, without `A:` and `B:`.
fn letters() -> impl Iterator<Item = String> {
    ('C'..='Z').map(|letter| format!(r"{letter}:\"))
}

/// `Volume{...}`, which Windows gives to a volume once and for all. `None`
/// for a network drive, a folder with a letter, or no drive at all.
fn volume_id(root: &str) -> Option<String> {
    let root = wide(root);
    let mut buffer = [0u16; 64];
    // SAFETY: `root` ends with a zero, `buffer` has the announced length.
    let known = unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32)
    };
    let name = (known != 0).then(|| text(&buffer))?;
    let name = name.strip_prefix(r"\\?\")?;
    Some(name.trim_end_matches('\\').to_owned())
}

pub(super) fn candidates() -> Result<Vec<Candidate>> {
    Ok(letters().filter_map(|root| candidate(&root)).collect())
}

pub(super) fn plugged() -> Vec<PathBuf> {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
    let is_system = |root: &String| root.trim_end_matches('\\').eq_ignore_ascii_case(&system);
    letters()
        .filter(|root| !is_system(root) && is_local_drive(root))
        .map(PathBuf::from)
        .collect()
}

/// Whether `root`, such as `C:\`, is a disk of this machine.
pub(crate) fn is_local_drive(root: &str) -> bool {
    [FIXED, REMOVABLE].contains(&drive_type(root))
}

fn drive_type(root: &str) -> u32 {
    let wide = wide(root);
    // SAFETY: `wide` ends with a zero.
    unsafe { GetDriveTypeW(wide.as_ptr()) }
}

fn candidate(root: &str) -> Option<Candidate> {
    let wide = wide(root);
    if !is_local_drive(root) {
        return None;
    }
    let id = volume_id(root)?;
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: `wide` ends with a zero; the two numbers are written.
    let measured =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    let (mut label, mut system) = ([0u16; 64], [0u16; 64]);
    let mut flags = 0u32;
    // SAFETY: `wide` ends with a zero, the buffers have the announced
    // lengths, and the values not asked for are null.
    let described = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut flags,
            system.as_mut_ptr(),
            system.len() as u32,
        )
    };
    // A locked or unformatted disk.
    if measured == 0 || described == 0 {
        return None;
    }
    let letter = root.trim_end_matches('\\');
    let details = Details::of(letter).unwrap_or_default();
    let label = text(&label);
    Some(Candidate {
        disk: Disk {
            id,
            name: if label.is_empty() {
                letter.to_owned()
            } else {
                format!("{label} ({letter})")
            },
            free,
            total,
            internal: details.bus.is_some_and(|bus| !is_external(bus)),
        },
        place: root.to_owned(),
        kind: details.kind(drive_type(root) == REMOVABLE),
        suitable: ["NTFS", "ReFS"].contains(&text(&system).as_str()),
        read_only: flags & READ_ONLY != 0,
    })
}

fn is_external(bus: STORAGE_BUS_TYPE) -> bool {
    [BusTypeUsb, BusType1394, BusTypeSd, BusTypeMmc].contains(&bus)
}

/// What the driver says, as far as it answers.
#[derive(Debug, Default)]
struct Details {
    bus: Option<STORAGE_BUS_TYPE>,
    removable: bool,
    /// Not a partition for people's files.
    reserved: bool,
}

impl Details {
    fn of(letter: &str) -> Result<Self> {
        // Without read or write access: only questions about the device.
        let volume = std::fs::OpenOptions::new()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(format!(r"\\.\{letter}"))?;
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let device: Option<STORAGE_DEVICE_DESCRIPTOR> =
            ask(&volume, IOCTL_STORAGE_QUERY_PROPERTY, Some(&query));
        let partition: Option<PARTITION_INFORMATION_EX> =
            ask(&volume, IOCTL_DISK_GET_PARTITION_INFO_EX, None::<&()>);
        Ok(Self {
            bus: device.map(|device| device.BusType),
            removable: device.is_some_and(|device| device.RemovableMedia),
            reserved: partition.is_some_and(|partition| is_reserved(&partition)),
        })
    }

    fn kind(&self, removable: bool) -> Kind {
        let bus = |known: &[STORAGE_BUS_TYPE]| self.bus.is_some_and(|bus| known.contains(&bus));
        if self.reserved {
            Kind::Reserved
        } else if bus(&[BusTypeVirtual, BusTypeFileBackedVirtual]) {
            Kind::Image
        } else if bus(&[BusTypeiScsi, BusTypeFibre]) {
            Kind::Network
        } else if removable || self.removable {
            Kind::Removable
        } else {
            Kind::Fixed
        }
    }
}

fn is_reserved(partition: &PARTITION_INFORMATION_EX) -> bool {
    match partition.PartitionStyle {
        // SAFETY: the style says which part of the union was written.
        PARTITION_STYLE_GPT => unsafe { partition.Anonymous.Gpt.PartitionType.data1 != BASIC_DATA },
        // SAFETY: the same.
        PARTITION_STYLE_MBR => unsafe {
            MBR_RECOVERY.contains(&partition.Anonymous.Mbr.PartitionType)
        },
        _ => false,
    }
}

/// One question to a driver. `None` if it does not answer it.
fn ask<Q, A: Default>(volume: &std::fs::File, code: u32, question: Option<&Q>) -> Option<A> {
    let mut answer = A::default();
    let mut written = 0u32;
    let (input, size) = question.map_or((std::ptr::null(), 0), |question| {
        (std::ptr::from_ref(question).cast(), size_of::<Q>() as u32)
    });
    // SAFETY: the handle is open, both buffers have the announced sizes and
    // outlive the call, which does not overlap.
    let done = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            code,
            input,
            size,
            std::ptr::from_mut(&mut answer).cast(),
            size_of::<A>() as u32,
            &mut written,
            std::ptr::null_mut(),
        )
    };
    (done != 0).then_some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads: on any machine, whatever its disks are.
    #[test]
    fn the_disks_of_this_machine_can_be_listed() {
        let disks = super::super::disks().unwrap();
        for one in &disks {
            assert!(
                one.id.starts_with("Volume{") && one.free <= one.total,
                "{one:?}"
            );
        }
        assert_eq!(volume_id(r"C:\").is_some(), Path::new(r"C:\").is_dir());
    }

    #[test]
    fn what_a_driver_says() {
        let kind = |bus, reserved, removable| {
            let details = Details {
                bus,
                removable: false,
                reserved,
            };
            details.kind(removable)
        };
        assert_eq!(kind(None, false, false), Kind::Fixed);
        assert_eq!(kind(Some(BusTypeUsb), false, false), Kind::Fixed);
        assert_eq!(kind(Some(BusTypeUsb), false, true), Kind::Removable);
        assert_eq!(kind(Some(BusTypeUsb), true, false), Kind::Reserved);
        assert_eq!(
            kind(Some(BusTypeFileBackedVirtual), false, false),
            Kind::Image
        );
        assert_eq!(kind(Some(BusTypeiScsi), false, false), Kind::Network);
    }
}
