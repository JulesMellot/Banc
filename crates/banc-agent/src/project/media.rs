//! What a project holds and what is here, folder by folder, for the window
//! to draw. Only looks: reads no content and writes nothing.

use std::collections::BTreeMap;
use std::path::Path;

use banc_platform::volume::is_present;
use banc_proto::project::{Class, Keep, Project};
use serde::{Deserialize, Serialize};

use super::keep::{brings, fetches, is_for_camera, load};
use super::{scan, Index, Result, Scan};

/// Folders below the project that make a group: a card of a camera, at most.
const DEPTH: usize = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub files: u64,
    pub bytes: u64,
}

impl Amount {
    fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }
}

/// The files of one class in one folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub class: Class,
    /// In the project. A proxy counts in the folder of its original.
    pub folder: String,
    pub here: Amount,
    pub away: Amount,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    /// What the team has, by folder.
    pub groups: Vec<Group>,
    /// What this workstation keeps of it.
    #[serde(default)]
    pub keep: Keep,
    /// Added or changed here since the last synchronization.
    pub to_send: Amount,
    /// What the next synchronization brings without anyone asking. A file
    /// freed here is not awaited.
    pub to_receive: Amount,
    /// Whether files come here without anyone asking.
    #[serde(default = "always")]
    pub arrives: bool,
}

fn always() -> bool {
    true
}

pub async fn look(socket: &Path, volume: &Path, project: &Project) -> Result<Media> {
    let root = volume.join(&project.name);
    let mut index = Index::of(project, &root)?;
    index.refresh(socket, project.id).await?;
    let here = if is_present(volume) && root.is_dir() {
        scan(&root)?
    } else {
        Scan::default()
    };
    // As the next synchronization will.
    let choice = load(&root);
    index.follow(choice, here.files.keys());
    let keep = choice.unwrap_or_default().keep;
    let mut media = count(&here, &index, keep);
    media.arrives = brings(keep, is_for_camera(socket).await);
    if !media.arrives {
        media.to_receive = Amount::default();
    }
    Ok(media)
}

fn count(here: &Scan, index: &Index, keep: Keep) -> Media {
    let mut media = Media {
        keep,
        arrives: true,
        ..Media::default()
    };
    let mut groups: BTreeMap<(String, &str), Group> = BTreeMap::new();
    for (path, remote) in index.team.iter().filter(|(_, remote)| !remote.retired) {
        let class = index.layout.class_of(path);
        // Another size of a file that never changes is not this file.
        let is_here = here
            .files
            .get(path)
            .is_some_and(|stamp| class.is_mutable() || stamp.size == remote.size);
        let folder = folder_of(path, class);
        let group = groups
            .entry((folder.clone(), name_of(class)))
            .or_insert_with(|| Group {
                class,
                folder,
                here: Amount::default(),
                away: Amount::default(),
            });
        let side = if is_here {
            &mut group.here
        } else {
            &mut group.away
        };
        side.add(remote.size);
    }
    media.groups = groups.into_values().collect();
    for (path, stamp) in &here.files {
        let known = index.here.get(path);
        let changed =
            index.layout.class_of(path).is_mutable() && known.is_none_or(|k| k.stamp != *stamp);
        match index.team.get(path) {
            Some(remote) if remote.retired || !changed => {}
            _ => media.to_send.add(stamp.size),
        }
    }
    for (path, remote) in &index.team {
        let there = here.files.contains_key(path);
        let current = index
            .here
            .get(path)
            .is_some_and(|known| known.version.hash == remote.version.hash);
        let class = index.layout.class_of(path);
        let freed = index.freed.contains_key(path);
        let awaited = fetches(keep, class, false, freed)
            && !remote.retired
            && !(there && (current || !class.is_mutable()));
        if awaited {
            media.to_receive.add(remote.size);
        }
    }
    media
}

/// `Class` has no order.
fn name_of(class: Class) -> &'static str {
    match class {
        Class::Original => "original",
        Class::Proxy => "proxy",
        Class::Media => "media",
        Class::Export => "export",
    }
}

