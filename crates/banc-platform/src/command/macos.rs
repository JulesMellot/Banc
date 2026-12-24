use std::path::Path;

use super::{link, Placed};

pub(super) const PROGRAM: &str = "banc";

/// In the `PATH` of every terminal (`/etc/paths`), even where the folder does
/// not exist yet.
const LINK: &str = "/usr/local/bin/banc";

/// The command inside an application, wherever that one is.
fn is_ours(target: &Path) -> bool {
    target.ends_with("Contents/MacOS/banc")
        && target
            .ancestors()
            .nth(3)
            .and_then(Path::extension)
            .is_some_and(|extension| extension == "app")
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
    fn only_the_command_of_an_application() {
        assert!(is_ours(Path::new(
            "/Applications/Banc.app/Contents/MacOS/banc"
        )));
        assert!(is_ours(Path::new(
            "/Users/lea/Banc 2.app/Contents/MacOS/banc"
        )));
        assert!(!is_ours(Path::new("/opt/homebrew/bin/banc")));
        assert!(!is_ours(Path::new("/tmp/Contents/MacOS/banc")));
    }
}
