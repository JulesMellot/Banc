//! What the cameras wrote in the clips of a project, on this workstation:
//! what the team knows, kept in `.banc/clips.json`, and what this workstation
//! adds for the clips that nobody read yet.
//!
//! A synchronization does it once the files went, for a few seconds at most.
//! The next one goes on: nothing here is worth a wait, and nothing of it can
//! make a synchronization fail.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Context;
use banc_blobs::Hash;
use banc_proto::clip::{ClipFacts, ReadClip, READER};
use banc_proto::project::{self, Class, Project, Reply, CLIPS, LOCAL_DIR};
use banc_proto::proxies::is_movie;
use banc_proto::review::page;
use banc_proto::services::PAGE;
use serde::{Deserialize, Serialize};

use super::{ask_server, facts, place, Index, ProjectError, Result, Stamp};

/// Longest time that one synchronization reads clips.
const BUDGET: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Known {
    pub reader: u32,
    pub facts: ClipFacts,
}

/// What this workstation knows of the clips of a project. Lost, it is read
/// again from the server.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Clips {
    /// [`READER`] of the Banc that wrote it: an older one left out the facts
    /// that it did not know.
    format: u32,
    uid: String,
    restored: i64,
    position: i64,
    pub known: BTreeMap<Hash, Known>,
}

impl Clips {
    pub fn load(root: &Path, project: &Project) -> Self {
        let read = fs::read(root.join(LOCAL_DIR).join(CLIPS)).ok();
        read.and_then(|json| serde_json::from_slice::<Self>(&json).ok())
            .filter(|clips| clips.format == READER && clips.uid == project.uid)
            .unwrap_or_else(|| Self {
                format: READER,
                uid: project.uid.clone(),
                ..Self::default()
            })
    }

    fn save(&self, root: &Path) -> Result<()> {
        let path = root.join(LOCAL_DIR).join(CLIPS);
        let temporary = path.with_extension("tmp");
        let json = serde_json::to_vec(self).context("writing the facts of the clips")?;
        fs::write(&temporary, json).context("writing the facts of the clips")?;
        fs::rename(&temporary, &path).context("writing the facts of the clips")?;
        Ok(())
    }

    /// What the team learned since. Returns the reader of the server, and
    /// whether something changed.
    pub async fn refresh(&mut self, socket: &Path, project: i64) -> Result<(u32, bool)> {
        let mut changed = false;
        loop {
            let request = project::Request::ClipFacts {
                project,
                after: self.position,
            };
            let Reply::ClipFacts {
                clips,
                reader,
                restored,
            } = ask_server(socket, request).await?
            else {
                return Err(ProjectError::unexpected());
            };
            if restored != self.restored {
                (self.restored, self.position) = (restored, 0);
                self.known.clear();
                changed = true;
                continue;
            }
            let Some(last) = clips.last() else {
                return Ok((reader, changed));
            };
            // Never the same page for ever.
            if last.position <= self.position {
                return Err(ProjectError::unexpected());
            }
            self.position = last.position;
            changed = true;
            for clip in clips {
                let known = Known {
                    reader: clip.reader,
                    facts: clip.facts.checked(),
                };
                self.known.insert(clip.hash, known);
            }
        }
    }

    /// What the camera wrote in a rush that is here, for its clip in Resolve.
    /// Reads the file itself only if the team does not know it and `may_read`.
    pub fn facts_of(
        &self,
        root: &Path,
        index: &Index,
        path: &str,
        may_read: bool,
    ) -> Option<ClipFacts> {
        if index.layout.class_of(path) != Class::Original || !is_movie(path) {
            return None;
        }
        let hash = index.here.get(path)?.version.hash;
        let known = self.known.get(&hash).map(|known| known.facts.clone());
        let facts = known.or_else(|| may_read.then(|| read(root, index, path)).flatten())?;
        (facts != ClipFacts::default()).then_some(facts)
    }

    /// The clips that are here with the content of the team, and that nobody
    /// read with a reader this good.
    fn unread<'a>(
        &'a self,
        index: &'a Index,
        reader: u32,
    ) -> impl Iterator<Item = (&'a str, Hash)> {
        let files = index.here.iter().filter_map(move |(path, here)| {
            let hash = here.version.hash;
            // Published a moment ago, it is not in the list yet.
            let team = index.team.get(path);
            let is_clip = team.is_none_or(|team| !team.retired && team.version.hash == hash)
                && index.layout.class_of(path) == Class::Original
                && is_movie(path);
            is_clip.then_some((path.as_str(), hash))
        });
        files.filter(move |(_, hash)| {
            self.known
                .get(hash)
                .is_none_or(|known| known.reader < reader.min(READER))
        })
    }
}

/// The document that the camera wrote beside a clip is on its way: the clip
/// says more once it is here.
fn waits(index: &Index, path: &str) -> bool {
    facts::documents(Path::new(path)).iter().any(|document| {
        let document = document.to_string_lossy().replace('\\', "/");
        let of_team = index.team.get(&document);
        of_team.is_some_and(|file| !file.retired) && !index.here.contains_key(&document)
    })
}

/// Reads a clip, unless it is not the file that was published.
fn read(root: &Path, index: &Index, path: &str) -> Option<ClipFacts> {
    let file = place(root, path).ok()?;
    let expected = index.here.get(path)?.stamp;
    let is_same = || Stamp::of(&file).is_ok_and(|stamp| stamp == expected);
    if !is_same() {
        return None;
    }
    let facts = facts::read(&file);
    is_same().then_some(facts)
}

