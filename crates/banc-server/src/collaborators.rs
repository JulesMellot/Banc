//! What each workstation needs to know of the others for their Resolves to
//! reach each other (`banc_proto::collaborators`).
//!
//! In memory only: who has the shared library open, from the tunnels. The
//! rest follows from the table of the machines.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use banc_proto::collaborators::{
    address, compared_version, first_port, is_pushed, Apart, Collaborator, OlderResolve, Team,
    MAX_MACHINES, MAX_OLDER,
};
use banc_proto::keys::PublicKey;
use banc_proto::machine::{MachineRole, Os};
use banc_proto::project::Presence;
use banc_proto::services::Reply;
use rusqlite::Connection;
use tokio::sync::watch;

use crate::state::AppState;
use crate::store::{MachineRow, Result};

#[derive(Debug, Default)]
struct Entry {
    /// Tunnels open: a new one may come before the old one has ended.
    tunnels: usize,
    /// Its agent carries the connections between Resolves.
    linked: bool,
    /// Its Resolve is not where the others look for it.
    elsewhere: bool,
}

#[derive(Debug, Default)]
pub struct Board {
    open: Mutex<HashMap<i64, Entry>>,
    /// Told when a machine opens or closes the library.
    changed: watch::Sender<()>,
    /// The database gave everyone the same address, the last time.
    shared_address: AtomicBool,
}

/// Held while a machine has a tunnel open.
pub struct Inside {
    state: Arc<AppState>,
    machine: i64,
}

impl Drop for Inside {
    fn drop(&mut self) {
        let board = &self.state.collaborators;
        {
            let mut open = board.lock();
            let left = open.get_mut(&self.machine).map(|entry| {
                entry.tunnels = entry.tunnels.saturating_sub(1);
                entry.tunnels
            });
            if left != Some(0) {
                return;
            }
            open.remove(&self.machine);
        }
        board.changed.send_replace(());
    }
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, HashMap<i64, Entry>> {
        self.open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The machine opens a tunnel. `linked`: with an address of its own.
    pub(crate) fn enter(state: &Arc<AppState>, machine: i64, linked: bool) -> Inside {
        let board = &state.collaborators;
        let first = {
            let mut open = board.lock();
            let entry = open.entry(machine).or_default();
            entry.tunnels += 1;
            entry.linked = linked;
            entry.tunnels == 1
        };
        if first {
            board.changed.send_replace(());
        }
        Inside {
            state: state.clone(),
            machine,
        }
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// The machine connected again, maybe from another network.
    pub(crate) fn moved(&self, machine: i64) {
        if self.lock().contains_key(&machine) {
            self.changed.send_replace(());
        }
    }

    /// Whether the last connection to the database went without the address
    /// of its machine. `true` if that is new.
    pub(crate) fn shares_address(&self, shared: bool) -> bool {
        !self.shared_address.swap(shared, Ordering::Relaxed) && shared
    }

    fn apart(&self, machine: i64) -> Option<Apart> {
        let open = self.lock();
        let entry = open.get(&machine)?;
        if !entry.linked {
            Some(Apart::Agent)
        } else if self.shared_address.load(Ordering::Relaxed) {
            Some(Apart::Server)
        } else {
            entry.elsewhere.then_some(Apart::Port)
        }
    }

    /// Tells, of each one, what keeps it from working with the others.
    pub(crate) fn mark(&self, present: &mut [Presence]) {
        for one in present {
            one.apart = self.apart(one.machine_id);
        }
    }

    /// The machines that have the library open.
    pub(crate) fn inside(&self) -> Vec<i64> {
        self.lock().keys().copied().collect()
    }

    /// The answer to a machine of the team.
    pub(crate) fn answer(
        &self,
        db: &Connection,
        machine: &MachineRow,
        elsewhere: bool,
        reachable: impl Fn(&PublicKey) -> Option<Vec<SocketAddr>>,
    ) -> Result<Reply> {
        if machine.role == MachineRole::Depot {
            return Ok(Reply::Refused);
        }
        let open = {
            let mut open = self.lock();
            if let Some(entry) = open.get_mut(&machine.id) {
                entry.elsewhere = elsewhere;
            }
            // One with an older agent cannot be reached.
            let linked = open.iter().filter(|(_, entry)| entry.linked);
            linked.map(|(id, _)| *id).collect::<Vec<i64>>()
        };
        let mut own = None;
        let mut others = Vec::new();
        for row in rows(db)? {
            let place = address(row.id).zip(row.first_port);
            if row.id == machine.id {
                own = place;
            } else if let Some((address, first_port)) = place.filter(|_| !row.revoked) {
                let addresses = reachable(&row.key).unwrap_or_default();
                let one = Collaborator {
                    key: row.key,
                    address,
                    first_port,
                    open: open.contains(&row.id),
                    addresses,
                    name: row.name,
                };
                others.push((one, row.last_seen));
            }
        }
        let Some((address, first_port)) = own else {
            return Ok(Reply::Refused);
        };
        // The most useful ones, if there are too many.
        others.sort_by_key(|(one, seen)| std::cmp::Reverse((one.open, *seen)));
        others.truncate(MAX_MACHINES);
        let machines = others.into_iter().map(|(one, _)| one).collect();
        Ok(Reply::Collaborators {
            team: Team {
                address,
                first_port,
                machines,
            },
        })
    }
}

/// Of the machines `inside` the library, those whose Resolve is older than
/// another one there.
pub(crate) fn older_resolves(machines: &[MachineRow], inside: &[i64]) -> Vec<OlderResolve> {
    let known: Vec<_> = machines
        .iter()
        .filter(|one| one.revoked_at.is_none() && inside.contains(&one.id))
        .filter_map(|one| {
            let version = one.resolve.as_ref()?.version.as_str();
            Some((compared_version(version)?, version, one))
        })
        .collect();
    let Some(&(newest, newer_version, newer)) = known.iter().max_by_key(|(version, ..)| *version)
    else {
        return Vec::new();
    };
    known
        .iter()
        .filter(|(compared, ..)| *compared < newest)
        .take(MAX_OLDER)
        .map(|(_, version, one)| OlderResolve {
            machine_id: one.id,
            user: one.user_name.clone(),
            machine: one.name.clone(),
            version: (*version).to_owned(),
            newer_machine: newer.name.clone(),
            newer_version: newer_version.to_owned(),
        })
        .collect()
}

struct Row {
    id: i64,
    key: PublicKey,
    name: String,
    first_port: Option<u16>,
    last_seen: Option<i64>,
    revoked: bool,
}

/// Every machine that may run Resolve, revoked ones included: the ports of
/// the others must not change when one leaves.
fn rows(db: &Connection) -> Result<Vec<Row>> {
    let mut query = db.prepare(
        "SELECT id, public_key, os, last_seen_at, revoked_at IS NOT NULL, name FROM machines
         WHERE role <> 'depot' ORDER BY id",
    )?;
    let mut found = query.query([])?;
    let (mut rows, mut pushed) = (Vec::new(), 0);
    while let Some(row) = found.next()? {
        let os: Option<Os> = row.get::<_, String>(2)?.parse().ok();
        let first_port = os.and_then(|os| first_port(os, pushed));
        if os.is_some_and(is_pushed) {
            pushed += 1;
        }
        let Ok(key) = PublicKey::from_bytes(&row.get::<_, [u8; 32]>(1)?) else {
            continue;
        };
        rows.push(Row {
            id: row.get(0)?,
            key,
            name: row.get(5)?,
            first_port,
            last_seen: row.get(3)?,
            revoked: row.get(4)?,
        });
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "collaborators_tests.rs"]
mod tests;
