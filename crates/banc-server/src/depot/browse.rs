//! One folder of a depot, page by page: the folders inside with what they
//! hold, then the files.
//!
//! The paths of a project come in the order of an index, so a folder only
//! costs what is under it. One page is kept in memory, whatever the size.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use banc_proto::project::{valid_path, MAX_PATH};
use rusqlite::{params, Row};
use serde::{Deserialize, Serialize};

use super::rules::State;
use super::{ProjectName, View};
use crate::store::Result;

/// Lines sent at once.
pub const PAGE: usize = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Name,
    Size,
    Date,
}

/// What a person looks at.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Asked {
    /// `None`: every project, for a search or for what is absent.
    pub project: Option<i64>,
    /// Empty: the top of the project.
    pub folder: String,
    /// The versions of the project, instead of a folder.
    pub versions: bool,
    /// Part of a name or of a path, below this folder.
    pub search: String,
    /// Only what the depot does not have.
    pub absent: bool,
    pub sort: Sort,
    pub desc: bool,
    /// The `next` of the page before.
    pub after: Option<String>,
}

impl Asked {
    /// A path comes from the address of the page: it is checked like any
    /// other, although it only ever serves to compare.
    pub fn is_valid(&self) -> bool {
        (self.folder.is_empty() || valid_path(&self.folder))
            && self.search.len() <= MAX_PATH
            && (self.project.is_some() || (self.folder.is_empty() && !self.versions))
    }

    /// Every file below, in one list.
    fn is_flat(&self) -> bool {
        self.absent || !self.search.trim().is_empty() || self.project.is_none()
    }
}

/// What is in a folder, and below.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub files: u32,
    /// Of all the files, there or not.
    pub bytes: u64,
    pub absent: u32,
    pub unsure: u32,
    /// Of the last file that changed.
    pub changed_at: i64,
}

impl Totals {
    fn add(&mut self, found: &Found, counts: bool) {
        self.files += 1;
        self.bytes += found.size;
        self.changed_at = self.changed_at.max(found.at);
        match found.confirmed_at {
            None => self.absent += 1,
            Some(_) if !counts => self.unsure += 1,
            Some(_) => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    Folder {
        name: String,
        #[serde(flatten)]
        totals: Totals,
    },
    /// The versions of the project, together.
    Versions {
        #[serde(flatten)]
        totals: Totals,
    },
    File {
        project: i64,
        project_name: String,
        /// From the top of the project. `None`: a version of it.
        path: Option<String>,
        version: Option<u32>,
        size: u64,
        changed_at: i64,
        state: State,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page {
    pub project: Option<ProjectName>,
    /// With the first page only.
    pub totals: Option<Totals>,
    pub entries: Vec<Entry>,
    pub next: Option<String>,
}

/// The place of a line, which the next page starts after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Position {
    /// Folders, then the versions, then the files.
    rank: u8,
    /// The size or the date, 0 by name.
    value: i64,
    name: String,
    /// Two projects may have the same path.
    project: i64,
}

impl Position {
    fn compare(&self, other: &Self, desc: bool, sort: Sort) -> Ordering {
        let turn = |order: Ordering| if desc { order.reverse() } else { order };
        let name = self.name.cmp(&other.name);
        self.rank
            .cmp(&other.rank)
            .then_with(|| turn(self.value.cmp(&other.value)))
            .then_with(|| if sort == Sort::Name { turn(name) } else { name })
            .then_with(|| self.project.cmp(&other.project))
    }
}

/// A file or a version, as the database gives it.
struct Found {
    project: i64,
    path: Option<String>,
    key: String,
    version: Option<u32>,
    blob: i64,
    size: u64,
    at: i64,
    confirmed_at: Option<i64>,
}

impl Found {
    fn file(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            project: row.get(0)?,
            path: row.get(1)?,
            key: row.get(2)?,
            version: None,
            blob: row.get(3)?,
            size: row.get::<_, i64>(4)?.unsigned_abs(),
            at: row.get(5)?,
            confirmed_at: row.get(6)?,
        })
    }

    fn version(row: &Row<'_>) -> rusqlite::Result<Self> {
        let number: u32 = row.get(1)?;
        Ok(Self {
            project: row.get(0)?,
            path: None,
            key: format!("{number:010}"),
            version: Some(number),
            blob: row.get(2)?,
            size: row.get::<_, i64>(3)?.unsigned_abs(),
            at: row.get(4)?,
            confirmed_at: row.get(5)?,
        })
    }
}

/// The current files of a project whose key is between two others, in their
/// order. It follows the index of the paths.
pub(super) const FOLDER: &str = "
    SELECT f.project_id, f.path, f.path_key, f.blob_id, b.size, r.published_at,
           max(l.reported_at, coalesce(l.checked_at, 0))
    FROM project_files f JOIN blobs b ON b.id = f.blob_id
    JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
    LEFT JOIN blob_locations l ON l.blob_id = f.blob_id AND l.machine_id = ?1
    WHERE f.project_id = ?2 AND f.path_key > ?3 AND f.path_key < ?4
      AND f.retired_at IS NULL AND (?5 = '' OR instr(substr(f.path_key, ?6), ?5) > 0)
      AND (NOT ?7 OR l.blob_id IS NULL)
    ORDER BY f.path_key";
/// The same in every project, in no order.
const EVERYWHERE: &str = "
    SELECT f.project_id, f.path, f.path_key, f.blob_id, b.size, r.published_at,
           max(l.reported_at, coalesce(l.checked_at, 0))
    FROM project_files f JOIN blobs b ON b.id = f.blob_id
    JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
    LEFT JOIN blob_locations l ON l.blob_id = f.blob_id AND l.machine_id = ?1
    WHERE f.retired_at IS NULL AND (?2 = '' OR instr(f.path_key, ?2) > 0)
      AND (NOT ?3 OR l.blob_id IS NULL)";
const VERSIONS: &str = "
    SELECT v.project_id, v.number, v.blob_id, b.size, v.published_at,
           max(l.reported_at, coalesce(l.checked_at, 0))
    FROM project_versions v JOIN blobs b ON b.id = v.blob_id
    LEFT JOIN blob_locations l ON l.blob_id = v.blob_id AND l.machine_id = ?1
    WHERE (?2 IS NULL OR v.project_id = ?2) AND (NOT ?3 OR l.blob_id IS NULL)";

/// Something of a page, before what costs a query of its own.
enum Line {
    Folder(String, Totals),
    Versions(Totals),
    File(Found),
}

/// Keeps the first lines after a position.
struct Best {
    sort: Sort,
    desc: bool,
    after: Option<Position>,
    lines: Vec<(Position, Line)>,
    /// Nothing after this one can be in the page.
    limit: Option<Position>,
}

impl Best {
    fn wants(&self, position: &Position) -> bool {
        let compare = |other: &Position| position.compare(other, self.desc, self.sort);
        self.after
            .as_ref()
            .is_none_or(|after| compare(after).is_gt())
            && self
                .limit
                .as_ref()
                .is_none_or(|limit| compare(limit).is_lt())
    }

