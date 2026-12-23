use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) fn folder() -> std::io::Result<PathBuf> {
    Ok(PathBuf::from("/usr/local/share/fonts/banc"))
}

/// The folders of the distribution and of the administrator.
pub(super) fn folders() -> std::io::Result<Vec<PathBuf>> {
    Ok(["/usr/local/share/fonts", "/usr/share/fonts"]
        .map(PathBuf::from)
        .to_vec())
}

/// Refreshes the font cache. Without `fontconfig` nothing reads the cache.
fn refresh() {
    let refreshed = Command::new("fc-cache")
        .arg("-f")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(error) = refreshed {
        tracing::debug!("fc-cache: {error}");
    }
}

pub(super) fn registered(_font: &Path) -> std::io::Result<()> {
    refresh();
    Ok(())
}

pub(super) fn unregistered(_font: &Path) -> std::io::Result<()> {
    refresh();
    Ok(())
}
