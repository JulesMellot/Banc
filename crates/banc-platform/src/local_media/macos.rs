use std::io;
use std::path::Path;

use super::unix::open_dir;

pub(super) const PATH: &str = "/Users/Shared/Banc";

/// `/Users/Shared` is open to every account. The service stays out of it: a
/// link planted there would make root change something else.
pub(super) fn prepare() -> io::Result<()> {
    Ok(())
}

pub(super) fn create(folder: &Path) -> io::Result<()> {
    open_dir(Path::new(PATH))?;
    open_dir(folder)
}
