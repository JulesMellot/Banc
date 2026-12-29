//! Disk images (`.dmg`), which only macOS reads.

use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(not(target_os = "macos"))]
mod none;
#[cfg(not(target_os = "macos"))]
use none as os;

/// An open image, closed when this is dropped.
#[derive(Debug)]
pub struct Mounted {
    at: PathBuf,
}

impl Mounted {
    /// Shows the content of `image` in `at`, a folder that already exists,
    /// read-only and out of the Finder.
    pub fn open(image: &Path, at: &Path) -> std::io::Result<Self> {
        os::attach(image, at)?;
        Ok(Self { at: at.to_owned() })
    }

    pub fn path(&self) -> &Path {
        &self.at
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        if let Err(error) = os::detach(&self.at) {
            tracing::debug!(name: "disk_image_busy", "closing a disk image: {error}");
        }
    }
}

/// Closes an image left open in `at` by a program that was stopped.
pub fn close_leftover(at: &Path) {
    let _ = os::detach(at);
}
