use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};

use banc_proto::detect::MAX_VERSION;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
    KEY_WOW64_64KEY, RRF_NOEXPAND, RRF_RT_REG_SZ,
};

use super::Found;

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub(super) fn registry(key: &str, value: &str) -> Found {
    read(HKEY_LOCAL_MACHINE, key, value)
}

/// The programs of 32 bits are in `SOFTWARE\WOW6432Node`, which the rule
/// says itself. Only a plain text counts: Windows expands nothing.
fn read(root: HKEY, path: &str, value: &str) -> Found {
    let (path, value) = (wide(path), wide(value));
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: `path` ends with a zero; the key is closed below.
    let opened = unsafe {
        RegOpenKeyExW(
            root,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    match opened {
        ERROR_SUCCESS => {}
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => return Found::Missing,
        _ => return Found::Unreadable,
    }
    // A longer text is an error, never cut. Without `RRF_NOEXPAND`, Windows
    // expands the variables of a text and calls the result a plain one.
    let mut buffer = [0u16; MAX_VERSION + 1];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `value` ends with a zero and `size` is the length of `buffer`
    // in bytes.
    let status = unsafe {
        RegGetValueW(
            key,
            std::ptr::null(),
            value.as_ptr(),
            RRF_NOEXPAND | RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    // SAFETY: opened above, not used again.
    unsafe {
        RegCloseKey(key);
    }
    if status != ERROR_SUCCESS {
        return Found::Unreadable;
    }
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    Found::version(OsString::from_wide(&buffer[..end]).into_string().ok())
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegDeleteTreeW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD,
        REG_EXPAND_SZ, REG_SZ,
    };

    use super::*;

    /// A key of this test alone, deleted at the end.
    struct Key(String);

    impl Key {
        fn set(&self, name: &str, kind: u32, data: &[u16]) {
            let (path, name) = (wide(&self.0), wide(name));
            // SAFETY: both names end with a zero, and the size is that of
            // `data` in bytes.
            let status = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    path.as_ptr(),
                    name.as_ptr(),
                    kind,
                    data.as_ptr().cast(),
                    (data.len() * 2) as u32,
                )
            };
            assert_eq!(status, ERROR_SUCCESS);
        }

        fn read(&self, name: &str) -> Found {
            read(HKEY_CURRENT_USER, &self.0, name)
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            let path = wide(&self.0);
            // SAFETY: the path ends with a zero.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
        }
    }

    #[test]
    fn a_text_is_a_version_and_nothing_else_is() {
        let key = Key(format!(r"SOFTWARE\Banc test {}", std::process::id()));
        assert_eq!(key.read("Version"), Found::Missing);
        key.set("Version", REG_SZ, &wide("2025.0.1"));
        assert_eq!(key.read("Version"), Found::Version("2025.0.1".to_owned()));
        assert_eq!(key.read("version"), key.read("Version"), "case");
        assert_eq!(key.read("Other"), Found::Unreadable);
        key.set("Long", REG_SZ, &wide(&"1".repeat(MAX_VERSION + 1)));
        key.set("Longest", REG_SZ, &wide(&"1".repeat(MAX_VERSION)));
        key.set("Empty", REG_SZ, &wide(""));
        key.set("Number", REG_DWORD, &[7, 0]);
        key.set("Expanded", REG_EXPAND_SZ, &wide("%OS%"));
        assert_eq!(key.read("Longest"), Found::Version("1".repeat(MAX_VERSION)));
        for name in ["Long", "Empty", "Number", "Expanded"] {
            assert_eq!(key.read(name), Found::Unreadable, "{name}");
        }
        let (path, name) = (wide(&key.0), wide("Version"));
        // SAFETY: both names end with a zero.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr()) };
        assert_eq!(key.read("Version"), Found::Unreadable, "the key is there");
    }

    #[test]
    fn reads_the_machine_part_of_the_registry() {
        // Frozen by Microsoft since Windows 8.1.
        let found = registry(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentVersion",
        );
        assert_eq!(found, Found::Version("6.3".to_owned()));
    }
}
