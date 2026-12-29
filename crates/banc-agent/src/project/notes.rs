//! What the team says of the clips of a project, on this workstation: what
//! the server has, kept in `.banc/notes.json`, and what was written here and
//! did not leave yet, one file per clip in `.banc/notes/`.
//!
//! On a shoot the network comes and goes: a note is on the disk before it is
//! sent, and leaves with the next synchronization at the latest. Nothing here
//! can make one fail.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context;
use banc_blobs::Hash;
use banc_proto::note::{ClipNote, InResolve, TeamNote};
use banc_proto::project::{self, Project, Refusal, Reply, LOCAL_DIR, NOTES, NOTES_TO_SEND};
use banc_proto::proxies::key_of_clip;
use serde::{Deserialize, Serialize};

use super::{ask_server, ProjectError, Result};

/// A note written here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Written {
    /// Of the clip, as the person saw it.
    path: String,
    note: ClipNote,
    /// What the team said then.
    before: ClipNote,
}

/// Lost, it is read again from the server.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Notes {
    uid: String,
    restored: i64,
    position: i64,
    team: BTreeMap<String, TeamNote>,
    /// By clip, like the others.
    #[serde(skip)]
    written: BTreeMap<String, Written>,
}

/// A note to put on the clip in Resolve. `clip` is the key of its place, for
/// the rush and for its proxies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToPlace {
    pub clip: String,
    pub revision: u32,
    pub note: ClipNote,
    /// What Banc put there before.
    pub ours: InResolve,
}

fn file_of(root: &Path, clip: &str) -> PathBuf {
    // A path does not fit in a name.
    let name = Hash::of(clip.as_bytes()).to_string();
    let folder = root.join(LOCAL_DIR).join(NOTES_TO_SEND);
    folder.join(format!("{name}.json"))
}

fn put(path: &Path, json: &[u8]) -> Result<()> {
    let temporary = path.with_extension("tmp");
    let done = fs::write(&temporary, json).and_then(|()| fs::rename(&temporary, path));
    Ok(done.context("writing the notes of the clips")?)
}

impl Notes {
    pub fn load(root: &Path, project: &Project) -> Self {
        let folder = root.join(LOCAL_DIR);
        let read = fs::read(folder.join(NOTES)).ok();
        let mut notes = read
            .and_then(|json| serde_json::from_slice::<Self>(&json).ok())
            .filter(|notes| notes.uid == project.uid)
            .unwrap_or_else(|| Self {
                uid: project.uid.clone(),
                ..Self::default()
            });
        let files = fs::read_dir(folder.join(NOTES_TO_SEND)).into_iter();
        let files = files.flatten().flatten().map(|file| file.path());
        for file in files.filter(|file| file.extension().is_some_and(|end| end == "json")) {
            let read = fs::read(&file).ok();
            let read = read.and_then(|json| serde_json::from_slice::<Written>(&json).ok());
            if let Some(written) = read {
                if let Some(clip) = key_of_clip(project.layout, &written.path) {
                    notes.written.insert(clip, written);
                }
            }
        }
        notes
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let json = serde_json::to_vec(self).context("writing the notes of the clips")?;
        put(&root.join(LOCAL_DIR).join(NOTES), &json)
    }

    /// What was said of a clip, here or elsewhere. `None` when nobody ever did.
    pub fn of(&self, clip: &str) -> Option<&ClipNote> {
        let written = self.written.get(clip).map(|written| &written.note);
        written.or_else(|| self.team.get(clip).map(|one| &one.note))
    }

