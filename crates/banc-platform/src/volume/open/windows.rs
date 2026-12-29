use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    NtCreateFile, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT,
    FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{
    RtlNtStatusToDosError, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    HANDLE, OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, STATUS_FILE_IS_A_DIRECTORY,
    STATUS_NOT_A_DIRECTORY, STATUS_REPARSE_POINT_ENCOUNTERED, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileDispositionInfoEx, GetFileInformationByHandle, GetFileType,
    SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_READ, FILE_INFO_BY_HANDLE_CLASS, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_TYPE_DISK,
    SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::{refused, Seen};

/// What a file is opened for.
#[derive(Clone, Copy)]
enum Use {
    Folder,
    /// A file or a folder, only looked at.
    Look,
    Read,
    /// Refused while another program could write to it.
    Delete,
}

/// `path` is already checked: names separated by `/`, none of them `..`,
/// no `\` and no `:`.
pub(super) fn open(volume: &Path, path: &str) -> Result<File> {
    open_for(volume, path, Use::Read)
}

pub(super) fn find(root: &Path, path: &str) -> Result<()> {
    open_for(root, path, Use::Look).map(|_| ())
}

pub(super) fn remove(volume: &Path, path: &str, file: &File, seen: Seen) -> Result<()> {
    let there = open_for(volume, path, Use::Delete)?;
    let identity = |file: &File| {
        information(file).map(|found| {
            (
                found.dwVolumeSerialNumber,
                found.nFileIndexHigh,
                found.nFileIndexLow,
            )
        })
    };
    if identity(&there)? != identity(file)? || !seen.matches(&there.metadata()?) {
        return Err(refused("not the file that was read"));
    }
    delete(&there)
}

/// Deletes an open file. Its name goes at once, even if another program
/// still has it open, and even if it is marked read-only, as on the other
/// systems. A disk that cannot do that keeps the name until the last one
/// closes it, and keeps a read-only file.
fn delete(file: &File) -> Result<()> {
    let at_once = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    match set_information(file, FileDispositionInfoEx, &at_once) {
        Err(error)
            if [
                ERROR_INVALID_FUNCTION,
                ERROR_INVALID_PARAMETER,
                ERROR_NOT_SUPPORTED,
            ]
            .iter()
            .any(|code| error.raw_os_error() == Some(code.cast_signed())) =>
        {
            let later = FILE_DISPOSITION_INFO { DeleteFile: true };
            set_information(file, FileDispositionInfo, &later)
        }
        done => done,
    }
}

/// `value` is the structure that goes with `class`.
fn set_information<T>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, value: &T) -> Result<()> {
    // SAFETY: the handle is open, and the structure outlives the call with
    // the size given.
    let done = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            class,
            std::ptr::from_ref(value).cast(),
            size_of::<T>() as u32,
        )
    };
    if done == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

fn open_for(volume: &Path, path: &str, wanted: Use) -> Result<File> {
    // A folder opens only with this flag.
    let mut at = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(volume)?;
    let mut names = path.split('/').peekable();
    while let Some(name) = names.next() {
        let is_folder = names.peek().is_some();
        at = open_in(&at, name, if is_folder { Use::Folder } else { wanted })?;
        let information = information(&at)?;
        // A junction, a symbolic link, or a placeholder of another program.
        if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(refused("this path goes through a link"));
        }
        if is_folder {
            continue;
        }
        if matches!(wanted, Use::Look) {
            return Ok(at);
        }
        // SAFETY: the handle is open.
        if unsafe { GetFileType(at.as_raw_handle()) } != FILE_TYPE_DISK {
            return Err(refused("not a regular file"));
        }
        if information.nNumberOfLinks != 1 {
            return Err(refused("this file has another hard link"));
        }
        return Ok(at);
    }
    Err(refused("empty path"))
}

/// Opens one name inside an open folder. Win32 has no equivalent: it only
/// takes whole paths, whose folders can change between two calls.
fn open_in(folder: &File, name: &str, wanted: Use) -> Result<File> {
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    let length = u16::try_from(wide.len() * 2).map_err(|_| refused("name too long"))?;
    let name = UNICODE_STRING {
        Length: length,
        MaximumLength: length,
        Buffer: wide.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: folder.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        SecurityDescriptor: std::ptr::null(),
        SecurityQualityOfService: std::ptr::null(),
    };
    let (access, kind) = match wanted {
        Use::Folder => (
            FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_DIRECTORY_FILE,
        ),
        Use::Look => (FILE_READ_ATTRIBUTES | SYNCHRONIZE, 0),
        Use::Read => (FILE_GENERIC_READ, FILE_NON_DIRECTORY_FILE),
        Use::Delete => (
            DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_NON_DIRECTORY_FILE,
        ),
    };
    // Never in the way of the program that uses the file.
    let mut share = FILE_SHARE_READ | FILE_SHARE_DELETE;
    if !matches!(wanted, Use::Delete) {
        share |= FILE_SHARE_WRITE;
    }
    let mut handle: HANDLE = std::ptr::null_mut();
    let mut status_block = IO_STATUS_BLOCK::default();
    // SAFETY: `attributes`, the name it points to and the open folder all
    // outlive the call; `handle` and `status_block` receive the results.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut status_block,
            std::ptr::null(),
            0,
            share,
            FILE_OPEN,
            kind | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    match status {
        0 => {
            // SAFETY: the call succeeded: the handle is ours alone.
            Ok(unsafe { File::from_raw_handle(handle) })
        }
        STATUS_REPARSE_POINT_ENCOUNTERED => Err(refused("this path goes through a link")),
        STATUS_NOT_A_DIRECTORY | STATUS_FILE_IS_A_DIRECTORY => Err(refused("not a regular file")),
        status => {
            // SAFETY: a plain conversion of the code.
            let code = unsafe { RtlNtStatusToDosError(status) };
            let error = Error::from_raw_os_error(code.cast_signed());
            // A folder that is a file, seen from the name below it.
            if error.kind() == ErrorKind::NotADirectory {
                return Err(refused("not a regular file"));
            }
            Err(error)
        }
    }
}

