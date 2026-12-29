use std::io::{Error, ErrorKind};
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY, HKEY_LOCAL_MACHINE, REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

use super::{search_path, Placed};

/// In a folder of its own: the `Path` must not give the other programs, among
/// them `uninstall.exe`, to every terminal.
const FOLDER: &str = "bin";
pub(super) const PROGRAM: &str = r"bin\banc.exe";

/// The variables of the machine.
const KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
const VALUE: &str = "Path";
/// Windows does not start a program with a longer variable.
const MAX: usize = 32_000;
/// For each program that does not answer.
const ANNOUNCE_MS: u32 = 1000;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A variable as it is stored: nothing in it is expanded.
struct Variable {
    root: HKEY,
    key: Vec<u16>,
    name: Vec<u16>,
}

impl Variable {
    fn machine() -> Self {
        Self {
            root: HKEY_LOCAL_MACHINE,
            key: wide(KEY),
            name: wide(VALUE),
        }
    }

    /// Its text, whole or an error, and its type. A missing one is an error:
    /// this machine is not one that Banc knows.
    fn read(&self) -> std::io::Result<(u32, Vec<u16>)> {
        let mut buffer = vec![0u16; 4096];
        loop {
            let mut kind = 0;
            let mut size = (buffer.len() * 2) as u32;
            // SAFETY: the names end with a zero, and `size` is the length of
            // `buffer` in bytes.
            let status = unsafe {
                RegGetValueW(
                    self.root,
                    self.key.as_ptr(),
                    self.name.as_ptr(),
                    RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                    &mut kind,
                    buffer.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            match status {
                ERROR_SUCCESS => {
                    buffer.truncate(size as usize / 2);
                    let end = buffer.iter().position(|unit| *unit == 0);
                    buffer.truncate(end.unwrap_or(buffer.len()));
                    return Ok((kind, buffer));
                }
                ERROR_MORE_DATA if buffer.len() < 1 << 20 => {
                    buffer = vec![0; buffer.len() * 2];
                }
                status => return Err(Error::from_raw_os_error(status as i32)),
            }
        }
    }

    fn write(&self, kind: u32, text: &[u16]) -> std::io::Result<()> {
        debug_assert!(kind == REG_SZ || kind == REG_EXPAND_SZ);
        if text.len() > MAX {
            return Err(Error::new(ErrorKind::InvalidInput, "the Path is full"));
        }
        let text: Vec<u16> = text.iter().copied().chain(std::iter::once(0)).collect();
        // SAFETY: the names and `text` end with a zero, and the size is that
        // of `text` in bytes.
        let status = unsafe {
            RegSetKeyValueW(
                self.root,
                self.key.as_ptr(),
                self.name.as_ptr(),
                kind,
                text.as_ptr().cast(),
                (text.len() * 2) as u32,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(Error::from_raw_os_error(status as i32))
        }
    }

    fn add(&self, folder: &str) -> std::io::Result<Placed> {
        let (kind, path) = self.read()?;
        let Some(new) = search_path::with(&path, folder) else {
            return Ok(Placed::Already);
        };
        self.write(kind, &new)?;
        Ok(Placed::Now)
    }

    fn drop(&self, folder: &str) -> std::io::Result<()> {
        let (kind, path) = self.read()?;
        match search_path::without(&path, folder) {
            Some(new) => self.write(kind, &new),
            None => Ok(()),
        }
    }
}

/// `;` would cut the entry in two, and `%` would name a variable.
fn folder_of(programs: &Path) -> std::io::Result<String> {
    programs
        .join(FOLDER)
        .into_os_string()
        .into_string()
        .ok()
        .filter(|folder| !folder.contains([';', '%', '"']))
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "this folder cannot be in the Path"))
}

pub(super) fn install(programs: &Path) -> std::io::Result<Placed> {
    Variable::machine().add(&folder_of(programs)?)
}

pub(super) fn remove(programs: &Path) -> std::io::Result<()> {
    Variable::machine().drop(&folder_of(programs)?)
}

pub(super) fn announce() {
    let what = wide("Environment");
    let mut answer = 0;
    // SAFETY: `what` ends with a zero and outlives the call, which waits.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            what.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            ANNOUNCE_MS,
            &mut answer,
        );
    }
}

pub(super) fn is_news(programs: &Path) -> bool {
    let Ok(folder) = folder_of(programs) else {
        return false;
    };
    let own: Vec<u16> = std::env::var("PATH")
        .unwrap_or_default()
        .encode_utf16()
        .collect();
    !search_path::has(&own, &folder)
        && Variable::machine()
            .read()
            .is_ok_and(|(_, path)| search_path::has(&path, &folder))
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};

    use super::*;

    /// A key of this test alone, deleted at the end.
    struct Fake(Variable);

    impl Fake {
        fn new(name: &str, kind: u32, text: &str) -> Self {
            let fake = Self(Variable {
                root: HKEY_CURRENT_USER,
                key: wide(&format!(r"Software\BancTest-{name}-{}", std::process::id())),
                name: wide(VALUE),
            });
            let text: Vec<u16> = text.encode_utf16().collect();
            fake.0.write(kind, &text).unwrap();
            fake
        }

        fn is(&self, kind: u32, text: &str) {
            let (found, path) = self.0.read().unwrap();
            assert_eq!(String::from_utf16(&path).unwrap(), text);
            assert_eq!(found, kind);
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            // SAFETY: the key ends with a zero.
            unsafe {
                RegDeleteTreeW(self.0.root, self.0.key.as_ptr());
            }
        }
    }

    const BANC: &str = r"C:\Program Files\Banc\bin";

    #[test]
    fn the_path_keeps_its_type_and_its_variables() {
        // Longer than the first buffer, and than what `setx` cuts.
        let long = r"%SystemRoot%\system32;".to_owned() + &r"C:\Some folder;".repeat(600);
        for (name, kind) in [("expand", REG_EXPAND_SZ), ("plain", REG_SZ)] {
            let fake = Fake::new(name, kind, &long);
            assert_eq!(fake.0.add(BANC).unwrap(), Placed::Now);
            assert_eq!(fake.0.add(BANC).unwrap(), Placed::Already);
            fake.is(kind, &format!("{long}{BANC}"));
            fake.0.drop(BANC).unwrap();
            fake.is(kind, long.trim_end_matches(';'));
            fake.0.drop(BANC).unwrap();
        }
    }

    #[test]
    fn a_missing_or_full_path_is_left_alone() {
        let full = "C:\\a;".repeat(MAX / 5);
        let fake = Fake::new("full", REG_EXPAND_SZ, &full);
        assert!(fake.0.add(BANC).is_err());
        fake.is(REG_EXPAND_SZ, &full);

        let missing = Variable {
            root: HKEY_CURRENT_USER,
            key: wide(r"Software\BancTest-missing"),
            name: wide(VALUE),
        };
        assert!(missing.add(BANC).is_err());
        assert!(missing.read().is_err());
    }

    #[test]
    fn the_path_of_this_machine_can_be_read() {
        let (kind, path) = Variable::machine().read().unwrap();
        assert!(kind == REG_EXPAND_SZ || kind == REG_SZ);
        assert!(!path.is_empty());
        announce();
    }

    #[test]
    fn a_folder_that_the_path_cannot_hold() {
        assert!(folder_of(Path::new(r"C:\a;b")).is_err());
        assert!(folder_of(Path::new(r"C:\100%")).is_err());
        assert_eq!(
            folder_of(Path::new(r"C:\Program Files\Banc")).unwrap(),
            BANC
        );
    }
}