    fn value(&self, size: u64, at: i64) -> i64 {
        match self.sort {
            Sort::Name => 0,
            Sort::Size => i64::try_from(size).unwrap_or(i64::MAX),
            Sort::Date => at,
        }
    }

    fn offer(&mut self, position: Position, line: Line) {
        if self.wants(&position) {
            self.lines.push((position, line));
            if self.lines.len() >= 4 * PAGE {
                self.settle();
            }
        }
    }

    fn file(&mut self, found: Found) {
        let position = Position {
            rank: 2,
            value: self.value(found.size, found.at),
            name: found.key.clone(),
            project: found.project,
        };
        self.offer(position, Line::File(found));
    }

    fn folder(&mut self, rank: u8, key: String, totals: &Totals, line: Line) {
        let position = Position {
            rank,
            value: self.value(totals.bytes, totals.changed_at),
            name: key,
            project: 0,
        };
        self.offer(position, line);
    }

    /// One more than the page says that there is a next one.
    fn settle(&mut self) {
        let (desc, sort) = (self.desc, self.sort);
        self.lines
            .sort_by(|(a, _), (b, _)| a.compare(b, desc, sort));
        self.lines.truncate(PAGE + 1);
        if self.lines.len() > PAGE {
            self.limit = self.lines.last().map(|(position, _)| position.clone());
        }
    }
}

/// `None`: no such project.
pub fn look(view: &View<'_>, asked: &Asked) -> Result<Option<Page>> {
    let project = match asked.project {
        Some(id) => match view.project(id)? {
            Some(project) => Some(project),
            None => return Ok(None),
        },
        None => None,
    };
    let after = asked.after.as_deref();
    let mut best = Best {
        sort: asked.sort,
        desc: asked.desc,
        // Anything else starts from the beginning.
        after: after.and_then(|after| serde_json::from_str(after).ok()),
        lines: Vec::new(),
        limit: None,
    };
    let first = best.after.is_none();
    let mut totals = Totals::default();
    if !asked.versions {
        match asked.project {
            Some(id) => folder(view, id, asked, &mut best, &mut totals)?,
            None => everywhere(view, asked, &mut best, &mut totals)?,
        }
    }
    if asked.folder.is_empty() && asked.search.trim().is_empty() {
        versions(view, asked, &mut best, &mut totals)?;
    }

    best.settle();
    let more = best.lines.len() > PAGE;
    best.lines.truncate(PAGE);
    let next = best.lines.last().filter(|_| more);
    let next = next.and_then(|(position, _)| serde_json::to_string(position).ok());
    let mut names = BTreeMap::new();
    let mut entries = Vec::with_capacity(best.lines.len());
    for (_, line) in best.lines {
        entries.push(match line {
            Line::Folder(name, totals) => Entry::Folder { name, totals },
            Line::Versions(totals) => Entry::Versions { totals },
            Line::File(found) => Entry::File {
                project: found.project,
                project_name: match names.get(&found.project) {
                    Some(name) => String::clone(name),
                    None => {
                        let project = view.project(found.project)?;
                        let name = project.map(|project| project.name).unwrap_or_default();
                        names.entry(found.project).or_insert(name).clone()
                    }
                },
                state: view.state(found.blob, found.confirmed_at)?,
                path: found.path,
                version: found.version,
                size: found.size,
                changed_at: found.at,
            },
        });
    }
    Ok(Some(Page {
        project,
        totals: first.then_some(totals),
        entries,
        next,
    }))
}

fn folder(
    view: &View<'_>,
    project: i64,
    asked: &Asked,
    best: &mut Best,
    totals: &mut Totals,
) -> Result<()> {
    let flat = asked.is_flat();
    let key = asked.folder.to_lowercase();
    // `0` comes right after `/`: between the two is all that is in the folder.
    let (inside, end) = if key.is_empty() {
        (String::new(), "\u{10ffff}".to_owned())
    } else {
        (format!("{key}/"), format!("{key}0"))
    };
    // By name, the files of the next page follow those of the last one.
    let resumed = best
        .after
        .as_ref()
        .filter(|after| after.rank == 2 && asked.sort == Sort::Name && !asked.desc)
        .map(|after| after.name.clone());
    let from = resumed.clone().unwrap_or_else(|| inside.clone());
    // In characters, for the search: the key of the folder and its slash.
    let below = inside.chars().count() as i64 + 1;
    let search = asked.search.trim().to_lowercase();
    let mut query = view.db.prepare_cached(FOLDER)?;
    let rows = query.query_map(
        params![
            view.depot.id,
            project,
            from,
            end,
            search,
            below,
            asked.absent
        ],
        Found::file,
    )?;
    // Not in the order of the names: `a b/` comes before `a/`.
    let mut folders: BTreeMap<String, (String, Totals)> = BTreeMap::new();
    let mut files = 0;
    for found in rows {
        let found = found?;
        let counts = found.confirmed_at.is_some_and(|at| view.counts(at));
        totals.add(&found, counts);
        let rest = found.key.get(inside.len()..).unwrap_or_default();
        match rest.split_once('/').filter(|_| !flat) {
            Some((name, _)) => match folders.get_mut(name) {
                Some((_, totals)) => totals.add(&found, counts),
                None => {
                    let shown = shown_folder(&found, &asked.folder).to_owned();
                    let mut totals = Totals::default();
                    totals.add(&found, counts);
                    folders.insert(name.to_owned(), (shown, totals));
                }
            },
            None => {
                best.file(found);
                files += 1;
            }
        }
        if resumed.is_some() && files > PAGE {
            break;
        }
    }
    for (key, (name, totals)) in folders {
        let line = Line::Folder(name, totals.clone());
        best.folder(0, key, &totals, line);
    }
    Ok(())
}

/// The folder of a file right under another one, as people wrote it.
fn shown_folder<'a>(found: &'a Found, folder: &str) -> &'a str {
    let depth = if folder.is_empty() {
        0
    } else {
        folder.split('/').count()
    };
    let path = found.path.as_deref().unwrap_or_default();
    path.split('/').nth(depth).unwrap_or_default()
}

