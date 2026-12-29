//! One file of a depot: what it is, how it stands there, and who else has it.

use banc_proto::machine::MachineRole;
use banc_proto::project::valid_path;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::rules::{State, Use};
use super::{ProjectName, View};
use crate::safety::rules::{counts, Copy, Standing};
use crate::safety::standing_of;
use crate::store::{parse, Result};

/// A path of the project, or the number of one of its versions.
#[derive(Debug, Clone, Deserialize)]
pub struct Asked {
    pub project: i64,
    pub path: Option<String>,
    pub version: Option<u32>,
}

impl Asked {
    pub fn is_valid(&self) -> bool {
        match (&self.path, self.version) {
            (Some(path), None) => valid_path(path),
            (None, version) => version.is_some(),
            (Some(_), Some(_)) => false,
        }
    }
}

/// A machine that says it has the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Holder {
    pub id: i64,
    pub name: String,
    pub role: MachineRole,
    pub connected: bool,
    pub last_seen_at: Option<i64>,
    /// Whether its copy counts today, as in [`crate::safety`].
    pub counts: bool,
}

impl Holder {
    fn copy(&self) -> Copy {
        Copy {
            machine: self.id,
            depot: self.role == MachineRole::Depot,
            counts: self.counts,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Detail {
    pub project: ProjectName,
    pub path: Option<String>,
    pub version: Option<u32>,
    /// Of a version.
    pub comment: Option<String>,
    #[serde(rename = "use")]
    pub used: Use,
    pub size: u64,
    pub changed_at: i64,
    /// Who published it. Empty: unknown.
    pub user: String,
    pub machine: String,
    /// The timeline an export was rendered from.
    pub timeline: Option<String>,
    pub retired: bool,
    pub state: State,
    /// How the file stands in the team, as on the first page. `None`: no
    /// project uses it now.
    pub standing: Option<Standing>,
    /// When the depot read it whole for the last time.
    pub checked_at: Option<i64>,
    /// The depot found its copy damaged, and still lacks a good one.
    pub damaged: bool,
    /// The other machines, and this depot first if it has it.
    pub holders: Vec<Holder>,
}

struct Row {
    blob: i64,
    detail: Detail,
}

/// `None`: no such file.
pub fn look(view: &View<'_>, asked: &Asked) -> Result<Option<Detail>> {
    let Some(project) = view.project(asked.project)? else {
        return Ok(None);
    };
    let found = match (&asked.path, asked.version) {
        (Some(path), _) => file(view, project, path)?,
        (None, Some(number)) => version(view, project, number)?,
        (None, None) => None,
    };
    let Some(Row { blob, mut detail }) = found else {
        return Ok(None);
    };
    let mut query = view.db.prepare(
        "SELECT machine_id, max(reported_at, coalesce(checked_at, 0)), checked_at
         FROM blob_locations WHERE blob_id = ?1 ORDER BY machine_id",
    )?;
    let mut rows = query.query([blob])?;
    let mut here = None;
    while let Some(row) = rows.next()? {
        let (id, confirmed): (i64, i64) = (row.get(0)?, row.get(1)?);
        if id == view.depot.id {
            here = Some(confirmed);
            detail.checked_at = row.get(2)?;
            let depot = Holder {
                id,
                name: view.depot.name.clone(),
                role: MachineRole::Depot,
                connected: view.depot.connected,
                last_seen_at: view.depot.last_seen_at,
                counts: view.counts(confirmed),
            };
            detail.holders.insert(0, depot);
        } else if let Some(member) = view.team.get(&id) {
            detail.holders.push(Holder {
                id,
                name: member.name.clone(),
                role: member.role,
                connected: member.connected,
                last_seen_at: member.witness.last_seen_at,
                counts: counts(&member.witness, confirmed, view.now, view.restored),
            });
        }
    }
    let copies: Vec<_> = detail.holders.iter().map(Holder::copy).collect();
    detail.standing = standing_of(view.db, blob, &copies)?;
    detail.state = view.state(blob, here)?;
    detail.damaged = here.is_none() && view.damaged.contains(&blob);
    Ok(Some(detail))
}

fn file(view: &View<'_>, project: ProjectName, path: &str) -> Result<Option<Row>> {
    let id = project.id;
    let sql = "SELECT f.blob_id, f.path, b.size, r.published_at, coalesce(m.user_name, ''),
                      coalesce(m.name, ''), r.timeline, f.retired_at IS NOT NULL, p.layout
               FROM project_files f JOIN projects p ON p.id = f.project_id
               JOIN blobs b ON b.id = f.blob_id
               JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
               LEFT JOIN machines m ON m.id = r.machine_id
               WHERE f.project_id = ?1 AND f.path_key = ?2";
    let row = view
        .db
        .query_row(sql, params![id, path.to_lowercase()], |row| {
            let path: String = row.get(1)?;
            Ok(Row {
                blob: row.get(0)?,
                detail: Detail {
                    used: Use::of(parse(row, 8)?, &path),
                    path: Some(path),
                    version: None,
                    comment: None,
                    size: row.get::<_, i64>(2)?.unsigned_abs(),
                    changed_at: row.get(3)?,
                    user: row.get(4)?,
                    machine: row.get(5)?,
                    timeline: row.get(6)?,
                    retired: row.get(7)?,
                    state: State::Missing,
                    standing: None,
                    checked_at: None,
                    damaged: false,
                    holders: Vec::new(),
                    project,
                },
            })
        });
    Ok(row.optional()?)
}

fn version(view: &View<'_>, project: ProjectName, number: u32) -> Result<Option<Row>> {
    let id = project.id;
    let sql = "SELECT v.blob_id, v.comment, b.size, v.published_at,
                      coalesce(m.user_name, ''), coalesce(m.name, '')
               FROM project_versions v JOIN blobs b ON b.id = v.blob_id
               LEFT JOIN machines m ON m.id = v.machine_id
               WHERE v.project_id = ?1 AND v.number = ?2";
    let row = view.db.query_row(sql, params![id, number], |row| {
        let comment: String = row.get(1)?;
        Ok(Row {
            blob: row.get(0)?,
            detail: Detail {
                used: Use::Version,
                path: None,
                version: Some(number),
                comment: Some(comment).filter(|comment| !comment.is_empty()),
                size: row.get::<_, i64>(2)?.unsigned_abs(),
                changed_at: row.get(3)?,
                user: row.get(4)?,
                machine: row.get(5)?,
                timeline: None,
                retired: false,
                state: State::Missing,
                standing: None,
                checked_at: None,
                damaged: false,
                holders: Vec::new(),
                project,
            },
        })
    });
    Ok(row.optional()?)
}
