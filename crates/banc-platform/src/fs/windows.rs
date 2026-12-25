use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf, Prefix};

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, IsWellKnownSid, TokenUser, WinBuiltinAdministratorsSid,
    WinLocalSystemSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, GetDiskFreeSpaceExW, MoveFileExW, FILE_FLAG_NO_BUFFERING, FILE_SHARE_READ,
    MOVEFILE_WRITE_THROUGH,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Full control for the system, administrators and the folder's owner, and
/// nothing inherited from the parent folder.
const PRIVATE_DIR: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)";

/// The same, and every user may read and run what is inside.
const PROTECTED_DIR: &str =
    "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)(A;OICI;0x1200a9;;;BU)";

/// On Windows the file inherits the folder's permissions. The server does
/// not run on Windows; the workstations use the keychain.
pub(super) fn create_private(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
}

/// Files inherit the permissions of the application's folder.
pub(super) fn set_installed_mode(_path: &Path, _executable: bool) -> std::io::Result<()> {
    Ok(())
}

/// With the rights of the folder it is in: a user's own folders are private.
pub(super) fn create_user_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir(path)
}

pub(super) fn create_private_dir(path: &Path) -> std::io::Result<()> {
    create_dir_with(path, PRIVATE_DIR)
}

pub(super) fn create_protected_dir(path: &Path) -> std::io::Result<()> {
    create_dir_with(path, PROTECTED_DIR)
}

/// A local user can neither give a folder to the system nor to the
/// administrators. The only folders with one of these owners, or this
/// process's, under these names are the ones made here, with their rights.
pub(super) fn is_protected_dir(path: &Path) -> std::io::Result<bool> {
    let name = wide(path);
    let mut owner: PSID = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `name` ends with a zero. `owner` points into `descriptor`,
    // released below.
    let status = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    // SAFETY: `owner` is a valid identifier until `descriptor` is released.
    let known = unsafe {
        IsWellKnownSid(owner, WinLocalSystemSid) != 0
            || IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
    };
    let ours = if known { Ok(true) } else { is_this_user(owner) };
    // SAFETY: the buffer comes from the call above and is not used again.
    unsafe { LocalFree(descriptor) };
    ours
}

/// Whether `owner`, a valid identifier, is the user of this process.
fn is_this_user(owner: PSID) -> std::io::Result<bool> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo-handle of the process is always valid, and `token`
    // receives a handle closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // As `u64`, for the alignment of the structure at its start.
    let mut buffer = [0_u64; 32];
    let mut needed = 0;
    // SAFETY: the buffer is as large as said, and larger than the longest
    // identifier.
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut needed,
        )
    };
    let error = std::io::Error::last_os_error();
    // SAFETY: opened above, not used again.
    unsafe { CloseHandle(token) };
    if read == 0 {
        return Err(error);
    }
    // SAFETY: the call above filled a `TOKEN_USER`, whose identifier is in
    // the same buffer.
    Ok(unsafe {
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        EqualSid(owner, user.User.Sid) != 0
    })
}

/// Others may read, not write, delete or rename.
pub(super) fn open_held(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

fn create_dir_with(path: &Path, rules: &str) -> std::io::Result<()> {
    let rules: Vec<u16> = rules.encode_utf16().chain([0]).collect();
    let name = wide(path);
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `rules` ends with a zero, and `descriptor` receives a buffer
    // released below.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if converted == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: `name` ends with a zero and `attributes` outlives the call.
    let created = unsafe { CreateDirectoryW(name.as_ptr(), &attributes) };
    let result = if created == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    };
    // SAFETY: the buffer comes from the conversion above and is not used again.
    unsafe { LocalFree(descriptor) };
    result
}

pub(super) fn symlink(_target: &Path, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "symbolic links are not installed on Windows",
    ))
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// For the calls that `std` does not make: without `\\?\`, Windows stops at
/// 260 characters. `std` adds it by itself.
fn wide_long(path: &Path) -> std::io::Result<Vec<u16>> {
    // Such a path is taken as it is: no `/`, no `..`.
    let path = std::path::absolute(path)?;
    let start = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => r"\\?\",
            Prefix::UNC(..) => r"\\?\UNC",
            _ => "",
        },
        _ => "",
    };
    let mut long = OsString::from(start);
    if start.ends_with("UNC") {
        // `\\server\share`, less one of its two bars.
        let rest: Vec<u16> = path.as_os_str().encode_wide().skip(1).collect();
        long.push(OsString::from_wide(&rest));
    } else {
        long.push(&path);
    }
    Ok(wide(Path::new(&long)))
}

pub(super) fn plain_path(path: PathBuf) -> PathBuf {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return path;
    };
    let start = match prefix.kind() {
        Prefix::VerbatimDisk(letter) => format!("{}:", char::from(letter)),
        Prefix::VerbatimUNC(server, share) => {
            let (Some(server), Some(share)) = (server.to_str(), share.to_str()) else {
                return path;
            };
            format!(r"\\{server}\{share}")
        }
        _ => return path,
    };
    let mut plain = PathBuf::from(start + r"\");
    plain.extend(path.components().skip(2));
    // Some names exist only in the long form, one that ends with a dot.
    match plain.canonicalize() {
        Ok(same) if same == path => plain,
        _ => path,
    }
}

pub(super) fn disk_space(path: &Path) -> std::io::Result<super::Space> {
    let name = wide_long(path)?;
    let (mut available, mut total) = (0, 0);
    // SAFETY: `name` ends with a zero, and the last total may be left out.
    let known = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut available,
            &mut total,
            std::ptr::null_mut(),
        )
    };
    if known == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(super::Space { available, total })
}

/// `E:\` or `\\nas\rushes`, in their short or long form.
pub(super) fn is_mount_root(path: &Path) -> bool {
    path.has_root() && path.parent().is_none()
}

/// Without `MOVEFILE_REPLACE_EXISTING`, a file already there is an error.
pub(super) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let (from, to) = (wide_long(from)?, wide_long(to)?);
    // SAFETY: both names end with a zero.
    let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if moved == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn open_uncached(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING)
        .open(path)
}

/// Only at opening on Windows: see [`open_uncached`].
pub(super) fn avoid_cache(_file: &File) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_keep_their_place() {
        for (path, expected) in [
            (r"B:\Film/Rushes\..\a.mov", r"\\?\B:\Film\a.mov"),
            (r"\\nas\rushes\a.mov", r"\\?\UNC\nas\rushes\a.mov"),
            (r"\\?\B:\a.mov", r"\\?\B:\a.mov"),
        ] {
            let mut long = wide_long(Path::new(path)).unwrap();
            assert_eq!(long.pop(), Some(0));
            assert_eq!(String::from_utf16(&long).unwrap(), expected);
        }
    }

    #[test]
    fn a_disk_is_shown_by_its_letter() {
        let plain = plain_path(Path::new(r"C:\").canonicalize().unwrap());
        assert_eq!(plain, Path::new(r"C:\"));
        let missing = PathBuf::from(r"\\?\C:\nowhere.\a");
        assert_eq!(plain_path(missing.clone()), missing);
    }
}
