//! What takes the space of a depot, and what it still lacks.
//!
//! Every content is looked at once, in the order of the contents, with the
//! places that use it and the copy of the depot side by side. Nothing is
//! sorted, for the reason that [`crate::safety`] gives.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Row;
use serde::Serialize;

use super::rules::{self, State, Use};
use super::View;
use crate::store::{parse, Result};

/// The places that use a content. A revision says nothing of its path: it only
/// counts for a content that no current file has.
pub(super) const USED: &str = "
    SELECT blob_id, project_id, path, retired_at IS NULL, 0,
           (SELECT layout FROM projects WHERE id = project_id)
    FROM project_files INDEXED BY project_files_blob
    UNION ALL
    SELECT blob_id, (SELECT project_id FROM project_files WHERE id = file_id), NULL, 0, 0,
           'classic'
    FROM project_file_revisions INDEXED BY project_file_revisions_blob
    UNION ALL
    SELECT blob_id, project_id, NULL, 1, 1, 'classic'
    FROM project_versions INDEXED BY project_versions_blob
    ORDER BY blob_id";
/// Every content, and when this depot last spoke of its copy.
pub(super) const HELD: &str = "
    SELECT b.id, b.size, max(l.reported_at, coalesce(l.checked_at, 0)), l.checked_at
    FROM blobs b LEFT JOIN blob_locations l ON l.blob_id = b.id AND l.machine_id = ?1
    ORDER BY b.id";

/// The files that this depot should have, and where they stand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Expected {
    pub files: u32,
    pub coming: u32,
    pub waiting: u32,
    pub damaged: u32,
    pub missing: u32,
    pub unsure: u32,
    /// Of those that are not there.
    pub absent_bytes: u64,
}

impl Expected {
    fn add(&mut self, state: State, size: u64) {
        self.files += 1;
        let count = match state {
            State::Held => return,
            State::Unsure => {
                self.unsure += 1;
                return;
            }
            State::Coming => &mut self.coming,
            State::Waiting => &mut self.waiting,
            State::Damaged => &mut self.damaged,
            State::Missing => &mut self.missing,
        };
        *count += 1;
        self.absent_bytes += size;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub archived: bool,
    #[serde(flatten)]
    pub expected: Expected,
    /// What the depot holds for this project alone.
    pub bytes: BTreeMap<Use, u64>,
}

/// The monthly check of this depot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Checks {
    pub files: u32,
    /// Not read again since they arrived, before Banc kept that date.
    pub never: u32,
    pub oldest: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Space {
    /// By name.
    pub projects: Vec<Project>,
    pub expected: Expected,
    /// Contents that several projects use, counted once and only here.
    pub shared: u64,
    /// Contents that no project uses.
    pub unused: u64,
    /// The backups of the server.
    pub backups: u64,
    /// The rest of the disk, if it can be told.
    pub elsewhere: Option<u64>,
    pub checks: Checks,
}

struct Place {
    blob: i64,
    project: i64,
    used: Use,
    current: bool,
}

impl Place {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let current = row.get(3)?;
        let path: Option<String> = row.get(2)?;
        Ok(Self {
            blob: row.get(0)?,
            project: row.get(1)?,
            used: match path {
                _ if row.get(4)? => Use::Version,
                Some(path) if current => Use::of(parse(row, 5)?, &path),
                _ => Use::Past,
            },
            current,
        })
    }
}

pub fn look(view: &View<'_>) -> Result<Space> {
    let db = view.db;
    let mut projects: HashMap<i64, Project> = db
        .prepare(
            "SELECT id, coalesce(title, name), archived_at IS NOT NULL FROM projects
             WHERE erased_at IS NULL",
        )?
        .query_map([], |row| {
            let project = Project {
                id: row.get(0)?,
                name: row.get(1)?,
                archived: row.get(2)?,
                expected: Expected::default(),
                bytes: BTreeMap::new(),
            };
            Ok((project.id, project))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut expected = Expected::default();
    let mut checks = Checks::default();
    let (mut known, mut shared, mut unused) = (0_u64, 0, 0);

    let mut used = db.prepare(USED)?;
    let mut places = used.query_map([], Place::read)?.peekable();
    let mut held = db.prepare(HELD)?;
    let mut contents = held.query([view.depot.id])?;
    while let Some(row) = contents.next()? {
        let blob: i64 = row.get(0)?;
        let size = row.get::<_, i64>(1)?.unsigned_abs();
        let confirmed: Option<i64> = row.get(2)?;
        let mut state = None;
        // The project, and what matters most there. `Err`: several projects.
        let mut owner: Option<std::result::Result<(i64, Use), ()>> = None;
        while let Some(place) =
            places.next_if(|place| place.as_ref().map_or(true, |place| place.blob <= blob))
        {
            let place = place?;
            owner = Some(match owner {
                None => Ok((place.project, place.used)),
                Some(Ok((project, before))) if project == place.project => {
                    Ok((project, before.min(place.used)))
                }
                Some(_) => Err(()),
            });
            if place.current {
                let state = match state {
                    Some(state) => state,
                    None => *state.insert(view.state(blob, confirmed)?),
                };
                expected.add(state, size);
                if let Some(project) = projects.get_mut(&place.project) {
                    project.expected.add(state, size);
                }
            }
        }
        if confirmed.is_none() {
            continue;
        }
        known += size;
        checks.files += 1;
        match row.get::<_, Option<i64>>(3)? {
            Some(at) => checks.oldest = Some(checks.oldest.map_or(at, |oldest| oldest.min(at))),
            None => checks.never += 1,
        }
        match owner {
            None => unused += size,
            Some(Err(())) => shared += size,
            Some(Ok((project, used))) => match projects.get_mut(&project) {
                Some(project) => *project.bytes.entry(used).or_default() += size,
                None => unused += size,
            },
        }
    }

    let backups = db
        .query_row(
            "SELECT coalesce(sum(b.size), 0) FROM backup_copies c JOIN backups b
             ON b.id = c.backup_id WHERE c.machine_id = ?1",
            [view.depot.id],
            |row| row.get::<_, i64>(0),
        )?
        .unsigned_abs();
    let mut projects: Vec<Project> = projects.into_values().collect();
    projects.sort_by_cached_key(|project| (project.name.to_lowercase(), project.id));
    Ok(Space {
        projects,
        expected,
        shared,
        unused,
        backups,
        elsewhere: rules::elsewhere(view.depot.storage, known + backups),
        checks,
    })
}
