//! What the cameras wrote in the clips, for the whole team. It belongs to a
//! content, whatever the projects and the names it has, and is deleted with
//! it. A workstation read it: it is data to check, and nothing here relies
//! on it.

use banc_proto::clip::{ClipFacts, ReadClip, READER};
use banc_proto::project::{Refusal, Reply};
use banc_proto::review::page;
use banc_proto::services::PAGE;
use rusqlite::{params, Connection, OptionalExtension};

use crate::projects::refused;
use crate::store::{parse, MachineRow, Result};

/// Read from the database at once. The frame holds fewer when they are long.
const ROWS: i64 = 256;

/// The facts of the current files of a project, after this position.
pub(crate) fn list(db: &Connection, project: i64, after: i64) -> Result<Reply> {
    let mut query = db.prepare_cached(
        "SELECT c.change, b.hash, c.reader, c.facts
         FROM clip_facts c JOIN blobs b ON b.id = c.blob_id
         WHERE c.change > ?1 AND EXISTS (
             SELECT 1 FROM project_files f WHERE f.blob_id = c.blob_id AND f.project_id = ?2)
         ORDER BY c.change LIMIT ?3",
    )?;
    let rows = query.query_map(params![after, project, ROWS], |row| {
        let facts: String = row.get(3)?;
        Ok(ReadClip {
            position: row.get(0)?,
            hash: parse(row, 1)?,
            reader: row.get(2)?,
            facts: serde_json::from_str::<ClipFacts>(&facts)
                .unwrap_or_default()
                .checked(),
        })
    })?;
    let (clips, _) = page(rows.collect::<rusqlite::Result<_>>()?);
    Ok(Reply::ClipFacts {
        clips,
        reader: READER,
        restored: crate::backup::restored(db)?,
    })
}