    /// What the team said since. `true` when something changed.
    pub async fn refresh(&mut self, socket: &Path, project: i64) -> Result<bool> {
        let mut changed = false;
        loop {
            let request = project::Request::ClipNotes {
                project,
                after: self.position,
            };
            let Reply::ClipNotes { notes, restored } = ask_server(socket, request).await? else {
                return Err(ProjectError::unexpected());
            };
            if restored != self.restored {
                (self.restored, self.position) = (restored, 0);
                self.team.clear();
                changed = true;
                continue;
            }
            let Some(last) = notes.last() else {
                return Ok(changed);
            };
            // Never the same page for ever.
            if last.position <= self.position {
                return Err(ProjectError::unexpected());
            }
            self.position = last.position;
            changed = true;
            let notes = notes.into_iter().map(|one| (one.clip.clone(), one));
            self.team.extend(notes);
        }
    }

    /// Sends what was written here. What cannot go stays for the next time.
    async fn send(&mut self, socket: &Path, project: i64, root: &Path) -> Result<()> {
        for (clip, written) in self.written.clone() {
            match ask_server(socket, order(project, &written)).await {
                Ok(_) => {}
                // It never will: the rest has to go all the same.
                Err(error) if error.code == code(Refusal::BadName) => {
                    tracing::warn!("a note was refused by the server: {error}");
                }
                Err(error) => return Err(error),
            }
            let file = file_of(root, &clip);
            let read = fs::read(&file).ok();
            let now = read.and_then(|json| serde_json::from_slice::<Written>(&json).ok());
            // Otherwise the person wrote again meanwhile.
            if now.as_ref() == Some(&written) {
                fs::remove_file(&file).context("forgetting a note that was sent")?;
                self.written.remove(&clip);
            }
        }
        Ok(())
    }

    pub fn to_place(&self) -> Vec<ToPlace> {
        let new = self.team.values().filter(|one| one.is_new_in_resolve());
        new.map(|one| ToPlace {
            clip: one.clip.clone(),
            revision: one.revision,
            note: one.note.clone(),
            ours: one.in_resolve.clone(),
        })
        .collect()
    }
}

fn code(refusal: Refusal) -> String {
    ProjectError::refused(refusal).code
}

fn order(project: i64, written: &Written) -> project::Request {
    project::Request::NoteClip {
        project,
        path: written.path.clone(),
        note: written.note.clone(),
        before: written.before.clone(),
    }
}

/// Sends the notes of this workstation, and learns those of the team.
pub(super) async fn share(socket: &Path, project: &Project, root: &Path) -> Result<()> {
    let mut notes = Notes::load(root, project);
    let sent = notes.send(socket, project.id, root).await;
    if notes.refresh(socket, project.id).await? {
        notes.save(root)?;
    }
    sent
}

/// What a person says of a clip. `true` once the server has it: otherwise the
/// next synchronization sends it.
pub async fn write(
    socket: &Path,
    volume: &Path,
    project: &Project,
    path: String,
    note: ClipNote,
) -> Result<bool> {
    let Some(clip) = key_of_clip(project.layout, &path) else {
        return Err(ProjectError::refused(Refusal::BadName));
    };
    let root = volume.join(&project.name);
    let mut notes = Notes::load(&root, project);
    let known = notes.written.get(&clip).map(|one| one.before.clone());
    let known = known.or_else(|| notes.team.get(&clip).map(|one| one.note.clone()));
    let written = Written {
        path,
        note: note.checked(),
        before: known.unwrap_or_default(),
    };
    if !root.join(LOCAL_DIR).is_dir() {
        // Nothing of the project is here: the server only.
        notes.refresh(socket, project.id).await?;
        let known = notes.team.get(&clip).map(|one| one.note.clone());
        let before = known.unwrap_or_default();
        let written = Written { before, ..written };
        ask_server(socket, order(project.id, &written)).await?;
        return Ok(true);
    }
    let file = file_of(&root, &clip);
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).context("writing the notes of the clips")?;
    }
    let json = serde_json::to_vec(&written).context("writing the notes of the clips")?;
    put(&file, &json)?;
    if let Err(error) = share(socket, project, &root).await {
        tracing::debug!("the notes of the clips wait: {error}");
    }
    Ok(!file.exists())
}