/// Learns what the team knows, and tells it what the clips of this
/// workstation say.
pub(super) async fn share(
    socket: &Path,
    project: &Project,
    root: &Path,
    index: &Index,
) -> Result<()> {
    let mut clips = Clips::load(root, project);
    let (reader, mut changed) = clips.refresh(socket, project.id).await?;
    let start = Instant::now();
    let mut found = Vec::new();
    if project.archived_at.is_none() {
        for (path, hash) in clips.unread(index, reader) {
            if start.elapsed() >= BUDGET {
                break;
            }
            if waits(index, path) {
                continue;
            }
            if let Some(facts) = read(root, index, path) {
                found.push(ReadClip {
                    hash,
                    reader: READER,
                    facts,
                    position: 0,
                });
            }
        }
    }
    let count = found.len();
    while !found.is_empty() {
        let next: Vec<_> = found.iter().take(PAGE).cloned().collect();
        let (batch, _) = page(next);
        found.drain(..batch.len().max(1));
        let request = project::Request::ReadClips {
            project: project.id,
            clips: batch,
        };
        ask_server(socket, request).await?;
    }
    if count > 0 {
        tracing::info!("read what the camera wrote in {count} clips");
        changed |= clips.refresh(socket, project.id).await?.1;
    }
    if changed {
        clips.save(root)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use banc_proto::folders::Layout;

    use super::super::{Known as Here, Remote, Version};
    use super::*;

    const CLIP: &str = "01_RUSHES/D01/CAM_A/CARD_01/C0001.MP4";

    fn version(content: &[u8]) -> Version {
        Version {
            hash: Hash::of(content),
            revision: 1,
        }
    }

    fn index(here: &[(&str, &[u8])], team: &[(&str, &[u8])]) -> Index {
        let stamp = Stamp {
            size: 1,
            modified: None,
        };
        let here = here.iter().map(|(path, content)| {
            let version = version(content);
            ((*path).to_owned(), Here { version, stamp })
        });
        let team = team.iter().map(|(path, content)| {
            let remote = Remote {
                version: version(content),
                size: 1,
                retired: false,
            };
            ((*path).to_owned(), remote)
        });
        Index {
            here: here.collect(),
            team: team.collect(),
            layout: Layout::Numbered,
            ..Index::default()
        }
    }

    #[test]
    fn only_the_clips_that_nobody_read_are_read() {
        let files: &[(&str, &[u8])] = &[
            (CLIP, b"clip"),
            ("01_RUSHES/D01/CAM_A/CARD_01/C0001M01.XML", b"xml"),
            ("01_RUSHES/D01/CAM_A/CARD_01/Proxy/C0001.MP4", b"proxy"),
            ("03_AUDIO/theme.mov", b"no rush"),
        ];
        let index = index(files, files);
        let mut clips = Clips::default();
        let unread = |clips: &Clips, reader| {
            let found = clips.unread(&index, reader);
            found.map(|(path, _)| path.to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(unread(&clips, READER), [CLIP]);
        let known = |reader| Known {
            reader,
            facts: ClipFacts::default(),
        };
        clips.known.insert(Hash::of(b"clip"), known(READER));
        assert!(
            unread(&clips, READER).is_empty(),
            "read, and it says nothing"
        );
        clips.known.insert(Hash::of(b"clip"), known(READER - 1));
        assert_eq!(unread(&clips, READER), [CLIP]);
        // An older server cannot keep more: no reading for nothing at each
        // synchronization.
        assert!(unread(&clips, READER - 1).is_empty());
    }

    #[test]
    fn a_file_that_is_not_the_one_of_the_team_is_left_alone() {
        let clips = Clips::default();
        let just_published = index(&[(CLIP, b"clip")], &[]);
        assert_eq!(clips.unread(&just_published, READER).count(), 1);
        for index in [
            index(&[(CLIP, b"other")], &[(CLIP, b"clip")]),
            index(&[], &[(CLIP, b"clip")]),
        ] {
            assert_eq!(clips.unread(&index, READER).count(), 0);
        }
    }

    #[test]
    fn a_clip_waits_for_the_document_beside_it() {
        let xml = "01_RUSHES/D01/CAM_A/CARD_01/C0001M01.XML";
        let team: &[(&str, &[u8])] = &[(CLIP, b"clip"), (xml, b"xml")];
        assert!(waits(&index(&team[..1], team), CLIP));
        assert!(!waits(&index(team, team), CLIP));
        assert!(!waits(&index(&team[..1], &team[..1]), CLIP));
    }

    #[test]
    fn a_new_clip_of_resolve_gets_what_is_known_of_a_rush() {
        let proxy = "01_RUSHES/D01/CAM_A/CARD_01/Proxy/C0001.MP4";
        let silent = "01_RUSHES/D01/CAM_A/CARD_01/C0002.MP4";
        let files: &[(&str, &[u8])] = &[(CLIP, b"clip"), (proxy, b"clip"), (silent, b"silent")];
        let index = index(files, files);
        let facts = ClipFacts {
            iso: Some(800),
            ..ClipFacts::default()
        };
        let mut clips = Clips::default();
        for (content, facts) in [
            (&b"clip"[..], facts.clone()),
            (b"silent", ClipFacts::default()),
        ] {
            let reader = READER;
            clips
                .known
                .insert(Hash::of(content), Known { reader, facts });
        }
        let of = |path| clips.facts_of(Path::new("/nowhere"), &index, path, true);
        assert_eq!(of(CLIP), Some(facts));
        assert_eq!(of(silent), None);
        // Its clip gets an original later, and is compared then.
        assert_eq!(of(proxy), None);
        assert_eq!(of("01_RUSHES/D01/CAM_A/CARD_01/C0003.MP4"), None);
    }
}
