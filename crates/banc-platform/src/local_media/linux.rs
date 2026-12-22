use std::io;
use std::path::Path;

use super::unix::open_dir;

/// No folder of the system is both permanent and open to every account: the
/// service makes this one. `/var/tmp` loses its files after 30 days, and the
/// stills with them.
pub(super) const PATH: &str = "/var/lib/banc-resolve";

pub(super) fn prepare() -> io::Result<()> {
    open_dir(Path::new(PATH))
}

pub(super) fn create(folder: &Path) -> io::Result<()> {
    open_dir(folder)
}
