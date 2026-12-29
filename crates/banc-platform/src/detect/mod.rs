//! Looks for a package that someone else installed, for the detection rules
//! of the manifest.
//!
//! The service runs as the system: everything here only reads, takes a full
//! path that `banc_proto::detect` accepts, follows no link below the root of
//! the disk or the system's own folder, and reads a bounded size. What is
//! read is a version, to be compared by the caller and sent nowhere.

use std::io::{Error, ErrorKind, Read, Result};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use banc_proto::detect::{is_text, split_path, MAX_VERSION};
use banc_proto::machine::Os;

use crate::plist;
use crate::volume::open::{find_below, open_below};

#[cfg(target_os = "windows")]
mod windows;

/// Largest `Info.plist` read.
const MAX_PLIST: u64 = 1024 * 1024;
/// How deep a font or a plugin is looked for below its folder.
const MAX_DEPTH: usize = 4;
/// Most entries looked at below one folder.
const MAX_ENTRIES: usize = 20_000;

/// What was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Missing,
    Present,
    Version(String),
    /// Something is there, but it cannot be told what: no version, a link,
    /// no right to read.
    Unreadable,
}

impl Found {
    fn of(result: Result<()>) -> Self {
        match result {
            Ok(()) => Self::Present,
            Err(error) if error.kind() == ErrorKind::NotFound => Self::Missing,
            Err(_) => Self::Unreadable,
        }
    }

    fn version(text: Option<String>) -> Self {
        match text {
            Some(text) if is_text(&text, MAX_VERSION) => Self::Version(text.trim().to_owned()),
            _ => Self::Unreadable,
        }
    }
}

/// A full path of this system: its disk, and the names below it.
fn located(path: &str) -> Result<(PathBuf, String)> {
    let os = Os::from_str(crate::machine::OS).map_err(|_| ErrorKind::Unsupported)?;
    let (root, inside) = split_path(os, path).ok_or(ErrorKind::InvalidInput)?;
    // A drive letter can lead to another machine.
    #[cfg(target_os = "windows")]
    if !crate::volume::is_local_drive(root) {
        return Err(ErrorKind::NotFound.into());
    }
    Ok((PathBuf::from(root), inside))
}

/// A file or a folder.
pub fn path(path: &str) -> Found {
    Found::of(located(path).and_then(|(root, inside)| find_below(&root, &inside)))
}

/// The version of the application or plugin at `path`, from its
/// `Contents/Info.plist`.
pub fn bundle(path: &str) -> Found {
    match located(path) {
        Ok((root, inside)) => bundle_below(&root, &inside),
        Err(error) => Found::of(Err(error)),
    }
}

fn bundle_below(root: &Path, inside: &str) -> Found {
    match Found::of(find_below(root, inside)) {
        Found::Present => Found::version(bundle_version(root, inside).ok().flatten()),
        other => other,
    }
}

