//! What the team says of the clips of a project: the good takes and a few
//! words, from the shoot to the editing. The words of two people who wrote at
//! the same time both stay, and the server remembers what Banc itself put in
//! Resolve, so that nothing of a person is written over there.

use banc_proto::note::{ClipNote, InResolve, Placed, TeamNote};
use banc_proto::project::{valid_path, Refusal, Reply};
use banc_proto::proxies::key_of_clip;
use banc_proto::review::page;
use banc_proto::services::PAGE;
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::projects::{self, refused};
use crate::store::{MachineRow, Result};

/// Read from the database at once. The frame holds fewer when they are long.
const ROWS: i64 = 256;

const COLUMNS: &str =
    "change, path_key, good, text, revision, resolve_revision, resolve_flag, resolve_text";

fn note_row(row: &Row<'_>) -> rusqlite::Result<TeamNote> {
    Ok(TeamNote {
        position: row.get(0)?,
        clip: row.get(1)?,
        note: ClipNote {
            good: row.get(2)?,
            text: row.get(3)?,
        },
        revision: row.get(4)?,
        in_resolve: InResolve {
            revision: row.get(5)?,
            flag: row.get(6)?,
            text: row.get(7)?,
        },
    })
}

/// The notes of a project, after this position.
pub(crate) fn list(db: &Connection, project: i64, after: i64) -> Result<Reply> {
    let mut query = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM clip_notes WHERE project_id = ?1 AND change > ?2
         ORDER BY change LIMIT ?3"
    ))?;
    let rows = query.query_map(params![project, after, ROWS], note_row)?;
    let (notes, _) = page(rows.collect::<rusqlite::Result<_>>()?);
    Ok(Reply::ClipNotes {
        notes,
        restored: crate::backup::restored(db)?,
    })
}

pub(crate) fn write(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    path: &str,
    note: ClipNote,
    before: &ClipNote,
    now: i64,
) -> Result<Reply> {
    let Some(layout) = projects::layout(db, project)? else {
        return Ok(refused(Refusal::UnknownProject));
    };
    let Some(key) = valid_path(path)
        .then(|| key_of_clip(layout, path))
        .flatten()
    else {
        return Ok(refused(Refusal::BadName));
    };
    let mut note = note.checked();
    let tx = db.transaction()?;
    let known = tx
        .query_row(
            &format!(
                "SELECT {COLUMNS}, machine_id FROM clip_notes
                 WHERE project_id = ?1 AND path_key = ?2"
            ),
            params![project, key],
            |row| Ok((note_row(row)?, row.get::<_, Option<i64>>(8)?)),
        )
        .optional()?;
    let (known, author) = known.unzip();
    if let Some(known) = &known {
        // What this machine wrote itself is no news to it: only the answer
        // was lost.
        let is_seen = known.note.text == before.text || author.flatten() == Some(machine.id);
        if !is_seen {
            note = note.joined(&known.note.text);
        }
        if known.note == note {
            return Ok(Reply::Noted);
        }
    } else if note.is_empty() {
        return Ok(Reply::Noted);
    }
    let (revision, clip) =
        known.map_or_else(Default::default, |known| (known.revision, known.in_resolve));
    tx.execute(
        "REPLACE INTO clip_notes (project_id, path_key, good, text, revision, machine_id,
             noted_at, resolve_revision, resolve_flag, resolve_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            project,
            key,
            note.good,
            note.text,
            revision + 1,
            machine.id,
            now,
            clip.revision,
            clip.flag,
            clip.text,
        ],
    )?;
    tx.commit()?;
    Ok(Reply::Noted)
}

/// What a workstation did in Resolve. It says it for a note it saw: a newer
/// one still has to go there.
pub(crate) fn placed(db: &mut Connection, project: i64, notes: &[Placed]) -> Result<Reply> {
    if notes.len() > PAGE {
        return Ok(refused(Refusal::NotAllowed));
    }
    let tx = db.transaction()?;
    for one in notes {
        let clip = &one.in_resolve;
        tx.execute(
            "REPLACE INTO clip_notes (project_id, path_key, good, text, revision, machine_id,
                 noted_at, resolve_revision, resolve_flag, resolve_text)
             SELECT project_id, path_key, good, text, revision, machine_id, noted_at,
                 min(?3, revision), ?4, ?5
             FROM clip_notes
             WHERE project_id = ?1 AND path_key = ?2 AND resolve_revision <= ?3",
            params![
                project,
                one.clip,
                clip.revision,
                clip.flag,
                ClipNote {
                    good: false,
                    text: clip.text.clone()
                }
                .checked()
                .text,
            ],
        )?;
    }
    tx.commit()?;
    Ok(Reply::Noted)
}

