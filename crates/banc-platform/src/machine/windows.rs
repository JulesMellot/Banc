use std::ffi::OsString;
use std::io::Error;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, ERROR_SUCCESS, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSActive, WTSConnectState, WTSFreeMemory, WTSQuerySessionInformationW, WTS_CURRENT_SESSION,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::ResolveFact;

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

pub(super) fn os_version() -> Option<String> {
    let product = string_value(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "ProductName")?;
    let build: u32 = string_value(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "CurrentBuildNumber")
        .and_then(|build| build.parse().ok())
        .unwrap_or(0);
    // Windows 11 still says "Windows 10" in ProductName.
    let product = if build >= 22000 {
        product.replacen("Windows 10", "Windows 11", 1)
    } else {
        product
    };
    match string_value(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "DisplayVersion") {
        Some(display) => Some(format!("{product} {display}")),
        None => Some(product),
    }
}

/// Installed programs whose name starts with "DaVinci Resolve".
pub(super) fn resolve_facts() -> Vec<ResolveFact> {
    subkeys(HKEY_LOCAL_MACHINE, UNINSTALL)
        .into_iter()
        .filter_map(|key| {
            let path = format!(r"{UNINSTALL}\{key}");
            let name = string_value(HKEY_LOCAL_MACHINE, &path, "DisplayName")?;
            if !name.starts_with("DaVinci Resolve") {
                return None;
            }
            let version = string_value(HKEY_LOCAL_MACHINE, &path, "DisplayVersion")?;
            Some(ResolveFact::InstalledProgram { name, version })
        })
        .collect()
}

pub(super) fn resolve_running() -> Option<bool> {
    resolve_pids().ok().map(|pids| !pids.is_empty())
}

/// Where the installer puts it, next to the library the scripts load.
const PROGRAM: &str = r"Blackmagic Design\DaVinci Resolve\Resolve.exe";

pub(super) fn start_resolve() -> std::io::Result<()> {
    let programs = std::env::var_os("ProgramFiles").ok_or(std::io::ErrorKind::NotFound)?;
    super::start_detached(&PathBuf::from(programs).join(PROGRAM))
}

/// Windows keeps the time of the last input of each session. A session that
/// is not on a screen has none that means anything.
pub(super) fn unused_for() -> Option<Duration> {
    if !is_on_screen() {
        return None;
    }
    let mut last = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the structure is valid and says its own size.
    if unsafe { GetLastInputInfo(&mut last) } == 0 {
        return None;
    }
    // SAFETY: no argument. Both counts start again together after 49 days.
    let now = unsafe { GetTickCount() };
    Some(Duration::from_millis(now.wrapping_sub(last.dwTime).into()))
}

fn is_on_screen() -> bool {
    let mut buffer = std::ptr::null_mut();
    let mut size = 0;
    // SAFETY: both pointers are valid. A null server is this machine.
    let answered = unsafe {
        WTSQuerySessionInformationW(
            std::ptr::null_mut(),
            WTS_CURRENT_SESSION,
            WTSConnectState,
            &mut buffer,
            &mut size,
        )
    } != 0;
    if !answered || buffer.is_null() {
        return false;
    }
    let active = size as usize >= std::mem::size_of::<i32>()
        // SAFETY: the answer is one number, and Windows gave its size.
        && unsafe { buffer.cast::<i32>().read_unaligned() } == WTSActive;
    // SAFETY: allocated by the call above, not used again.
    unsafe { WTSFreeMemory(buffer.cast()) };
    active
}

/// The verb of a double click: Windows asks for administrator rights if the
/// program wants them.
pub(super) fn open_installer(path: &std::path::Path) -> std::io::Result<()> {
    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file) = (wide("open".as_ref()), wide(path.as_os_str()));
    // SAFETY: both strings end with a zero, the rest may be left out.
    let answer = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Above 32 means success, for historical reasons.
    if answer as isize > 32 {
        Ok(())
    } else {
        Err(Error::last_os_error())
    }
}

/// The Explorer reads its command line itself, and always ends with an error.
/// No name of a file holds a quote.
pub(super) fn show_file(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;

    let argument = format!("/select,\"{}\"", path.display());
    let mut child = Command::new("explorer.exe").raw_arg(argument).spawn()?;
    child.wait().map(drop)
}

