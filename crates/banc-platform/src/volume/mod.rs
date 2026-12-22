//! The Banc volume: the same path on every workstation, because Resolve
//! stores absolute paths (section 4 of the plan). A real local volume, with
//! no driver.
//!
//! Created by the service, which already has the rights: the user has
//! nothing to type. The place is never chosen by the caller.

use std::path::{Path, PathBuf};

mod open;
pub use open::open_file;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

/// The volume on macOS and Linux.
pub const UNIX_PATH: &str = "/Volumes/Banc";
/// The volume on Windows.
pub const WINDOWS_PATH: &str = r"B:\";

#[derive(Debug, thiserror::Error)]
pub enum VolumeError {
    /// Something else is at the volume's place. Banc does not touch it.
    #[error("{0} is already used by something else")]
    Occupied(PathBuf),
    #[error("creating the Banc volume: {0}")]
    Io(#[from] std::io::Error),
}

/// Where the volume is on this system, whether it exists or not.
pub fn path() -> &'static Path {
    Path::new(os::PATH)
}

/// Creates or mounts the volume if needed. Runs system commands: not for an
/// async thread.
pub fn ensure() -> Result<&'static Path, VolumeError> {
    os::ensure()?;
    Ok(path())
}
