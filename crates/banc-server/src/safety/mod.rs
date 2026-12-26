//! "Can I lose something today?": how many machines hold each file of the
//! projects, and which files are in one place only.
//!
//! Only what the server was told ([`rules`]). A file that was added or
//! changed on a workstation and is not published yet is unknown here. The
//! cache of the VPS is never a copy.
//!
//! What counts is what the projects use now: their current files and their
//! versions. Retired files and replaced revisions are left out. The same
//! content at two places is one content, and as important as the more
//! important of the two.
//!
//! Everything is read once, in the order of the contents, without keeping
//! more than a page of them in memory.

use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use banc_proto::folders::Layout;
use banc_proto::machine::{Inventory, Storage};
use rusqlite::{Connection, Row};
use serde::{Deserialize, Serialize};

use crate::api::{blocking, AdminSession, AppResult};
use crate::state::AppState;
use crate::store::{parse, Result};
use crate::traffic;
use rules::{Copy, Kind, Standing, Witness};

pub mod rules;

#[cfg(test)]
mod tests;

/// Files listed at once.
const PAGE: usize = 50;
/// Machines named for a file.
const NAMED: usize = 4;

/// Where the contents are used, and who said it holds them. [`look`] walks both
/// at once, so both must come in the order of the contents: the `ORDER BY`
/// belongs to the whole query, since SQLite drops one inside a subquery. Each
/// follows an index and sorts nothing. A sort of this size would need a
/// temporary file, and the server's container has no folder for one.
const USED: &str = "
    SELECT blob_id, project_id, path, NULL,
           (SELECT size FROM blobs WHERE id = blob_id),
           (SELECT layout FROM projects WHERE id = project_id),
           (SELECT offloaded_at IS NOT NULL FROM blobs WHERE id = blob_id)
    FROM project_files INDEXED BY project_files_blob
    WHERE retired_at IS NULL
    UNION ALL
    SELECT blob_id, project_id, NULL, number,
           (SELECT size FROM blobs WHERE id = blob_id), 'classic', 0
    FROM project_versions INDEXED BY project_versions_blob
    ORDER BY blob_id";
const HELD: &str = "
    SELECT blob_id, machine_id, max(reported_at, coalesce(checked_at, 0))
    FROM blob_locations ORDER BY blob_id";

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/v1/admin/safety", get(safety))
        .route("/api/v1/admin/traffic", get(months))
}

/// How the contents stand, in a project or in the team.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub files: u32,
    pub originals: u32,
    /// By number of copies that count today: none, one, two, three or more.
    pub copies: [u32; 4],
    /// Held by one machine, when it takes more.
    pub alone: u32,
    /// Of these, the rushes.
    pub alone_originals: u32,
    /// Rushes that only a depot has, on purpose. Not in `alone`.
    pub offloaded: u32,
    pub unsure: u32,
    pub damaged: u32,
    pub missing: u32,
}

impl Counts {
    fn add(&mut self, kind: Kind, standing: Standing, counted: usize) {
        let original = u32::from(kind == Kind::Original);
        self.files += 1;
        self.originals += original;
        self.copies[counted.min(3)] += 1;
        match standing {
            Standing::Safe => {}
            Standing::Offloaded => self.offloaded += 1,
            Standing::Unsure => self.unsure += 1,
            Standing::Alone => {
                self.alone += 1;
                self.alone_originals += original;
            }
            Standing::Damaged => self.damaged += 1,
            Standing::Missing => self.missing += 1,
        }
    }

    /// The most worrying first.
    fn weight(&self) -> (u32, u32, u32, u32) {
        let lost = self.missing + self.damaged;
        (lost, self.alone_originals, self.alone, self.unsure)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub id: i64,
    pub name: String,
    #[serde(flatten)]
    pub counts: Counts,
}

/// The place of a file in the list: the worst first, then the largest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    rank: u8,
    size: std::cmp::Reverse<u64>,
    blob: i64,
}

impl std::fmt::Display for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}-{}", self.rank, self.size.0, self.blob)
    }
}

impl std::str::FromStr for Position {
    type Err = ();

    fn from_str(text: &str) -> std::result::Result<Self, ()> {
        let mut parts = text.splitn(3, '-');
        let mut next = || parts.next().ok_or(());
        Ok(Self {
            rank: next()?.parse().map_err(|_| ())?,
            size: std::cmp::Reverse(next()?.parse().map_err(|_| ())?),
            blob: next()?.parse().map_err(|_| ())?,
        })
    }
}

/// A file that is not safe, or that only a depot has on purpose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Exposed {
    #[serde(skip)]
    position: Position,
    pub standing: Standing,
    pub original: bool,
    pub project: i64,
    /// One of its places. `None`: a version of the project.
    pub path: Option<String>,
    pub version: Option<u32>,
    pub size: u64,
    /// Who says it has it, by number, a few at most.
    pub machines: Vec<i64>,
}

