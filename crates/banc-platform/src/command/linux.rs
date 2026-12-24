use std::path::Path;

use super::{link, Placed};

pub(super) const PROGRAM: &str = "banc";

/// Not `/usr/bin`, which belongs to the package manager: an automatic update
/// does not go through it. This folder is for what the machine adds itself.
const LINK: &str = "/usr/local/bin/banc";

fn is_ours(target: &Path) -> bool {
    target.starts_with(crate::package::ROOT)
}

pub(super) fn install(programs: &Path) -> std::io::Result<Placed> {
    link::install(Path::new(LINK), &programs.join(PROGRAM), is_ours)
}

pub(super) fn remove(programs: &Path) -> std::io::Result<()> {
    link::remove(Path::new(LINK), &programs.join(PROGRAM), is_ours)
}

pub(super) fn announce() {}

pub(super) fn is_news(_programs: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_programs_of_the_package() {
        assert!(is_ours(Path::new("/opt/banc/bin/banc")));
        assert!(!is_ours(Path::new("/opt/banc-other/banc")));
        assert!(!is_ours(Path::new("/usr/bin/banc")));
    }
}