fn bundle_version(root: &Path, inside: &str) -> Result<Option<String>> {
    let file = open_below(root, &format!("{inside}/Contents/Info.plist"))?;
    let mut bytes = Vec::new();
    file.take(MAX_PLIST + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_PLIST {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(["CFBundleShortVersionString", "CFBundleVersion"]
        .iter()
        .find_map(|key| plist::string(&bytes, key)))
}

/// A text value of `HKEY_LOCAL_MACHINE\<key>`, on Windows. Nothing in it is
/// expanded.
pub fn registry(key: &str, value: &str) -> Found {
    #[cfg(target_os = "windows")]
    return windows::registry(key, value);
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (key, value);
        Found::Unreadable
    }
}

/// The font file `name` in one of `folders`, or below.
pub fn font(folders: &[PathBuf], name: &str) -> Found {
    for folder in folders {
        match search(folder, name) {
            Ok(None) => {}
            Ok(Some(_)) => return Found::Present,
            Err(_) => return Found::Unreadable,
        }
    }
    Found::Missing
}

/// The OFX plugin `name` in `folder`, or below: some vendors have a folder of
/// their own. Its version is only read when it is asked for.
pub fn ofx_bundle(folder: &Path, name: &str, with_version: bool) -> Found {
    match search(folder, name) {
        Ok(None) => Found::Missing,
        Ok(Some(_)) if !with_version => Found::Present,
        Ok(Some(inside)) => bundle_below(folder, &inside),
        Err(_) => Found::Unreadable,
    }
}

/// Where `name` is below `folder`, without entering a link or a bundle. Each
/// folder is asked for the name itself, so that the disk decides whether
/// upper and lower case differ.
fn search(folder: &Path, name: &str) -> Result<Option<String>> {
    let mut pending = vec![(String::new(), 0)];
    let mut entries = 0;
    while let Some((at, depth)) = pending.pop() {
        match find_below(folder, &format!("{at}{name}")) {
            Ok(()) => return Ok(Some(format!("{at}{name}"))),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if depth == MAX_DEPTH {
            continue;
        }
        let listed = match std::fs::read_dir(folder.join(&at)) {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            listed => listed?,
        };
        for entry in listed {
            let entry = entry?;
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err(Error::other("too many files"));
            }
            // A name that is not Unicode cannot be in a rule either, but
            // what is below it would be missed: nothing real does that.
            let Ok(found) = entry.file_name().into_string() else {
                continue;
            };
            if entry.file_type()?.is_dir() && !found.ends_with(".bundle") {
                pending.push((format!("{at}{found}/"), depth + 1));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A folder whose path goes through no link, unlike `/var` on macOS.
    fn folder() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = fs::canonicalize(dir.path()).unwrap();
        // Windows answers `\\?\C:\...`.
        let text = path.to_str().unwrap();
        let path = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text));
        (dir, path)
    }

    fn text(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn plugin(folder: &Path, plist: &[u8]) {
        fs::create_dir_all(folder.join("Contents")).unwrap();
        fs::write(folder.join("Contents/Info.plist"), plist).unwrap();
    }

    fn xml(version: &str) -> Vec<u8> {
        format!("<key>CFBundleShortVersionString</key><string>{version}</string>").into_bytes()
    }

    fn version(text: &str) -> Found {
        Found::Version(text.to_owned())
    }

    #[test]
    fn a_file_and_a_folder_are_present() {
        let (_dir, root) = folder();
        fs::write(root.join("a.dll"), b"x").unwrap();
        assert_eq!(path(text(&root)), Found::Present);
        assert_eq!(path(text(&root.join("a.dll"))), Found::Present);
        assert_eq!(path(text(&root.join("b.dll"))), Found::Missing);
        assert_eq!(path(text(&root.join("no").join("b.dll"))), Found::Missing);
    }

    #[test]
    fn only_a_full_path_is_looked_at() {
        for wrong in [
            "",
            "Cargo.toml",
            "~/x",
            "../x",
            r"\\server\share\x",
            "%TEMP%",
        ] {
            assert_eq!(path(wrong), Found::Unreadable, "{wrong}");
            assert_eq!(bundle(wrong), Found::Unreadable, "{wrong}");
        }
    }

    #[test]
    fn the_version_of_a_bundle() {
        let (_dir, root) = folder();
        let at = root.join("Glow.app");
        assert_eq!(bundle(text(&at)), Found::Missing);
        plugin(&at, &xml(" 2025.0.1 "));
        assert_eq!(bundle(text(&at)), version("2025.0.1"));
        plugin(&at, plist::tests::BINARY);
        assert_eq!(bundle(text(&at)), version("2025.0.1"));
        plugin(&at, b"<key>CFBundleVersion</key><string>12</string>");
        assert_eq!(bundle(text(&at)), version("12"));
    }

    #[test]
    fn a_bundle_without_a_usable_version_is_unreadable() {
        let (_dir, root) = folder();
        let at = root.join("Glow.app");
        let mut large = xml("1.0");
        large.resize(MAX_PLIST as usize + 1, b' ');
        for plist in [&b"nothing"[..], &xml(""), &xml(&"1".repeat(65)), &large] {
            plugin(&at, plist);
            assert_eq!(bundle(text(&at)), Found::Unreadable);
        }
        fs::remove_file(at.join("Contents/Info.plist")).unwrap();
        assert_eq!(bundle(text(&at)), Found::Unreadable);
    }

    #[test]
    fn a_plugin_is_found_in_the_folder_of_its_vendor() {
        let (_dir, root) = folder();
        let name = "Glow.ofx.bundle";
        let ofx = root.join("ofx");
        assert_eq!(ofx_bundle(&ofx, name, false), Found::Missing);
        fs::create_dir_all(ofx.join("Vendor").join(name)).unwrap();
        assert_eq!(ofx_bundle(&ofx, name, false), Found::Present);
        assert_eq!(ofx_bundle(&ofx, name, true), Found::Unreadable);
        plugin(&ofx.join("Vendor").join(name), &xml("3.1"));
        assert_eq!(ofx_bundle(&ofx, name, true), version("3.1"));
        assert_eq!(ofx_bundle(&ofx, "Other.ofx.bundle", true), Found::Missing);
        // Not a plugin of its own.
        fs::create_dir_all(ofx.join("Big.ofx.bundle/In.ofx.bundle")).unwrap();
        assert_eq!(ofx_bundle(&ofx, "In.ofx.bundle", false), Found::Missing);
    }

    #[test]
    fn a_font_is_found_in_every_folder_up_to_a_depth() {
        let (_dir, root) = folder();
        let folders = [root.join("none"), root.join("fonts")];
        let deep = root.join("fonts/a/b/c/d");
        fs::create_dir_all(deep.join("e")).unwrap();
        fs::write(deep.join("Inter.ttf"), b"x").unwrap();
        fs::write(deep.join("e/Deep.ttf"), b"x").unwrap();
        assert_eq!(font(&folders, "Inter.ttf"), Found::Present);
        assert_eq!(font(&folders, "Deep.ttf"), Found::Missing);
        assert_eq!(font(&folders, "Mono.ttf"), Found::Missing);
    }

    #[test]
    fn links_are_not_followed() {
        let (_dir, root) = folder();
        plugin(&root.join("real/Glow.ofx.bundle"), &xml("1.0"));
        fs::write(root.join("real/Inter.ttf"), b"x").unwrap();
        fs::create_dir(root.join("shared")).unwrap();
        // Windows reserves them to administrators, unless in developer mode.
        if crate::fs::symlink(&root.join("real"), &root.join("shared/link")).is_err() {
            return;
        }
        let through = root.join("shared/link/Glow.ofx.bundle");
        assert_eq!(path(text(&through)), Found::Unreadable);
        assert_eq!(bundle(text(&through)), Found::Unreadable);
        assert_eq!(path(text(&root.join("shared/link"))), Found::Unreadable);
        // Below a folder of the system, what a link holds does not count.
        let shared = root.join("shared");
        assert_eq!(
            font(std::slice::from_ref(&shared), "Inter.ttf"),
            Found::Missing
        );
        assert_eq!(ofx_bundle(&shared, "Glow.ofx.bundle", true), Found::Missing);
    }

    #[test]
    fn the_registry_only_exists_on_windows() {
        let found = registry(r"SOFTWARE\Banc\Nothing here", "DisplayVersion");
        let expected = if crate::machine::OS == "windows" {
            Found::Missing
        } else {
            Found::Unreadable
        };
        assert_eq!(found, expected);
    }
}