fn information(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and `information` receives the result.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(information)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::{symlink_dir, symlink_file};
    use std::path::Path;

    use super::super::tests::assert_refused;
    use super::super::{open_file, remove_empty_folder, remove_file, Seen};

    /// Needs no particular right, unlike a symbolic link.
    fn junction(link: &Path, target: &Path) {
        // `cmd` takes what follows a `/` for an option.
        let native = |path: &Path| path.to_str().unwrap().replace('/', r"\");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([native(link), native(target)])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    #[test]
    fn junctions_are_refused_at_every_level() {
        let dir = tempfile::tempdir().unwrap();
        let (volume, private) = (dir.path().join("volume"), dir.path().join("private"));
        fs::create_dir_all(volume.join("Film")).unwrap();
        fs::create_dir_all(private.join("Audio")).unwrap();
        fs::write(private.join("Audio/a.wav"), b"secret").unwrap();
        junction(&volume.join("Linked"), &private);
        junction(&volume.join("Film/Audio"), &private.join("Audio"));
        for path in ["Linked/Audio/a.wav", "Film/Audio/a.wav", "Film/Audio"] {
            assert_refused(&volume, path);
        }
    }

    #[test]
    fn nothing_is_deleted_through_a_junction() {
        let dir = tempfile::tempdir().unwrap();
        let (volume, private) = (dir.path().join("volume"), dir.path().join("private"));
        fs::create_dir_all(volume.join("Film/Audio")).unwrap();
        fs::create_dir_all(private.join("Empty")).unwrap();
        fs::write(private.join("a.wav"), b"kept").unwrap();
        fs::write(volume.join("Film/Audio/a.wav"), b"x").unwrap();
        let file = open_file(&volume, "Film/Audio/a.wav").unwrap();
        let seen = Seen::of(&file.metadata().unwrap());
        drop(file);
        let file = fs::File::open(private.join("a.wav")).unwrap();
        // The folder is swapped for a link after the file was read.
        fs::rename(volume.join("Film/Audio"), volume.join("Film/Old")).unwrap();
        junction(&volume.join("Film/Audio"), &private);
        remove_file(&volume, "Film/Audio/a.wav", &file, seen).unwrap_err();
        for path in ["Film/Audio/Empty", "Film/Audio"] {
            remove_empty_folder(&volume, path).unwrap_err();
        }
        assert!(private.join("a.wav").exists() && private.join("Empty").exists());
    }

    #[test]
    fn a_file_open_in_another_program() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Film")).unwrap();
        let full = dir.path().join("Film/a.wav");
        fs::write(&full, b"x").unwrap();
        let file = open_file(dir.path(), "Film/a.wav").unwrap();
        let seen = Seen::of(&file.metadata().unwrap());
        // Someone may be writing to it.
        let writer = fs::File::options().write(true).open(&full).unwrap();
        remove_file(dir.path(), "Film/a.wav", &file, seen).unwrap_err();
        assert!(full.exists());
        drop(writer);
        // Only read: its name goes at once.
        let _reader = fs::File::open(&full).unwrap();
        remove_file(dir.path(), "Film/a.wav", &file, seen).unwrap();
        assert!(!full.exists());
        assert!(remove_empty_folder(dir.path(), "Film/a.wav").is_err());
    }

    #[test]
    fn symbolic_links_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (volume, private) = (dir.path().join("volume"), dir.path().join("private"));
        fs::create_dir_all(volume.join("Film")).unwrap();
        fs::create_dir(&private).unwrap();
        fs::write(private.join("a.wav"), b"secret").unwrap();
        // Reserved to administrators, unless developer mode is on.
        if symlink_file(private.join("a.wav"), volume.join("Film/a.wav")).is_err() {
            return;
        }
        symlink_dir(&private, volume.join("Film/Audio")).unwrap();
        for path in ["Film/a.wav", "Film/Audio/a.wav"] {
            assert_refused(&volume, path);
        }
    }
}