impl PartialOrd for Exposed {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Exposed {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.position.cmp(&other.position)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub id: i64,
    /// Not heard for too long: its copies do not count.
    pub silent: bool,
    pub storage: Option<Storage>,
    pub low: bool,
    /// Files that would go with it.
    pub alone: u32,
    /// The rushes that would go too, and are only there on purpose.
    pub offloaded: u32,
}

#[derive(Debug, Serialize)]
pub struct Safety {
    /// Each content once, even in two projects.
    pub total: Counts,
    /// The most worrying first.
    pub projects: Vec<Project>,
    pub files: Vec<Exposed>,
    /// Asks for the next files.
    pub next: Option<String>,
    pub machines: Vec<Machine>,
}

struct Known {
    witness: Witness,
    alone: u32,
    offloaded: u32,
}

/// The machines of the team. A revoked one holds nothing for it any more.
pub(crate) fn witnesses(db: &Connection) -> Result<HashMap<i64, Witness>> {
    let mut query = db.prepare(
        "SELECT id, role = 'depot', last_seen_at, last_report FROM machines
         WHERE revoked_at IS NULL",
    )?;
    let rows = query.query_map([], |row| {
        let report: Option<String> = row.get(3)?;
        let inventory: Option<Inventory> =
            report.and_then(|report| serde_json::from_str(&report).ok());
        let witness = Witness {
            depot: row.get(1)?,
            last_seen_at: row.get(2)?,
            storage: inventory.and_then(|inventory| inventory.storage),
        };
        Ok((row.get(0)?, witness))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Where a content is used.
struct Place {
    blob: i64,
    size: u64,
    project: i64,
    path: Option<String>,
    version: Option<u32>,
    layout: Layout,
    /// Of the content. Always `false` for a version, which is never a rush.
    offloaded: bool,
}

impl Place {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            blob: row.get(0)?,
            project: row.get(1)?,
            path: row.get(2)?,
            version: row.get(3)?,
            size: row.get::<_, i64>(4)?.unsigned_abs(),
            layout: parse(row, 5)?,
            offloaded: row.get(6)?,
        })
    }

    fn kind(&self) -> Kind {
        let path = self.path.as_deref();
        path.map_or(Kind::Work, |path| Kind::of(self.layout, path))
    }
}

/// How one content stands, as [`look`] would say. `None`: no project uses it
/// now.
pub(crate) fn standing_of(db: &Connection, blob: i64, copies: &[Copy]) -> Result<Option<Standing>> {
    let version: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM project_versions WHERE blob_id = ?1)",
        [blob],
        |row| row.get(0),
    )?;
    let mut query = db.prepare(
        "SELECT f.path, p.layout FROM project_files f JOIN projects p ON p.id = f.project_id
         WHERE f.blob_id = ?1 AND f.retired_at IS NULL",
    )?;
    let mut kind = version.then_some(Kind::Work);
    let mut paths = query.query([blob])?;
    while let Some(row) = paths.next()? {
        kind = kind.max(Some(Kind::of(parse(row, 1)?, &row.get::<_, String>(0)?)));
    }
    let Some(kind) = kind else {
        return Ok(None);
    };
    let (damaged, offloaded) = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM damaged_copies d JOIN machines m ON m.id = d.machine_id
                        WHERE d.blob_id = b.id AND m.revoked_at IS NULL),
                b.offloaded_at IS NOT NULL
         FROM blobs b WHERE b.id = ?1",
        [blob],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(Some(rules::standing(kind, copies, damaged, offloaded)))
}