/// The project has another project of Resolve: nothing of Banc is there.
pub(crate) fn clear(db: &Connection, project: i64) -> Result<()> {
    db.execute(
        "REPLACE INTO clip_notes (project_id, path_key, good, text, revision, machine_id, noted_at)
         SELECT project_id, path_key, good, text, revision, machine_id, noted_at
         FROM clip_notes WHERE project_id = ?1 AND resolve_revision > 0",
        [project],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use banc_proto::project::Request;

    use super::*;
    use crate::projects::tests::Team;

    const PAUL: u8 = 1;
    const LEA: u8 = 2;
    const RUSH: &str = "Rushes/D01/CamA/A001.mov";
    const PROXY: &str = "Rushes/D01/CamA/Proxy/a001.mp4";
    const KEY: &str = "rushes/d01/cama/a001";

    fn note(good: bool, text: &str) -> ClipNote {
        ClipNote {
            good,
            text: text.to_owned(),
        }
    }

    impl Team {
        fn write(&mut self, machine: u8, path: &str, now: ClipNote, before: &str) -> Reply {
            let project = self.project;
            let request = Request::NoteClip {
                project,
                path: path.to_owned(),
                note: now,
                before: note(false, before),
            };
            self.ask(machine, request)
        }

        fn notes(&mut self, after: i64) -> Vec<TeamNote> {
            let project = self.project;
            let Reply::ClipNotes { notes, .. } =
                self.ask(LEA, Request::ClipNotes { project, after })
            else {
                panic!("notes expected");
            };
            notes
        }

        fn place(&mut self, revision: u32, flag: bool, text: &str) {
            let project = self.project;
            let one = Placed {
                clip: KEY.to_owned(),
                in_resolve: InResolve {
                    revision,
                    flag,
                    text: text.to_owned(),
                },
            };
            let notes = vec![one];
            let done = self.ask(LEA, Request::NotesPlaced { project, notes });
            assert_eq!(done, Reply::Noted);
        }
    }

    #[test]
    fn a_note_comes_before_the_rush_and_goes_with_the_proxy() {
        let mut team = Team::new();
        team.write(PAUL, RUSH, note(true, " la\nbonne "), "");
        assert_eq!(team.notes(0)[0].note, note(true, "la bonne"));
        team.write(LEA, PROXY, note(true, "la bonne, vers la fin"), "la bonne");
        let all = team.notes(0);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].clip, KEY);
        assert_eq!(all[0].note.text, "la bonne, vers la fin");
        assert_eq!(all[0].revision, 2);
        assert_eq!(team.notes(all[0].position), []);

        for path in ["Audio/a.wav", "../a.mov", "Exports/a.mov"] {
            let refused = refused(Refusal::BadName);
            assert_eq!(team.write(PAUL, path, note(true, ""), ""), refused);
        }
        team.write(PAUL, "Rushes/b.mov", note(false, ""), "");
        assert_eq!(team.notes(0).len(), 1, "nothing was said of the other");
    }

    #[test]
    fn the_words_of_two_people_stay() {
        let mut team = Team::new();
        team.write(PAUL, RUSH, note(false, "flou au début"), "");
        // Léa had not seen them.
        team.write(LEA, RUSH, note(true, "la bonne"), "");
        assert_eq!(
            team.notes(0)[0].note,
            note(true, "flou au début / la bonne")
        );
        // The answer was lost: the same thing again changes nothing.
        let seen = team.notes(0)[0].position;
        team.write(PAUL, RUSH, note(true, "la bonne"), "");
        assert_eq!(team.notes(seen), []);
        // Someone who saw them may take them away.
        team.write(PAUL, RUSH, note(true, ""), "flou au début / la bonne");
        assert_eq!(team.notes(0)[0].note, note(true, ""));
        // Nor does one join what one wrote oneself.
        team.write(PAUL, RUSH, note(true, "un"), "");
        team.write(PAUL, RUSH, note(true, "deux"), "");
        assert_eq!(team.notes(0)[0].note.text, "deux");
    }

    #[test]
    fn what_banc_put_in_resolve_is_remembered() {
        let mut team = Team::new();
        team.write(PAUL, RUSH, note(true, "un"), "");
        let seen = team.notes(0)[0].position;
        team.place(1, true, "un");
        // The other workstations have to know that it is done.
        let told = team.notes(seen).remove(0);
        assert!(!told.is_new_in_resolve());
        team.write(PAUL, RUSH, note(false, "deux"), "un");
        let one = team.notes(0).remove(0);
        assert!(one.is_new_in_resolve());
        assert_eq!((one.in_resolve.flag, &*one.in_resolve.text), (true, "un"));
        // Neither a boast nor an old answer hides what is left to do.
        team.place(u32::MAX, false, "deux");
        assert_eq!(team.notes(0)[0].in_resolve.revision, 2);
        team.place(1, true, "un");
        assert_eq!(team.notes(0)[0].in_resolve.text, "deux");

        // Another project of Resolve has none of it.
        clear(&team.db, team.project).unwrap();
        let one = team.notes(0).remove(0);
        assert_eq!(one.in_resolve, InResolve::default());
        assert!(one.is_new_in_resolve());
    }

    #[test]
    fn a_camera_assistant_writes_and_leaves_resolve_to_the_editors() {
        let mut team = Team::new();
        let camera = "UPDATE machines SET person_role = 'camera' WHERE id = 1";
        team.db.execute(camera, []).unwrap();
        assert_eq!(team.write(PAUL, RUSH, note(true, ""), ""), Reply::Noted);
        let project = team.project;
        let request = Request::NotesPlaced {
            project,
            notes: Vec::new(),
        };
        assert_eq!(team.ask(PAUL, request), refused(Refusal::NotAllowed));
    }
}
