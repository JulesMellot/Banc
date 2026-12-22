use std::io::Error;
use std::path::Path;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Storage::FileSystem::{
    DefineDosDeviceW, GetDiskFreeSpaceExW, GetDriveTypeW, QueryDosDeviceW,
};
use windows_sys::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ,
};

use super::VolumeError;

pub(super) const PATH: &str = super::WINDOWS_PATH;
const LETTER: &str = "B:";
/// The drive letters Windows creates at startup.
const DEVICES: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\DOS Devices";
/// `DRIVE_FIXED`: an internal disk, or an external one that is not removable.
const FIXED: u32 = 3;

/// The letter of prototype P1. The registry keeps it across restarts, and
/// `DefineDosDevice` called by the service creates it at once for every
/// session.
pub(super) fn ensure() -> Result<(), VolumeError> {
    let registered = registered();
    if let Some(device) = device() {
        let folder = device.strip_prefix(r"\??\").unwrap_or_default();
        return if registered.as_deref() == Some(folder) {
            Ok(())
        } else {
            Err(VolumeError::Occupied(PATH.into()))
        };
    }
    let folder = match registered {
        Some(folder) => folder,
        None => {
            let folder = format!(r"{}Banc", roomiest_disk()?);
            std::fs::create_dir_all(&folder)?;
            register(&folder)?;
            folder
        }
    };
    if !Path::new(&folder).is_dir() {
        return Err(Error::other(format!("{folder} is not reachable")).into());
    }
    let (letter, target) = (wide(LETTER), wide(&folder));
    // SAFETY: both strings end with a zero and outlive the call.
    if unsafe { DefineDosDeviceW(0, letter.as_ptr(), target.as_ptr()) } == 0 {
        return Err(Error::last_os_error().into());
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

fn register(folder: &str) -> Result<(), Error> {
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

/// The fixed disk with the most free space, `D:\` for example.
fn roomiest_disk() -> Result<String, Error> {
    ('C'..='Z')
        .filter_map(|letter| {
            let root = format!(r"{letter}:\");
            let wide = wide(&root);
            let mut free = 0u64;
            // SAFETY: `wide` ends with a zero; only `free` is written.
            let known = unsafe {
                GetDriveTypeW(wide.as_ptr()) == FIXED
                    && GetDiskFreeSpaceExW(
                        wide.as_ptr(),
                        &mut free,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    ) != 0
            };
            known.then_some((free, root))
        })
        .max_by_key(|(free, _)| *free)
        .map(|(_, root)| root)
        .ok_or_else(|| Error::other("no internal disk found"))
}