/// Reads everything. `after`: the last file of the previous page.
pub fn look(db: &Connection, now: i64, after: Option<Position>) -> Result<Safety> {
    // Both lists as they are at the same moment.
    let db = db.unchecked_transaction()?;
    let restored = crate::backup::restored(&db)?;
    let mut team: HashMap<i64, Known> = witnesses(&db)?
        .into_iter()
        .map(|(id, witness)| {
            let known = Known {
                witness,
                alone: 0,
                offloaded: 0,
            };
            (id, known)
        })
        .collect();
    let damaged: HashSet<i64> = db
        .prepare("SELECT blob_id, machine_id FROM damaged_copies")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .filter(|row| !matches!(row, Ok((_, machine)) if !team.contains_key(machine)))
        .map(|row| row.map(|(blob, _)| blob))
        .collect::<rusqlite::Result<_>>()?;
    let mut projects: HashMap<i64, Project> = db
        .prepare("SELECT id, coalesce(title, name) FROM projects")?
        .query_map([], |row| {
            let project = Project {
                id: row.get(0)?,
                name: row.get(1)?,
                counts: Counts::default(),
            };
            Ok((project.id, project))
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut used = db.prepare(USED)?;
    let mut places = used.query_map([], Place::read)?.peekable();
    let mut held = db.prepare(HELD)?;
    let mut locations = held.query([])?;
    let mut location = locations.next()?;

    let mut total = Counts::default();
    // The least worrying on top, the first to leave.
    let mut worst: BinaryHeap<Exposed> = BinaryHeap::with_capacity(PAGE + 2);
    let (mut copies, mut seen_in) = (Vec::new(), Vec::new());
    while let Some(place) = places.next() {
        let mut place = place?;
        let mut kind = place.kind();
        seen_in.clear();
        seen_in.push(place.project);
        while let Some(other) = places.next_if(|other| {
            other
                .as_ref()
                .map_or(true, |other| other.blob == place.blob)
        }) {
            let other = other?;
            if !seen_in.contains(&other.project) {
                seen_in.push(other.project);
            }
            // The list shows the place that makes it matter.
            if other.kind() > kind {
                kind = other.kind();
                place = other;
            }
        }
        copies.clear();
        while let Some(row) = location {
            let blob: i64 = row.get(0)?;
            if blob > place.blob {
                break;
            }
            if blob == place.blob {
                let machine = row.get(1)?;
                if let Some(Known { witness, .. }) = team.get(&machine) {
                    copies.push(Copy {
                        machine,
                        depot: witness.depot,
                        counts: rules::counts(witness, row.get(2)?, now, restored),
                    });
                }
            }
            location = locations.next()?;
        }

        let standing = {
            let damaged = damaged.contains(&place.blob);
            rules::standing(kind, &copies, damaged, place.offloaded)
        };
        let counted = copies.iter().filter(|copy| copy.counts).count();
        total.add(kind, standing, counted);
        for project in &seen_in {
            if let Some(project) = projects.get_mut(project) {
                project.counts.add(kind, standing, counted);
            }
        }
        if let Some(known) = copies.first().and_then(|copy| team.get_mut(&copy.machine)) {
            match standing {
                Standing::Alone => known.alone += 1,
                Standing::Offloaded => known.offloaded += 1,
                _ => {}
            }
        }
        let Some(rank) = rules::rank(kind, standing) else {
            continue;
        };
        let position = Position {
            rank,
            size: std::cmp::Reverse(place.size),
            blob: place.blob,
        };
        let shown = after.is_none_or(|after| position > after)
            // One more than the page says that there is a next one.
            && (worst.len() <= PAGE || worst.peek().is_some_and(|best| position < best.position));
        if shown {
            worst.push(Exposed {
                position,
                standing,
                original: kind == Kind::Original,
                project: place.project,
                path: place.path,
                version: place.version,
                size: place.size,
                machines: copies.iter().take(NAMED).map(|copy| copy.machine).collect(),
            });
            if worst.len() > PAGE + 1 {
                worst.pop();
            }
        }
    }

    let mut files = worst.into_sorted_vec();
    let more = files.len() > PAGE;
    files.truncate(PAGE);
    let mut projects: Vec<Project> = projects.into_values().collect();
    projects.sort_by(|a, b| {
        let weight = |project: &Project| std::cmp::Reverse(project.counts.weight());
        (weight(a), &a.name, a.id).cmp(&(weight(b), &b.name, b.id))
    });
    let mut machines: Vec<Machine> = team
        .into_iter()
        .map(|(id, known)| Machine {
            id,
            silent: rules::is_silent(&known.witness, now, restored),
            storage: known.witness.storage,
            low: known.witness.storage.is_some_and(|one| one.is_low()),
            alone: known.alone,
            offloaded: known.offloaded,
        })
        .collect();
    machines.sort_by_key(|machine| machine.id);
    Ok(Safety {
        total,
        projects,
        next: files
            .last()
            .filter(|_| more)
            .map(|file| file.position.to_string()),
        files,
        machines,
    })
}

#[derive(Deserialize)]
struct Page {
    after: Option<String>,
}

async fn safety(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Query(page): Query<Page>,
) -> AppResult<Json<Safety>> {
    // Anything else starts from the beginning.
    let after = page.after.and_then(|after| after.parse().ok());
    let now = state.now();
    let safety = blocking(move || state.read_apart(|db| look(db, now, after))).await??;
    Ok(Json(safety))
}

#[derive(Serialize)]
struct MonthView {
    /// `202612`.
    month: i64,
    #[serde(flatten)]
    bytes: traffic::Month,
    /// What left the VPS.
    outbound: u64,
}

async fn months(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<MonthView>>> {
    let months = traffic::by_month(&state.db())?;
    let view = |(month, bytes): (i64, traffic::Month)| MonthView {
        month,
        bytes,
        outbound: bytes.outbound(),
    };
    Ok(Json(months.into_iter().map(view).collect()))
}
