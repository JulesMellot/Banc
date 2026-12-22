use std::io;
use std::path::Path;

/// Written in full, not read from `%PUBLIC%`: it must be the same on every
/// machine.
pub(super) const PATH: &str = r"C:\Users\Public\Banc";

pub(super) fn prepare() -> io::Result<()> {
    Ok(())
}

/// What is created there inherits the rights of the public folder.
pub(super) fn create(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}
