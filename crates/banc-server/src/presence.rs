//! Who has which project open in Resolve, as the workstations say.
//!
//! Kept in memory only: each one repeats it every minute while Resolve is
//! open, so it comes back by itself after a restart. One entry per enrolled
//! machine at most, forgotten when the machine goes silent. It locks nothing.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use banc_proto::machine::MachineRole;
use banc_proto::project::{valid_resolve_id, Presence, Refusal, Reply, MAX_PRESENT, PRESENCE_KEPT};
use rusqlite::{Connection, OptionalExtension};

use crate::projects::refused;
use crate::store::{MachineRow, Result};

#[derive(Debug, Clone, Copy)]
struct Entry {
    project: i64,
    at: i64,
}

impl Entry {
    fn holds(self, now: i64) -> bool {
        // A clock set back does not keep it for ever.
        (self.at..self.at + PRESENCE_KEPT.as_secs() as i64).contains(&now)
    }
}

#[derive(Debug, Default)]
pub struct Present(Mutex<HashMap<i64, Entry>>);

impl Present {
    fn lock(&self) -> MutexGuard<'_, HashMap<i64, Entry>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Records what the machine has open, then says who is where. A project
    /// of Resolve that is not one of Banc's counts as none.
    pub(crate) fn report(
        &self,
        db: &Connection,
        machine: &MachineRow,
        resolve: Option<&str>,
        now: i64,
    ) -> Result<Reply> {
        if machine.role == MachineRole::Depot {
            return Ok(refused(Refusal::NotAllowed));
        }
        let project: Option<i64> = match resolve {
            Some(id) if !valid_resolve_id(id) => return Ok(refused(Refusal::BadName)),
            Some(id) => db
                .query_row(
                    "SELECT project_id FROM resolve_projects WHERE resolve_id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .optional()?,
            None => None,
        };
        if let Some(project) = project {
            crate::archive::opened(db, project, now)?;
        }
        {
            let mut entries = self.lock();
            match project {
                Some(project) => entries.insert(machine.id, Entry { project, at: now }),
                None => entries.remove(&machine.id),
            };
        }
        self.list(db, machine, project, now)
    }

    /// The machines that have this project open.
    pub(crate) fn inside(&self, project: i64, now: i64) -> Vec<i64> {
        let entries = self.lock();
        let inside = entries
            .iter()
            .filter(|(_, entry)| entry.project == project && entry.holds(now));
        inside.map(|(machine, _)| *machine).collect()
    }

    /// The machines that have any project open.
    pub(crate) fn machines(&self, now: i64) -> Vec<i64> {
        let entries = self.lock();
        let open = entries.iter().filter(|(_, entry)| entry.holds(now));
        open.map(|(machine, _)| *machine).collect()
    }

    /// The people in `first`, then the others.
    pub(crate) fn list(
        &self,
        db: &Connection,
        machine: &MachineRow,
        first: Option<i64>,
        now: i64,
    ) -> Result<Reply> {
        if machine.role == MachineRole::Depot {
            return Ok(refused(Refusal::NotAllowed));
        }
        let mut found: Vec<(i64, i64)> = {
            let mut entries = self.lock();
            entries.retain(|_, entry| entry.holds(now));
            entries
                .iter()
                .map(|(id, entry)| (entry.project, *id))
                .collect()
        };
        found.sort_unstable_by_key(|&(project, id)| (Some(project) != first, project, id));
        let mut query = db
            .prepare("SELECT user_name, name FROM machines WHERE id = ?1 AND revoked_at IS NULL")?;
        let mut present = Vec::new();
        for (project, machine_id) in found {
            let named = query
                .query_row([machine_id], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            // Revoked meanwhile.
            let Some((user, machine)) = named else {
                continue;
            };
            present.push(Presence {
                project,
                machine_id,
                user,
                machine,
                apart: None,
            });
            if present.len() == MAX_PRESENT {
                break;
            }
        }
        Ok(Reply::Presence {
            present,
            older: Vec::new(),
        })
    }
}

#[cfg(test)]
#[path = "presence_tests.rs"]
mod tests;