fn folder_of(path: &str, class: Class) -> String {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    folder
        .split('/')
        .filter(|name| class != Class::Proxy || !name.eq_ignore_ascii_case("proxy"))
        .take(DEPTH)
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use banc_blobs::Hash;

    use super::super::{Gone, Known, Remote, Stamp, Version};
    use super::*;

    fn team(files: &[(&str, u64, bool)]) -> Index {
        let remote = |size, retired| Remote {
            version: Version {
                hash: Hash::of(b"x"),
                revision: 1,
            },
            size,
            retired,
        };
        Index {
            team: files
                .iter()
                .map(|(path, size, retired)| ((*path).to_owned(), remote(*size, *retired)))
                .collect(),
            ..Index::default()
        }
    }

    fn here(files: &[(&str, u64)]) -> Scan {
        let stamp = |size| Stamp {
            size,
            modified: None,
        };
        Scan {
            files: files
                .iter()
                .map(|(path, size)| ((*path).to_owned(), stamp(*size)))
                .collect(),
            refused: Vec::new(),
        }
    }

    /// As the last synchronization left it.
    fn synced(size: u64) -> Known {
        Known {
            version: Version {
                hash: Hash::of(b"x"),
                revision: 1,
            },
            stamp: Stamp {
                size,
                modified: None,
            },
        }
    }

    fn shown(media: &Media) -> Vec<(&str, &str, u64, u64)> {
        media
            .groups
            .iter()
            .map(|group| {
                let folder = group.folder.as_str();
                (
                    name_of(group.class),
                    folder,
                    group.here.bytes,
                    group.away.bytes,
                )
            })
            .collect()
    }

    #[test]
    fn each_folder_says_what_is_here_and_what_is_not() {
        let mut index = team(&[
            ("Rushes/D01/CamA/a.mov", 100, false),
            ("Rushes/D01/CamA/b.mov", 50, false),
            ("Rushes/D01/CamA/Proxy/a.mov", 5, false),
            ("Rushes/D02/CamA/Card01/PRIVATE/CLIP/c.mxf", 70, false),
            ("Audio/voice.wav", 3, false),
            ("Exports/v1.mov", 9, true),
        ]);
        index.here.insert("Audio/voice.wav".to_owned(), synced(4));
        let media = count(
            &here(&[
                ("Rushes/D01/CamA/a.mov", 100),
                ("Rushes/D01/CamA/Proxy/a.mov", 5),
                ("Audio/voice.wav", 4),
                ("Audio/new.wav", 8),
                ("Exports/v1.mov", 9),
            ]),
            &index,
            Keep::Proxies,
        );
        assert_eq!(
            shown(&media),
            [
                ("media", "Audio", 3, 0),
                ("original", "Rushes/D01/CamA", 100, 50),
                ("proxy", "Rushes/D01/CamA", 5, 0),
                ("original", "Rushes/D02/CamA/Card01", 0, 70),
            ]
        );
        assert_eq!(media.to_send, Amount { files: 1, bytes: 8 });
        assert_eq!(media.to_receive, Amount::default());
    }

    #[test]
    fn a_rush_of_another_size_is_not_here() {
        let index = team(&[("Rushes/D01/CamA/a.mov", 100, false)]);
        let media = count(
            &here(&[("Rushes/D01/CamA/a.mov", 60)]),
            &index,
            Keep::Proxies,
        );
        assert_eq!(shown(&media), [("original", "Rushes/D01/CamA", 0, 100)]);
        assert_eq!(media.to_send, Amount::default());
        assert_eq!(media.to_receive, Amount::default(), "on request only");
    }

    #[test]
    fn work_waits_on_both_sides() {
        let mut index = team(&[
            ("Audio/changed.wav", 3, false),
            ("Audio/older.wav", 5, false),
            ("Audio/freed.wav", 7, false),
            ("Rushes/D01/CamA/Proxy/a.mov", 11, false),
        ]);
        index.here.insert("Audio/changed.wav".to_owned(), synced(3));
        let mut older = synced(4);
        older.version.hash = Hash::of(b"before");
        index.here.insert("Audio/older.wav".to_owned(), older);
        let freed = Gone {
            version: index.team["Audio/freed.wav"].version,
            doubled: false,
        };
        index.freed.insert("Audio/freed.wav".to_owned(), freed);
        let media = count(
            &here(&[("Audio/changed.wav", 2), ("Audio/older.wav", 4)]),
            &index,
            Keep::Proxies,
        );
        assert_eq!(media.to_send, Amount { files: 1, bytes: 2 });
        let waiting = Amount {
            files: 2,
            bytes: 16,
        };
        assert_eq!(media.to_receive, waiting);
    }
}
