//! What a depot holds, for the web admin: its disk, what takes the space, and
//! its files in the folders that people know.
//!
//! It only reads what the server was told, and asks the depot for nothing. A
//! depot keeps files by hash: the folders come from the projects. It says when
//! it received a file, when it read it again, when it lost it or found it
//! damaged. So a line of the catalog is what the depot holds, as long as the
//! copy counts ([`crate::safety::rules`]). Any version of a depot says as much.

use std::collections::{HashMap, HashSet};

use banc_proto::keys::PublicKey;
use banc_proto::machine::{MachineRole, Storage};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::safety::rules::{counts, is_silent, Witness};
use crate::safety::witnesses;
use crate::store::{parse, Result};
use rules::State;

pub mod api;
pub mod browse;
pub mod file;
pub mod rules;
pub mod space;

#[cfg(test)]
mod tests;

/// Whether a machine has its connection open.
pub type Connected<'a> = &'a dyn Fn(&PublicKey) -> bool;

/// A depot, as the top of the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Depot {
    pub id: i64,
    pub name: String,
    pub connected: bool,
    pub last_seen_at: Option<i64>,
    pub agent_version: String,
    /// `None`: this one does not tell.
    pub storage: Option<Storage>,
    pub low: bool,
    /// Not heard for too long: its copies do not count.
    pub silent: bool,
}

/// Another machine of the team.
#[derive(Debug, Clone)]
struct Member {
    name: String,
    role: MachineRole,
    connected: bool,
    witness: Witness,
}

/// One depot and the team around it, at one moment.
pub struct View<'a> {
    db: &'a Connection,
    now: i64,
    restored: i64,
    pub depot: Depot,
    witness: Witness,
    team: HashMap<i64, Member>,
    damaged: HashSet<i64>,
}

fn team(db: &Connection, connected: Connected<'_>) -> Result<Vec<(i64, Member, String)>> {
    let mut known = witnesses(db)?;
    let mut query = db.prepare(
        "SELECT id, name, role, public_key, agent_version FROM machines
         WHERE revoked_at IS NULL ORDER BY id",
    )?;
    let rows = query.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let key = PublicKey::from_bytes(&row.get::<_, [u8; 32]>(3)?);
        let member = known.remove(&id).map(|witness| -> rusqlite::Result<_> {
            Ok(Member {
                name: row.get(1)?,
                role: parse(row, 2)?,
                connected: key.is_ok_and(|key| connected(&key)),
                witness,
            })
        });
        Ok((id, member.transpose()?, row.get(4)?))
    })?;
    let mut team = Vec::new();
    for row in rows {
        let (id, member, version) = row?;
        team.extend(member.map(|member| (id, member, version)));
    }
    Ok(team)
}

/// The depots of the team, the first enrolled first.
pub fn depots(db: &Connection, now: i64, connected: Connected<'_>) -> Result<Vec<Depot>> {
    let restored = crate::backup::restored(db)?;
    let depots = team(db, connected)?.into_iter();
    Ok(depots
        .filter(|(_, member, _)| member.role == MachineRole::Depot)
        .map(|(id, member, agent_version)| describe(id, &member, agent_version, now, restored))
        .collect())
}

fn describe(id: i64, member: &Member, agent_version: String, now: i64, restored: i64) -> Depot {
    let storage = member.witness.storage;
    Depot {
        id,
        name: member.name.clone(),
        connected: member.connected,
        last_seen_at: member.witness.last_seen_at,
        agent_version,
        storage,
        low: storage.is_some_and(|storage| storage.is_low()),
        silent: is_silent(&member.witness, now, restored),
    }
}

impl<'a> View<'a> {
    /// `None`: no such depot in the team.
    pub fn open(
        db: &'a Connection,
        depot: i64,
        now: i64,
        connected: Connected<'_>,
    ) -> Result<Option<Self>> {
        let restored = crate::backup::restored(db)?;
        let mut found = None;
        let mut others = HashMap::new();
        for (id, member, version) in team(db, connected)? {
            if id == depot && member.role == MachineRole::Depot {
                let depot = describe(id, &member, version, now, restored);
                found = Some((depot, member.witness));
            } else {
                others.insert(id, member);
            }
        }
        let Some((depot, witness)) = found else {
            return Ok(None);
        };
        let damaged = db
            .prepare("SELECT blob_id FROM damaged_copies WHERE machine_id = ?1")?
            .query_map([depot.id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(Self {
            db,
            now,
            restored,
            depot,
            witness,
            team: others,
            damaged,
        }))
    }

    /// Whether a copy of this depot counts today.
    fn counts(&self, confirmed_at: i64) -> bool {
        counts(&self.witness, confirmed_at, self.now, self.restored)
    }

    /// `confirmed_at`: when the depot last spoke of its copy.
    fn state(&self, blob: i64, confirmed_at: Option<i64>) -> Result<State> {
        let here = confirmed_at.map(|at| self.counts(at));
        let mut others = Vec::new();
        if here.is_none() {
            let mut query = self
                .db
                .prepare_cached("SELECT machine_id FROM blob_locations WHERE blob_id = ?1")?;
            let mut rows = query.query([blob])?;
            while let Some(row) = rows.next()? {
                others.extend(self.team.get(&row.get(0)?).map(Member::can_give));
            }
            // Not a copy, but the depot takes the file from there.
            others.extend(self.cached(blob)?.then_some(true));
        }
        let damaged = self.damaged.contains(&blob);
        Ok(rules::state(here, self.depot.connected, &others, damaged))
    }

    fn cached(&self, blob: i64) -> Result<bool> {
        let sql = "SELECT complete FROM cache_files WHERE blob_id = ?1";
        let mut query = self.db.prepare_cached(sql)?;
        let complete = query.query_row([blob], |row| row.get(0)).optional()?;
        Ok(complete.unwrap_or(false))
    }

    /// The project, unless it is unknown or erased.
    fn project(&self, id: i64) -> Result<Option<ProjectName>> {
        Ok(self
            .db
            .query_row(
                "SELECT coalesce(title, name), archived_at IS NOT NULL FROM projects
                 WHERE id = ?1 AND erased_at IS NULL",
                params![id],
                |row| {
                    Ok(ProjectName {
                        id,
                        name: row.get(0)?,
                        archived: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }
}

impl Member {
    fn can_give(&self) -> bool {
        let unplugged = self.witness.storage.is_some_and(|storage| storage.missing);
        self.connected && !unplugged
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectName {
    pub id: i64,
    pub name: String,
    pub archived: bool,
}
