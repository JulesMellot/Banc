//! The renders of Resolve that are not finished, as the session helper sees
//! them in the render queue. A file that Resolve is writing, or that a
//! cancelled render left, looks like any other once nothing writes to it.

use std::fs;
use std::path::Path;

use banc_proto::project::{LOCAL_DIR, RENDERS, UNFINISHED};
use serde::Deserialize;

use super::originals::{inside, same};
use super::Stamp;

/// Written by `banc_session::renders`.
#[derive(Debug, Deserialize)]
struct Entry {
    /// As Resolve gives it.
    path: String,
    /// The job left the queue, and this is what it left on the disk: another
    /// file at this path is not concerned. `None`: the job is in the queue.
    left: Option<Stamp>,
}

/// By path in the project, folded by [`same`].
#[derive(Debug, Default)]
pub(super) struct Unfinished(Vec<(String, Option<Stamp>)>);

impl Unfinished {
    pub fn load(root: &Path, project: &str) -> Self {
        let file = root.join(LOCAL_DIR).join(RENDERS).join(UNFINISHED);
        let entries: Vec<Entry> = fs::read(file)
            .ok()
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default();
        let volume = root.parent().unwrap_or(root).to_string_lossy();
        let known = entries.into_iter().filter_map(|entry| {
            let path = inside(&entry.path, &[&volume], project)?;
            Some((same(&path), entry.left))
        });
        Self(known.collect())
    }

    pub fn holds(&self, path: &str, stamp: Stamp) -> bool {
        let path = same(path);
        self.0
            .iter()
            .any(|(held, left)| *held == path && left.is_none_or(|left| left == stamp))
    }
}