pub(super) fn resolve_pids() -> std::io::Result<Vec<u32>> {
    process_ids("Resolve.exe")
}

/// Reads the process list. `tasklist` would start a program every time,
/// which is too much for the regular check of the tunnel.
fn process_ids(program: &str) -> std::io::Result<Vec<u32>> {
    // SAFETY: no pointer is passed; the handle is checked and closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(Error::last_os_error());
    }
    // SAFETY: a plain C structure of integers, for which zero is valid.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: valid snapshot, and `entry` says its own size.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    // Not even one process: the list could not be read.
    let mut answer = if more {
        Ok(Vec::new())
    } else {
        Err(Error::last_os_error())
    };
    while more {
        let name = &entry.szExeFile;
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        if String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case(program) {
            if let Ok(pids) = &mut answer {
                pids.push(entry.th32ProcessID);
            }
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    // SAFETY: opened above.
    unsafe {
        CloseHandle(snapshot);
    }
    answer
}

/// Sleeps until the process has ended.
pub(super) fn wait_for_exit(pid: u32) -> std::io::Result<()> {
    // SAFETY: plain values. The handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if process.is_null() {
        let error = Error::last_os_error();
        // No process has this number any more.
        return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER.cast_signed()) {
            Ok(())
        } else {
            Err(error)
        };
    }
    // SAFETY: a valid handle, opened with the right to wait.
    let waited = unsafe { WaitForSingleObject(process, INFINITE) };
    let result = if waited == WAIT_OBJECT_0 {
        Ok(())
    } else {
        Err(Error::last_os_error())
    };
    // SAFETY: opened above, not used again.
    unsafe { CloseHandle(process) };
    result
}

/// Where every installer of Python registers itself (PEP 514).
const PYTHON: &str = r"SOFTWARE\Python\PythonCore";

/// The registered interpreters: those of the machine, where an administrator
/// installs, then those of the user. The `py` launcher and the aliases of
/// `WindowsApps` are avoided, since they can offer to install Python.
pub(super) fn python_interpreters() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for version in super::newest_python_first(subkeys(root, PYTHON)) {
            // Resolve's library is 64-bit.
            if version.ends_with("-32") {
                continue;
            }
            let key = format!(r"{PYTHON}\{version}\InstallPath");
            found.extend(string_value(root, &key, "ExecutablePath").map(PathBuf::from));
        }
    }
    found
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn string_value(root: HKEY, path: &str, name: &str) -> Option<String> {
    let path = wide(path);
    let name = wide(name);
    let mut buffer = vec![0u16; 512];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the buffers are valid and `size` is their length in bytes.
    let status = unsafe {
        RegGetValueW(
            root,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let chars = (size as usize / 2).saturating_sub(1);
    buffer.truncate(chars);
    Some(OsString::from_wide(&buffer).to_string_lossy().into_owned())
}

fn subkeys(root: HKEY, path: &str) -> Vec<String> {
    let path = wide(path);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: valid NUL-terminated path; the key is closed below.
    let status =
        unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut key) };
    if status != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut names = Vec::new();
    for index in 0.. {
        let mut buffer = vec![0u16; 256];
        let mut len = buffer.len() as u32;
        // SAFETY: `buffer` holds `len` characters.
        let status = unsafe {
            RegEnumKeyExW(
                key,
                index,
                buffer.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            break;
        }
        buffer.truncate(len as usize);
        names.push(OsString::from_wide(&buffer).to_string_lossy().into_owned());
    }
    // SAFETY: opened above.
    unsafe {
        RegCloseKey(key);
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_process_by_name() {
        let program = std::env::current_exe().unwrap();
        let name = program.file_name().unwrap().to_str().unwrap();
        let found = process_ids(&name.to_uppercase()).unwrap();
        assert!(found.contains(&std::process::id()), "{found:?}");
        assert!(process_ids("no-such-program.exe").unwrap().is_empty());
    }

    #[test]
    fn waits_for_the_end_of_a_process() {
        let mut child = std::process::Command::new("ping")
            .args(["-n", "2", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        wait_for_exit(child.id()).unwrap();
        assert!(child.try_wait().unwrap().is_some());
    }
}
