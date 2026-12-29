//! Puts into the folder of the exports those of a classic project that
//! someone rendered into `Export/` or `05_EXPORTS/`
//! ([`banc_proto::folders::Layout::misplaced_export`]), when a person asks.
//!
//! Only the list of the project changes: the content gets its second place
//! first, and only then is the first one retired. No file is moved or deleted
//! on any disk, so the clips that use one go on, and cut anywhere, asking
//! again does the rest.

use std::collections::BTreeMap;
use std::path::Path;

use banc_blobs::Hash;
use banc_proto::folders::Layout;
use banc_proto::project::{self, valid_path, Project, Refusal, Reply};
use serde::{Deserialize, Serialize};

use super::{ask_server, check_open, folder_of, Index, ProjectError, Remote, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub from: String,
    pub to: String,
}

struct Step {
    from: String,
    to: String,
    remote: Remote,
    /// The content already has this place.
    there: bool,
}

/// The place of each misplaced export. An export never changes: one whose
/// place has something else gets a number.
fn steps(layout: Layout, team: &BTreeMap<String, Remote>) -> Vec<Step> {
    // Two names that differ by their case are one file on two systems.
    let mut taken: BTreeMap<String, Hash> = team
        .iter()
        .map(|(path, remote)| (path.to_lowercase(), remote.version.hash))
        .collect();
    let mut steps = Vec::new();
    for (path, remote) in team.iter().filter(|(_, remote)| !remote.retired) {
        let Some(wanted) = layout.misplaced_export(path) else {
            continue;
        };
        let (stem, end) = match wanted.rsplit_once('.') {
            Some((stem, end)) if !end.contains('/') => (stem.to_owned(), format!(".{end}")),
            _ => (wanted.clone(), String::new()),
        };
        let mut to = wanted;
        let mut number = 1;
        let there = loop {
            match taken.get(&to.to_lowercase()) {
                None => break false,
                Some(hash) if *hash == remote.version.hash => break true,
                Some(_) => {
                    number += 1;
                    to = format!("{stem} {number}{end}");
                }
            }
        };
        if valid_path(&to) {
            taken.insert(to.to_lowercase(), remote.version.hash);
            steps.push(Step {
                from: path.clone(),
                to,
                remote: *remote,
                there,
            });
        }
    }
    steps
}

pub async fn refile(socket: &Path, volume: &Path, project: &Project) -> Result<Vec<Moved>> {
    check_open(project)?;
    let mut index = Index::of(project, &folder_of(volume, &project.name)?)?;
    index.refresh(socket, project.id).await?;
    let mut moved = Vec::new();
    for step in steps(project.layout, &index.team) {
        let version = step.remote.version;
        if !step.there {
            // The server only lists what this machine holds.
            crate::files::hold(socket, version.hash)
                .await
                .map_err(|error| {
                    ProjectError::new("project_content_missing", format!("{error:#}"))
                })?;
            let request = project::Request::Commit {
                project: project.id,
                path: step.to.clone(),
                hash: version.hash,
                base: 0,
                timeline: None,
                on_proxies: None,
                by_hand: true,
                in_resolve: false,
            };
            let Reply::Committed { path, .. } = ask_server(socket, request).await? else {
                return Err(ProjectError::unexpected());
            };
            // Someone published another file there at this very moment.
            if path.to_lowercase() != step.to.to_lowercase() {
                return Err(ProjectError::refused(Refusal::Changed));
            }
        } else if let Some(revision) = retired_revision(&index.team, &step.to) {
            retire(socket, project, &step.to, revision, false).await?;
        }
        retire(socket, project, &step.from, version.revision, true).await?;
        moved.push(Moved {
            from: step.from,
            to: step.to,
        });
    }
    Ok(moved)
}

/// The revision of a retired file, whatever the case of its path.
fn retired_revision(team: &BTreeMap<String, Remote>, path: &str) -> Option<u32> {
    team.iter()
        .find(|(known, remote)| remote.retired && known.to_lowercase() == path.to_lowercase())
        .map(|(_, remote)| remote.version.revision)
}

async fn retire(
    socket: &Path,
    project: &Project,
    path: &str,
    revision: u32,
    retired: bool,
) -> Result<()> {
    let request = project::Request::Retire {
        project: project.id,
        path: path.to_owned(),
        revision,
        retired,
    };
    match ask_server(socket, request).await? {
        Reply::Committed { .. } => Ok(()),
        _ => Err(ProjectError::unexpected()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Version;
    use super::*;

    fn team(files: &[(&str, &[u8], bool)]) -> BTreeMap<String, Remote> {
        let one = |(path, content, retired): &(&str, &[u8], bool)| {
            let version = Version {
                hash: Hash::of(content),
                revision: 1,
            };
            let remote = Remote {
                version,
                size: 1,
                retired: *retired,
            };
            ((*path).to_owned(), remote)
        };
        files.iter().map(one).collect()
    }

    #[test]
    fn each_misplaced_export_gets_a_free_place() {
        let team = team(&[
            ("Export/client/v1.mov", b"1", false),
            // Another export has its place, and its number.
            ("Export/v2.mov", b"2", false),
            ("Exports/V2.mov", b"other", false),
            ("Exports/v2 2.mov", b"another", false),
            // Cut after its second place.
            ("Export/v3.mov", b"3", false),
            ("Exports/v3.mov", b"3", false),
            // Two folders lead to one place.
            ("05_EXPORTS/v4.mov", b"4", false),
            ("Export/v4.mov", b"four", false),
            ("Export/old.mov", b"5", true),
            ("Media/v6.mov", b"6", false),
            ("Exports/v7.mov", b"7", false),
        ]);
        let found: Vec<_> = steps(Layout::Classic, &team)
            .into_iter()
            .map(|step| (step.from, step.to, step.there))
            .collect();
        let expected = [
            ("05_EXPORTS/v4.mov", "Exports/v4.mov", false),
            ("Export/client/v1.mov", "Exports/client/v1.mov", false),
            ("Export/v2.mov", "Exports/v2 3.mov", false),
            ("Export/v3.mov", "Exports/v3.mov", true),
            ("Export/v4.mov", "Exports/v4 2.mov", false),
        ];
        let expected = expected.map(|(from, to, there)| (from.to_owned(), to.to_owned(), there));
        assert_eq!(found, expected);
        assert!(steps(Layout::Numbered, &team).is_empty());
    }

    #[test]
    fn a_retired_export_with_the_same_content_comes_back() {
        let team = team(&[("Export/a.mov", b"1", false), ("Exports/A.mov", b"1", true)]);
        let steps = steps(Layout::Classic, &team);
        assert!(steps[0].there);
        assert_eq!(retired_revision(&team, &steps[0].to), Some(1));
        assert_eq!(retired_revision(&team, "Export/a.mov"), None);
    }
}
