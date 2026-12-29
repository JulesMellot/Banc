//! The names of the folders of a project here, without asking the server: the
//! synchronization, which makes the folders, wrote them down.

use std::path::Path;

use banc_proto::folders::{Layout, LAYOUT};
use banc_proto::project::LOCAL_DIR;

/// `folder` is the one of the project. Without a word, it is a classic one.
pub fn layout(folder: &Path) -> Layout {
    std::fs::read_to_string(folder.join(LOCAL_DIR).join(LAYOUT))
        .ok()
        .and_then(|layout| layout.parse().ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_without_a_word_is_a_classic_one() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(layout(dir.path()), Layout::Classic);
        let private = dir.path().join(LOCAL_DIR);
        std::fs::create_dir(&private).unwrap();
        std::fs::write(private.join(LAYOUT), Layout::Numbered.as_str()).unwrap();
        assert_eq!(layout(dir.path()), Layout::Numbered);
    }
}