fn everywhere(view: &View<'_>, asked: &Asked, best: &mut Best, totals: &mut Totals) -> Result<()> {
    let search = asked.search.trim().to_lowercase();
    let mut query = view.db.prepare_cached(EVERYWHERE)?;
    let rows = query.query_map(params![view.depot.id, search, asked.absent], Found::file)?;
    for found in rows {
        let found = found?;
        totals.add(&found, found.confirmed_at.is_some_and(|at| view.counts(at)));
        best.file(found);
    }
    Ok(())
}

/// One line for all of them at the top of a project, or one each.
fn versions(view: &View<'_>, asked: &Asked, best: &mut Best, totals: &mut Totals) -> Result<()> {
    let mut query = view.db.prepare_cached(VERSIONS)?;
    let rows = query.query_map(
        params![view.depot.id, asked.project, asked.absent],
        Found::version,
    )?;
    let mut together = Totals::default();
    for found in rows {
        let found = found?;
        let counts = found.confirmed_at.is_some_and(|at| view.counts(at));
        totals.add(&found, counts);
        if asked.versions || asked.is_flat() {
            best.file(found);
        } else {
            together.add(&found, counts);
        }
    }
    if together.files > 0 {
        let line = Line::Versions(together.clone());
        best.folder(1, String::new(), &together, line);
    }
    Ok(())
}