/// Keeps what a machine read. A content that it does not hold, or that the
/// project does not have, is left out, and so is what a better reader read
/// before.
pub(crate) fn note(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    clips: Vec<ReadClip>,
) -> Result<Reply> {
    if clips.len() > PAGE {
        return Ok(refused(Refusal::NotAllowed));
    }
    let tx = db.transaction()?;
    for clip in clips {
        let reader = clip.reader.min(READER);
        let known: Option<(i64, Option<u32>)> = tx
            .query_row(
                "SELECT b.id, c.reader FROM blobs b
                 JOIN blob_locations l ON l.blob_id = b.id AND l.machine_id = ?2
                 LEFT JOIN clip_facts c ON c.blob_id = b.id
                 WHERE b.hash = ?1 AND EXISTS (
                     SELECT 1 FROM project_files f WHERE f.blob_id = b.id AND f.project_id = ?3)",
                params![clip.hash.to_string(), machine.id, project],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((blob, before)) = known else {
            continue;
        };
        if before.is_some_and(|before| before >= reader) {
            continue;
        }
        tx.execute(
            "REPLACE INTO clip_facts (blob_id, reader, facts) VALUES (?1, ?2, ?3)",
            params![blob, reader, serde_json::to_string(&clip.facts.checked())?],
        )?;
    }
    tx.commit()?;
    Ok(Reply::Noted)
}

/// A project just received this content: the workstations that read the facts
/// of the project so far have not seen those.
pub(crate) fn renew(db: &Connection, blob: i64) -> Result<()> {
    db.execute(
        "REPLACE INTO clip_facts (blob_id, reader, facts)
         SELECT blob_id, reader, facts FROM clip_facts WHERE blob_id = ?1",
        [blob],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use banc_proto::hash::Hash;
    use banc_proto::project::Request;

    use super::*;
    use crate::projects::tests::{committed, Team};

    const PAUL: u8 = 1;
    const LEA: u8 = 2;
    const RUSH: &str = "Rushes/D01/CamA/A001.mov";

    fn read(content: &[u8], model: &str) -> ReadClip {
        ReadClip {
            hash: Hash::of(content),
            reader: READER,
            facts: ClipFacts {
                model: Some(model.to_owned()),
                ..ClipFacts::default()
            },
            position: 0,
        }
    }

    impl Team {
        fn note_clips(&mut self, machine: u8, clips: Vec<ReadClip>) -> Reply {
            let project = self.project;
            self.ask(machine, Request::ReadClips { project, clips })
        }

        fn facts(&mut self, project: i64, after: i64) -> Vec<ReadClip> {
            let Reply::ClipFacts { clips, reader, .. } =
                self.ask(LEA, Request::ClipFacts { project, after })
            else {
                panic!("facts expected");
            };
            assert_eq!(reader, READER);
            clips
        }

        fn models(&mut self) -> Vec<String> {
            let project = self.project;
            let clips = self.facts(project, 0).into_iter();
            clips.map(|clip| clip.facts.model.unwrap()).collect()
        }
    }

    #[test]
    fn the_machine_that_holds_a_clip_tells_the_team() {
        let mut team = Team::new();
        team.publish(PAUL, RUSH, b"rush", 0);
        // Léa does not have it, and nobody published the other one.
        assert_eq!(
            team.note_clips(LEA, vec![read(b"rush", "no")]),
            Reply::Noted
        );
        team.announce(PAUL, b"elsewhere");
        let clips = vec![read(b"rush", "FX6"), read(b"elsewhere", "no")];
        assert_eq!(team.note_clips(PAUL, clips), Reply::Noted);
        assert_eq!(team.models(), ["FX6"]);
        // Read once, they stay.
        team.note_clips(PAUL, vec![read(b"rush", "other")]);
        assert_eq!(team.models(), ["FX6"]);

        let too_many = (0..=PAGE).map(|_| read(b"rush", "x")).collect();
        let refused = refused(Refusal::NotAllowed);
        assert_eq!(team.note_clips(PAUL, too_many), refused);
    }

    #[test]
    fn a_better_reader_replaces_and_a_boast_does_not() {
        let mut team = Team::new();
        team.publish(PAUL, RUSH, b"rush", 0);
        let old = ReadClip {
            reader: 0,
            ..read(b"rush", "old")
        };
        team.note_clips(PAUL, vec![old]);
        let project = team.project;
        let seen = team.facts(project, 0)[0].position;
        // It says more than this server can keep: the next version of the
        // server has to be able to ask again.
        let boast = ReadClip {
            reader: u32::MAX,
            ..read(b"rush", "new")
        };
        team.note_clips(PAUL, vec![boast]);
        let after = team.facts(project, seen);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].reader, READER);
        assert_eq!(after[0].facts.model.as_deref(), Some("new"));
    }

    #[test]
    fn what_makes_no_sense_is_not_kept() {
        let mut team = Team::new();
        team.publish(PAUL, RUSH, b"rush", 0);
        let mut clip = read(b"rush", &"x".repeat(5_000));
        clip.facts.iso = Some(0);
        clip.facts.reel = Some("A001".to_owned());
        team.note_clips(PAUL, vec![clip]);
        let project = team.project;
        let kept = &team.facts(project, 0)[0].facts;
        assert_eq!(kept.iso, None);
        assert_eq!(kept.reel.as_deref(), Some("A001"));
        let longest = kept.model.as_ref().map_or(0, |text| text.chars().count());
        assert!(longest <= banc_proto::clip::MAX_TEXT);
    }

    #[test]
    fn a_clip_that_comes_into_another_project_brings_its_facts() {
        let mut team = Team::new();
        team.publish(PAUL, RUSH, b"rush", 0);
        team.publish(PAUL, "Rushes/D01/CamA/A002.mov", b"second", 0);
        team.note_clips(PAUL, vec![read(b"rush", "FX6"), read(b"second", "C70")]);
        let request = Request::Create {
            name: "Other".to_owned(),
            template: None,
            layout: Default::default(),
        };
        let first = team.project;
        let Reply::Created { project } = team.ask(PAUL, request) else {
            panic!("project expected");
        };
        assert!(team.facts(project.id, 0).is_empty());
        let seen = team.facts(first, 0).last().unwrap().position;
        team.project = project.id;
        assert_eq!(team.publish(PAUL, RUSH, b"rush", 0), committed(RUSH, 1));
        // Someone who had read everything still learns it.
        let clips = team.facts(project.id, seen);
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].facts.model.as_deref(), Some("FX6"));
    }

    #[test]
    fn long_facts_come_in_several_frames() {
        let mut team = Team::new();
        let long = "é".repeat(banc_proto::clip::MAX_TEXT);
        for batch in 0..4 {
            let mut clips = Vec::new();
            for number in 0..PAGE {
                let content = format!("{batch}/{number}");
                let path = format!("Rushes/D01/CamA/{batch}-{number}.mov");
                team.publish(PAUL, &path, content.as_bytes(), 0);
                let mut clip = read(content.as_bytes(), &long);
                clip.facts.lens = Some(long.clone());
                clip.facts.reel = Some(long.clone());
                clips.push(clip);
            }
            team.note_clips(PAUL, clips);
        }
        let project = team.project;
        let (mut after, mut found, mut pages) = (0, 0, 0);
        loop {
            let clips = team.facts(project, after);
            let Some(last) = clips.last() else { break };
            assert!(serde_json::to_vec(&clips).unwrap().len() < banc_proto::control::MAX_FRAME);
            after = last.position;
            found += clips.len();
            pages += 1;
        }
        assert_eq!(found, 4 * PAGE);
        assert!(pages > 1);
    }

    #[test]
    fn the_facts_go_with_the_content() {
        let mut team = Team::new();
        team.publish(PAUL, RUSH, b"rush", 0);
        team.note_clips(PAUL, vec![read(b"rush", "FX6")]);
        team.db
            .execute("DELETE FROM project_file_revisions", [])
            .unwrap();
        team.db.execute("DELETE FROM project_files", []).unwrap();
        team.db.execute("DELETE FROM blobs", []).unwrap();
        let left: i64 = team
            .db
            .query_row("SELECT count(*) FROM clip_facts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }
}
