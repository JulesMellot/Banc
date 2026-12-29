//! Shared projects: which content each path holds, and its history.
//!
//! The server only arbitrates. It never sees a file, and refuses to list
//! one that the asking machine has not announced.

use banc_proto::folders::Layout;
use banc_proto::hash::Hash;
use banc_proto::machine::MachineRole;
use banc_proto::project::{
    valid_name, valid_path, valid_timeline, Behind, Class, Project, ProjectFile, Refusal, Reply,
    Request, MAX_BEHIND,
};
use banc_proto::services::PAGE;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};

use crate::presence::Present;
use crate::review::shared;
use crate::store::{log_event, parse, Actor, MachineRow, Result};
use crate::{
    archive, clip_facts, clip_notes, history, in_resolve, news, resolve_link, templates, versions,
};

const PROJECT: &str = "SELECT p.id, p.uid, p.name, p.created_at, count(f.id), total(b.size),
    count(f.id) FILTER (WHERE EXISTS (
        SELECT 1 FROM blob_locations l JOIN machines m ON m.id = l.machine_id
        WHERE l.blob_id = f.blob_id AND m.role = 'depot' AND m.revoked_at IS NULL)), p.title,
    p.archived_at, p.erased_at IS NOT NULL, p.layout,
    (SELECT count(*) FROM project_files c WHERE c.project_id = p.id
        AND c.proxy_clip_at IS NOT NULL AND c.proxy_replaced_at IS NULL)
    FROM projects p LEFT JOIN project_files f ON f.project_id = p.id AND f.retired_at IS NULL
    LEFT JOIN blobs b ON b.id = f.blob_id";

fn project_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        uid: row.get(1)?,
        name: row.get(2)?,
        created_at: row.get(3)?,
        files: row.get::<_, i64>(4)?.unsigned_abs(),
        bytes: row.get::<_, f64>(5)? as u64,
        at_depot: row.get::<_, i64>(6)?.unsigned_abs(),
        title: row.get(7)?,
        archived_at: row.get(8)?,
        erased: row.get(9)?,
        layout: parse(row, 10)?,
        on_proxies: row.get::<_, i64>(11)?.unsigned_abs(),
    })
}

/// Every project, by name, for the web admin.
pub fn all(db: &Connection) -> Result<Vec<Project>> {
    let mut query = db.prepare(&format!(
        "{PROJECT} GROUP BY p.id ORDER BY coalesce(p.title_key, p.name_key)"
    ))?;
    let rows = query.query_map([], project_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The names of the folders of a project, `None` for an unknown one.
pub(crate) fn layout(db: &Connection, project: i64) -> Result<Option<Layout>> {
    let mut query = db.prepare_cached("SELECT layout FROM projects WHERE id = ?1")?;
    Ok(query.query_row([project], |row| parse(row, 0)).optional()?)
}

/// Whether the Banc of this machine is too old for a project. It would take
/// every rush for a media file: fetch it everywhere, and publish its changes.
/// So it is never told that the project exists.
pub(crate) fn is_beyond(db: &Connection, machine: i64, project: i64) -> Result<bool> {
    let mut query = db.prepare_cached(
        "SELECT p.layout <> 'classic' AND NOT m.numbered_folders
         FROM projects p, machines m WHERE p.id = ?1 AND m.id = ?2",
    )?;
    let beyond = query.query_row([project, machine], |row| row.get(0));
    Ok(beyond.optional()?.unwrap_or(false))
}

/// The people who have to update before they see every project. A depot only
/// knows contents, and stores them all the same.
fn behind(db: &Connection) -> Result<Vec<Behind>> {
    let mut query = db.prepare(
        "SELECT user_name, name FROM machines
         WHERE revoked_at IS NULL AND role <> 'depot' AND NOT numbered_folders
               AND last_seen_at IS NOT NULL
         ORDER BY last_seen_at DESC, id LIMIT ?1",
    )?;
    let rows = query.query_map([MAX_BEHIND as i64], |row| {
        Ok(Behind {
            user: row.get(0)?,
            machine: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn answer(
    db: &mut Connection,
    present: &Present,
    machine: &MachineRow,
    request: Request,
    uid: &str,
    now: i64,
) -> Result<Reply> {
    if let Some((project, _)) = archive::target(&request) {
        if is_beyond(db, machine.id, project)? {
            return Ok(refused(Refusal::UnknownProject));
        }
    }
    if let Some(reason) = archive::refusal(db, &request)? {
        return Ok(refused(reason));
    }
    match request {
        Request::List { after, numbered } => {
            // The agent said it when it connected, and the program that asks
            // says it here: one of them may be older than the other.
            let all = numbered && machine.numbered_folders;
            let mut query = db.prepare(&format!(
                "{PROJECT} WHERE p.id > ?1 AND (?3 OR p.layout = 'classic')
                 GROUP BY p.id ORDER BY p.id LIMIT ?2"
            ))?;
            let rows = query.query_map(params![after, PAGE as i64, all], project_row)?;
            Ok(Reply::Projects {
                projects: rows.collect::<rusqlite::Result<_>>()?,
                behind: if all { behind(db)? } else { Vec::new() },
            })
        }
        Request::Files { project, after } => files(db, project, after),
        Request::Versions { project, before } => versions::list(db, project, before),
        Request::Templates => Ok(Reply::Templates {
            templates: templates::all(db)?,
        }),
        Request::Present { resolve, .. } => present.report(db, machine, resolve.as_deref(), now),
        Request::Presence => present.list(db, machine, None, now),
        _ if machine.is_camera() && !camera_may(&request) => Ok(refused(Refusal::NotAllowed)),
        // The depot stores, it does not take part in the projects.
        _ if machine.role == MachineRole::Depot => Ok(refused(Refusal::NotAllowed)),
        Request::Create {
            name,
            template,
            layout,
        } => {
            // Never a project that its author would not see.
            let layout = if machine.numbered_folders {
                layout
            } else {
                Layout::Classic
            };
            create(db, machine, (name.trim(), layout), template, uid, now)
        }
        Request::VersionMatches {
            project,
            version,
            ago,
        } => archive::matches(db, machine, project, version, ago, now),
        Request::ImportTurn { project, hold } => in_resolve::turn(db, machine, project, hold, now),
        Request::NotInResolve { project, after } => in_resolve::missing(db, project, after, now),
        Request::InResolve { project, paths } => in_resolve::note(db, project, &paths, now),
        Request::ProxyClips { project, after } => in_resolve::proxies(db, project, after, now),
        Request::ProxiesReplaced { project, paths } => {
            in_resolve::replaced(db, project, &paths, now)
        }
        Request::Reviews { project, after } => shared::reviews(db, project, after),
        Request::ReviewComments {
            project,
            review,
            after,
        } => shared::comments(db, project, review, after),
        Request::ClipFacts { project, after } => clip_facts::list(db, project, after),
        Request::ReadClips { project, clips } => clip_facts::note(db, machine, project, clips),
        Request::ClipNotes { project, after } => clip_notes::list(db, project, after),
        Request::NoteClip {
            project,
            path,
            note,
            before,
        } => clip_notes::write(db, machine, project, &path, note, &before, now),
        Request::NotesPlaced { project, notes } => clip_notes::placed(db, project, &notes),
        Request::OpenInResolve { project } => resolve_link::open(db, machine, project, now),
        Request::LinkResolve { project, resolve } => {
            resolve_link::record(db, machine, project, resolve, now)
        }
        Request::Commit {
            project,
            path,
            hash,
            base,
            timeline,
            on_proxies,
            by_hand,
            in_resolve,
        } => {
            if !valid_path(&path) {
                return Ok(refused(Refusal::BadName));
            }
            let Some(blob) = announced(db, machine, &hash)? else {
                return Ok(refused(Refusal::NotAnnounced));
            };
            let Some(layout) = layout(db, project)? else {
                return Ok(refused(Refusal::UnknownProject));
            };
            let asked = Commit {
                project,
                path: &path,
                blob,
                base,
                restored_from: None,
                // Only information: a strange name is no reason to refuse
                // the file.
                timeline: timeline
                    .as_deref()
                    .filter(|name| layout.class_of(&path) == Class::Export && valid_timeline(name)),
                on_proxies: on_proxies
                    .filter(|count| *count > 0 && layout.class_of(&path) == Class::Export),
                by_hand,
                in_resolve,
            };
            commit(db, machine, &asked, now)
        }
        Request::Browse {
            project,
            search,
            retired,
            before,
        } => history::browse(db, project, &search, retired, before),
        Request::History {
            project,
            path,
            before,
        } => history::list(db, project, &path, before),
        Request::Restore {
            project,
            path,
            revision,
            base,
        } => history::restore(db, machine, project, &path, revision, base, now),
        Request::Retire {
            project,
            path,
            revision,
            retired,
        } => history::retire(db, machine, project, &path, revision, retired, now),
        Request::PublishVersion {
            project,
            hash,
            base,
            comment,
        } => {
            let Some(blob) = announced(db, machine, &hash)? else {
                return Ok(refused(Refusal::NotAnnounced));
            };
            versions::publish(db, machine, project, blob, base, comment.trim(), now)
        }
    }
}

/// What a camera assistant may ask: to bring files, and to look. They retire
/// nothing, prepare no archive, and have no part in the work in Resolve. Every
/// request is named here, so that a new one gets an answer.
fn camera_may(request: &Request) -> bool {
    match request {
        Request::List { .. }
        | Request::Create { .. }
        | Request::Files { .. }
        | Request::Commit { .. }
        | Request::Versions { .. }
        | Request::Templates
        | Request::Present { .. }
        | Request::Presence
        | Request::Browse { .. }
        | Request::History { .. }
        | Request::Restore { .. }
        | Request::NotInResolve { .. }
        | Request::ProxyClips { .. }
        | Request::Reviews { .. }
        | Request::ReviewComments { .. }
        | Request::ClipFacts { .. }
        | Request::ReadClips { .. }
        | Request::ClipNotes { .. }
        | Request::NoteClip { .. } => true,
        Request::Retire { .. }
        | Request::PublishVersion { .. }
        | Request::OpenInResolve { .. }
        | Request::LinkResolve { .. }
        | Request::VersionMatches { .. }
        | Request::ImportTurn { .. }
        | Request::InResolve { .. }
        | Request::ProxiesReplaced { .. }
        | Request::NotesPlaced { .. } => false,
    }
}

/// The content behind a hash, only if this machine says it holds it.
fn announced(db: &Connection, machine: &MachineRow, hash: &Hash) -> Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT b.id FROM blobs b JOIN blob_locations l ON l.blob_id = b.id
             WHERE b.hash = ?1 AND l.machine_id = ?2",
            params![hash.to_string(), machine.id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn refused(reason: Refusal) -> Reply {
    Reply::Refused { reason }
}

fn create(
    db: &mut Connection,
    machine: &MachineRow,
    (name, layout): (&str, Layout),
    template: Option<i64>,
    uid: &str,
    now: i64,
) -> Result<Reply> {
    if !valid_name(name) {
        return Ok(refused(Refusal::BadName));
    }
    let tx = db.transaction()?;
    let settings = match template {
        Some(id) => match templates::settings(&tx, id)? {
            Some(settings) => Some(settings),
            None => return Ok(refused(Refusal::UnknownTemplate)),
        },
        None => None,
    };
    if history::title_taken(&tx, name, None)? {
        return Ok(refused(Refusal::NameTaken));
    }
    let inserted = tx.execute(
        "INSERT INTO projects (uid, name, name_key, created_by, created_at, template, layout)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (name_key) DO NOTHING",
        params![
            uid,
            name,
            name.to_lowercase(),
            machine.id,
            now,
            settings,
            layout.as_str()
        ],
    )?;
    if inserted == 0 {
        return Ok(refused(Refusal::NameTaken));
    }
    let id = tx.last_insert_rowid();
    log_event(
        &tx,
        now,
        Actor::Machine(machine.id),
        "project_created",
        Some(machine.id),
        &serde_json::json!({ "project": id, "name": name }),
    )?;
    let project = tx.query_row(
        &format!("{PROJECT} WHERE p.id = ?1 GROUP BY p.id"),
        [id],
        project_row,
    )?;
    tx.commit()?;
    Ok(Reply::Created { project })
}

/// Last position of the project's history, `None` for an unknown project.
pub fn last_change(db: &Connection, project: i64) -> Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT last_change FROM projects WHERE id = ?1",
            [project],
            |row| row.get(0),
        )
        .optional()?)
}

fn files(db: &Connection, project: i64, after: i64) -> Result<Reply> {
    let Some(latest) = last_change(db, project)? else {
        return Ok(refused(Refusal::UnknownProject));
    };
    let mut query = db.prepare(
        "SELECT f.path, b.hash, b.size, f.revision, f.change, f.retired_at IS NOT NULL
         FROM project_files f
         JOIN blobs b ON b.id = f.blob_id WHERE f.project_id = ?1 AND f.change > ?2
         ORDER BY f.change LIMIT ?3",
    )?;
    let rows = query.query_map(params![project, after, PAGE as i64], |row| {
        Ok(ProjectFile {
            path: row.get(0)?,
            hash: parse(row, 1)?,
            size: row.get::<_, i64>(2)?.unsigned_abs(),
            revision: row.get(3)?,
            change: row.get(4)?,
            retired: row.get(5)?,
        })
    })?;
    Ok(Reply::Files {
        files: rows.collect::<rusqlite::Result<_>>()?,
        latest,
        restored: crate::backup::restored(db)?,
    })
}

pub(crate) struct Current {
    pub id: i64,
    pub path: String,
    pub blob: i64,
    pub revision: u32,
    pub retired: bool,
}

pub(crate) fn current(db: &Connection, project: i64, path: &str) -> Result<Option<Current>> {
    Ok(db
        .query_row(
            "SELECT id, path, blob_id, revision, retired_at IS NOT NULL FROM project_files
             WHERE project_id = ?1 AND path_key = ?2",
            params![project, path.to_lowercase()],
            |row| {
                Ok(Current {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    blob: row.get(2)?,
                    revision: row.get(3)?,
                    retired: row.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Moves the project one change further. `None` for an unknown project.
pub(crate) fn next_change(tx: &Transaction<'_>, project: i64) -> Result<Option<i64>> {
    Ok(tx
        .query_row(
            "UPDATE projects SET last_change = last_change + 1 WHERE id = ?1
             RETURNING last_change",
            [project],
            |row| row.get(0),
        )
        .optional()?)
}

/// The last time a file had this content.
fn past_revision(tx: &Transaction<'_>, file: i64, blob: i64) -> Result<Option<u32>> {
    Ok(tx.query_row(
        "SELECT max(revision) FROM project_file_revisions WHERE file_id = ?1 AND blob_id = ?2",
        params![file, blob],
        |row| row.get(0),
    )?)
}

/// What is written with a revision.
pub(crate) struct Commit<'a> {
    pub project: i64,
    pub path: &'a str,
    pub blob: i64,
    /// The revision its author had seen, 0 for none.
    pub base: u32,
    /// The revision whose content comes back.
    pub restored_from: Option<u32>,
    /// The timeline an export was rendered from.
    pub timeline: Option<&'a str>,
    /// Clips of that timeline that were on their proxies.
    pub on_proxies: Option<u32>,
    /// Its author sees at this moment what becomes of the file.
    pub by_hand: bool,
    /// The project of Resolve has a clip with this file.
    pub in_resolve: bool,
}

/// The first publication keeps the path. The second one, made without having
/// seen it, goes next to it under a derived name.
///
/// A new content brings a retired file back, since someone works with it.
/// Its path is also free for another file: nobody receives the old one.
pub(crate) fn commit(
    db: &mut Connection,
    machine: &MachineRow,
    asked: &Commit<'_>,
    now: i64,
) -> Result<Reply> {
    let Commit {
        project,
        path,
        blob,
        base,
        restored_from,
        timeline,
        on_proxies,
        by_hand,
        in_resolve,
    } = *asked;
    let tx = db.transaction()?;
    let Some(next) = next_change(&tx, project)? else {
        return Ok(refused(Refusal::UnknownProject));
    };
    let layout = layout(&tx, project)?.unwrap_or_default();
    let mut target = path.to_owned();
    let mut copies = 0;
    let mut returned = false;
    // The file that kept the name, and its revision.
    let mut kept = None;
    // A workstation that has never seen this path.
    let is_new = base == 0 && restored_from.is_none();
    let (file, revision) = loop {
        match current(&tx, project, &target)? {
            None => {
                tx.execute(
                    "INSERT INTO project_files
                     (project_id, path, path_key, blob_id, revision, change)
                     VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                    params![project, target, target.to_lowercase(), blob, next],
                )?;
                break (tx.last_insert_rowid(), 1);
            }
            // Already there: a retry, or the same file from two people. The
            // transaction is dropped, nothing changed in the project.
            Some(file) if file.blob == blob => {
                drop(tx);
                if in_resolve {
                    in_resolve::mark(db, file.id, now)?;
                }
                return Ok(Reply::Committed {
                    path: file.path,
                    revision: file.revision,
                });
            }
            Some(_) if !layout.class_of(path).is_mutable() => {
                return Ok(refused(Refusal::Immutable));
            }
            Some(file)
                if copies == 0
                    && file.path == path
                    && (file.revision == base || (file.retired && is_new)) =>
            {
                // A workstation that lost its index and still has an old
                // content of a retired file. It is not news.
                if file.retired && is_new {
                    if let Some(revision) = past_revision(&tx, file.id, blob)? {
                        return Ok(Reply::Committed {
                            path: file.path,
                            revision,
                        });
                    }
                }
                returned = file.retired;
                let revision = file.revision + 1;
                tx.execute(
                    "UPDATE project_files SET blob_id = ?2, revision = ?3, change = ?4,
                     retired_at = NULL WHERE id = ?1",
                    params![file.id, blob, revision, next],
                )?;
                break (file.id, revision);
            }
            Some(file) => {
                kept = kept.or(Some((file.id, file.revision)));
                copies += 1;
                target = conflict_path(path, &machine.user_name, now, copies);
                if !valid_path(&target) {
                    return Ok(refused(Refusal::BadName));
                }
            }
        }
    };
    tx.execute(
        "INSERT INTO project_file_revisions
         (file_id, revision, blob_id, machine_id, published_at, restored_from, timeline, on_proxies)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            file,
            revision,
            blob,
            machine.id,
            now,
            restored_from,
            timeline,
            on_proxies
        ],
    )?;
    if in_resolve {
        in_resolve::mark(&tx, file, now)?;
    }
    clip_facts::renew(&tx, blob)?;
    let log = |kind: &str, detail: serde_json::Value| {
        let actor = Actor::Machine(machine.id);
        log_event(&tx, now, actor, kind, Some(machine.id), &detail)
    };
    if let Some(from) = restored_from {
        let detail = serde_json::json!({
            "project": project, "path": path, "from": from, "kept_as": target,
            "revision": revision,
        });
        log("project_file_restored", detail)?;
        tracing::info!(name: "project_file_restored", machine = machine.id, number = project, "an old revision of a file of project {project} is current again");
    }
    if returned {
        let detail = serde_json::json!({ "project": project, "path": path });
        log("project_file_returned", detail)?;
        tracing::info!(name: "project_file_returned", machine = machine.id, number = project, "a retired file of project {project} is used again");
    }
    if let Some((file, revision)) = kept {
        let detail = serde_json::json!({ "project": project, "path": path, "kept_as": target });
        log("project_conflict", detail)?;
        let conflict = news::Conflict {
            project,
            path,
            author: machine,
            // A person restores from the window.
            sees_it: by_hand || restored_from.is_some(),
            file,
            revision,
        };
        news::conflict(&tx, &conflict, now)?;
    }
    if let Some(timeline) = timeline {
        news::export_published(&tx, machine.id, project, timeline, now)?;
    }
    tx.commit()?;
    Ok(Reply::Committed {
        path: target,
        revision,
    })
}

/// `Graphics/logo.png` becomes `Graphics/logo (Paul, 11-11).png`, then
/// `logo (Paul, 11-11, 2).png`.
fn conflict_path(path: &str, author: &str, now: i64, copy: u32) -> String {
    let (folder, file) = match path.rsplit_once('/') {
        Some((folder, file)) => (format!("{folder}/"), file),
        None => (String::new(), path),
    };
    let (stem, extension) = match file.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (file, String::new()),
    };
    let author: String = author
        .chars()
        .map(|c| {
            if valid_name(&format!("a{c}a")) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let (day, month) = day_and_month(now);
    let copy = if copy > 1 {
        format!(", {copy}")
    } else {
        String::new()
    };
    format!("{folder}{stem} ({author}, {day:02}-{month:02}{copy}){extension}")
}

/// Day and month in UTC (Howard Hinnant's `civil_from_days`).
fn day_and_month(now: i64) -> (i64, i64) {
    let days = now.div_euclid(86_400) + 719_468;
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    (day, month)
}

#[cfg(test)]
pub(crate) mod tests {
    use banc_proto::keys::SecretKey;

    use super::*;
    use crate::store::active_machine;

    /// 2026-11-11 at noon.
    pub(crate) const NOW: i64 = 1_794_398_400;

    pub(crate) struct Team {
        pub(crate) db: Connection,
        pub(crate) project: i64,
        pub(crate) present: Present,
    }

    impl Team {
        /// Machines 1 (Paul), 2 (Léa/Zoé) and 3, the depot.
        pub(crate) fn new() -> Self {
            let mut db = crate::db::open_in_memory().unwrap();
            for (seed, user, role) in [
                (1u8, "Paul", "workstation"),
                (2, "Léa/Zoé", "workstation"),
                (3, "NAS", "depot"),
            ] {
                db.execute(
                    "INSERT INTO machines (id, name, public_key, os, arch, role, user_name,
                     person_role, enrolled_at, agent_version)
                     VALUES (?1, ?2, ?3, 'linux', 'x86_64', ?4, ?2, 'editor', 0, '0.0.0')",
                    params![seed, user, key(seed).as_bytes(), role],
                )
                .unwrap();
            }
            let paul = active_machine(&db, &key(1)).unwrap().unwrap();
            let request = Request::Create {
                name: "Film".to_owned(),
                template: None,
                layout: Layout::Classic,
            };
            let present = Present::default();
            let Reply::Created { project } =
                answer(&mut db, &present, &paul, request, "uid-1", NOW).unwrap()
            else {
                panic!("project expected");
            };
            Self {
                db,
                project: project.id,
                present,
            }
        }

        pub(crate) fn ask(&mut self, machine: u8, request: Request) -> Reply {
            self.ask_at(machine, request, NOW)
        }

        pub(crate) fn ask_at(&mut self, machine: u8, request: Request, now: i64) -> Reply {
            let machine = active_machine(&self.db, &key(machine)).unwrap().unwrap();
            answer(&mut self.db, &self.present, &machine, request, "uid-2", now).unwrap()
        }

        pub(crate) fn announce(&self, machine: u8, content: &[u8]) -> Hash {
            let hash = Hash::of(content);
            self.db
                .execute(
                    "INSERT INTO blobs (hash, size, published_at) VALUES (?1, ?2, 0)
                     ON CONFLICT DO NOTHING",
                    params![hash.to_string(), content.len() as i64],
                )
                .unwrap();
            self.db
                .execute(
                    "INSERT INTO blob_locations (blob_id, machine_id, reported_at) SELECT id, ?2, 0 FROM blobs WHERE hash = ?1
                     ON CONFLICT DO NOTHING",
                    params![hash.to_string(), machine],
                )
                .unwrap();
            hash
        }

        pub(crate) fn publish(
            &mut self,
            machine: u8,
            path: &str,
            content: &[u8],
            base: u32,
        ) -> Reply {
            let hash = self.announce(machine, content);
            let project = self.project;
            let path = path.to_owned();
            self.ask(
                machine,
                Request::Commit {
                    project,
                    path,
                    hash,
                    base,
                    timeline: None,
                    on_proxies: None,
                    by_hand: false,
                    in_resolve: false,
                },
            )
        }

        pub(crate) fn files(&mut self, after: i64) -> (Vec<(String, u32)>, i64) {
            let project = self.project;
            match self.ask(1, Request::Files { project, after }) {
                Reply::Files { files, latest, .. } => (
                    files.into_iter().map(|f| (f.path, f.revision)).collect(),
                    latest,
                ),
                other => panic!("{other:?}"),
            }
        }
    }

    pub(crate) fn key(seed: u8) -> banc_proto::keys::PublicKey {
        SecretKey::from_bytes(&[seed; 32]).public()
    }

    pub(crate) fn committed(path: &str, revision: u32) -> Reply {
        Reply::Committed {
            path: path.to_owned(),
            revision,
        }
    }

    #[test]
    fn revisions_follow_one_another() {
        let mut team = Team::new();
        let path = "Graphics/logo.png";
        assert_eq!(team.publish(1, path, b"one", 0), committed(path, 1));
        assert_eq!(team.publish(1, path, b"one", 0), committed(path, 1));
        assert_eq!(team.publish(2, path, b"two", 1), committed(path, 2));
        assert_eq!(team.files(0), (vec![(path.to_owned(), 2)], 2));
        assert_eq!(team.files(2), (vec![], 2));
        let history: i64 = team
            .db
            .query_row("SELECT count(*) FROM project_file_revisions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(history, 2);
    }

    #[test]
    fn two_people_changing_the_same_file_keep_both_versions() {
        let mut team = Team::new();
        let path = "Graphics/logo.png";
        team.publish(1, path, b"one", 0);
        team.publish(1, path, b"paul", 1);
        let kept = "Graphics/logo (Léa_Zoé, 11-11).png";
        assert_eq!(team.publish(2, path, b"lea", 1), committed(kept, 1));
        // The same request again: the answer was lost on the way.
        assert_eq!(team.publish(2, path, b"lea", 1), committed(kept, 1));
        assert_eq!(
            team.publish(2, path, b"lea again", 1),
            committed("Graphics/logo (Léa_Zoé, 11-11, 2).png", 1)
        );
        assert_eq!(team.files(0).0.len(), 3);
        // A path that differs by case is the same file on two systems out of
        // three.
        assert_eq!(
            team.publish(1, "graphics/LOGO.png", b"other", 0),
            committed("graphics/LOGO (Paul, 11-11).png", 1)
        );
    }

    #[test]
    fn a_rush_never_changes() {
        let mut team = Team::new();
        let path = "Rushes/D01/CamA/A001.mov";
        assert_eq!(team.publish(1, path, b"rush", 0), committed(path, 1));
        assert_eq!(
            team.publish(1, path, b"damaged", 1),
            refused(Refusal::Immutable)
        );
        assert_eq!(team.files(0), (vec![(path.to_owned(), 1)], 1));
    }

    #[test]
    fn refusals() {
        let mut team = Team::new();
        let project = team.project;
        assert_eq!(team.publish(1, "../a", b"x", 0), refused(Refusal::BadName));
        assert_eq!(
            team.publish(3, "Audio/a", b"x", 0),
            refused(Refusal::NotAllowed)
        );
        // Announced by the depot, not by this machine.
        let hash = team.announce(3, b"elsewhere");
        let request = Request::Commit {
            project,
            path: "Audio/a".to_owned(),
            hash,
            base: 0,
            timeline: None,
            on_proxies: None,
            by_hand: false,
            in_resolve: false,
        };
        assert_eq!(team.ask(1, request), refused(Refusal::NotAnnounced));
        let hash = team.announce(1, b"mine");
        let request = Request::Commit {
            project: 99,
            path: "Audio/a".to_owned(),
            hash,
            base: 0,
            timeline: None,
            on_proxies: None,
            by_hand: false,
            in_resolve: false,
        };
        assert_eq!(team.ask(1, request), refused(Refusal::UnknownProject));
        for (name, reason) in [
            ("FILM", Refusal::NameTaken),
            ("a/b", Refusal::BadName),
            ("..", Refusal::BadName),
        ] {
            let name = name.to_owned();
            assert_eq!(
                team.ask(
                    1,
                    Request::Create {
                        name,
                        template: None,
                        layout: Default::default(),
                    }
                ),
                refused(reason)
            );
        }
    }

    #[test]
    fn projects_count_what_the_depot_holds() {
        let mut team = Team::new();
        team.publish(1, "Audio/a.wav", b"1234", 0);
        team.publish(1, "Audio/b.wav", b"12", 0);
        team.announce(3, b"1234");
        let list = Request::List {
            after: 0,
            numbered: false,
        };
        let Reply::Projects { projects, .. } = team.ask(2, list) else {
            panic!("projects expected");
        };
        assert_eq!(projects, all(&team.db).unwrap());
        let film = &projects[0];
        assert_eq!((film.files, film.bytes, film.at_depot), (2, 6, 1));
    }

    /// Paul has updated, Léa has not, and the depot has not either.
    fn numbered() -> (Team, i64) {
        let mut team = Team::new();
        team.db
            .execute(
                "UPDATE machines SET numbered_folders = id = 1, last_seen_at = 0",
                [],
            )
            .unwrap();
        let request = Request::Create {
            name: "Clip".to_owned(),
            template: None,
            layout: Layout::Numbered,
        };
        let Reply::Created { project } = team.ask(1, request) else {
            panic!("project expected");
        };
        assert_eq!(project.layout, Layout::Numbered);
        let id = project.id;
        (team, id)
    }

    fn list(team: &mut Team, machine: u8, numbered: bool) -> (Vec<String>, usize) {
        let request = Request::List { after: 0, numbered };
        let Reply::Projects { projects, behind } = team.ask(machine, request) else {
            panic!("projects expected");
        };
        let names = projects.into_iter().map(|project| project.name);
        (names.collect(), behind.len())
    }

    #[test]
    fn an_older_banc_never_sees_a_numbered_project() {
        let (mut team, project) = numbered();
        // Léa alone has to update: a depot only knows contents.
        assert_eq!(
            list(&mut team, 1, true),
            (vec!["Film".to_owned(), "Clip".to_owned()], 1)
        );
        // An older program on an updated workstation, or the other way round.
        for (machine, numbered) in [(1, false), (2, false), (2, true), (3, true)] {
            assert_eq!(
                list(&mut team, machine, numbered),
                (vec!["Film".to_owned()], 0)
            );
        }
        let hash = team.announce(2, b"rush");
        for request in [
            Request::Files { project, after: 0 },
            Request::Versions {
                project,
                before: None,
            },
            Request::OpenInResolve { project },
            Request::NotInResolve { project, after: 0 },
            Request::Commit {
                project,
                path: "01_RUSHES/a.mov".to_owned(),
                hash,
                base: 0,
                timeline: None,
                on_proxies: None,
                by_hand: false,
                in_resolve: false,
            },
        ] {
            assert_eq!(
                team.ask(2, request),
                Reply::Refused {
                    reason: Refusal::UnknownProject
                }
            );
        }
        let film = team.project;
        for (machine, project, beyond) in
            [(1, project, false), (2, project, true), (2, film, false)]
        {
            assert_eq!(is_beyond(&team.db, machine, project).unwrap(), beyond);
        }
        // Until it is updated.
        team.db
            .execute("UPDATE machines SET numbered_folders = 1", [])
            .unwrap();
        assert_eq!(list(&mut team, 2, true).0.len(), 2);
        assert!(matches!(
            team.ask(2, Request::Files { project, after: 0 }),
            Reply::Files { .. }
        ));
    }

    /// It is told contents, and never needs to know the project.
    #[test]
    fn the_copies_of_an_older_depot_count() {
        let (mut team, project) = numbered();
        let hash = team.announce(1, b"rush");
        let request = Request::Commit {
            project,
            path: "01_RUSHES/a.mov".to_owned(),
            hash,
            base: 0,
            timeline: None,
            on_proxies: None,
            by_hand: false,
            in_resolve: false,
        };
        assert!(matches!(team.ask(1, request), Reply::Committed { .. }));
        let at_depot = |team: &Team| all(&team.db).unwrap().remove(0).at_depot;
        assert_eq!(at_depot(&team), 0);
        team.announce(3, b"rush");
        assert_eq!(at_depot(&team), 1);
    }

    #[test]
    fn a_workstation_behind_makes_a_project_that_it_can_see() {
        let mut team = Team::new();
        let request = Request::Create {
            name: "Clip".to_owned(),
            template: None,
            layout: Layout::Numbered,
        };
        let Reply::Created { project } = team.ask(1, request) else {
            panic!("project expected");
        };
        assert_eq!(project.layout, Layout::Classic);
    }

    #[test]
    fn the_class_of_a_file_follows_the_layout_of_its_project() {
        let (mut team, clip) = numbered();
        let film = team.project;
        for (project, path, refused) in [
            (clip, "01_RUSHES/D01/CAM_A/CARD_01/a.mov", true),
            (clip, "05_EXPORTS/v1.mov", true),
            (clip, "Export/v1.mov", true),
            (clip, "02_AUDIO/MUSIC/a.wav", false),
            (film, "Rushes/a.mov", true),
            (film, "01_RUSHES/a.mov", false),
            (film, "Export/v1.mov", false),
        ] {
            team.project = project;
            team.publish(1, path, format!("{path} 1").as_bytes(), 0);
            let second = team.publish(1, path, format!("{path} 2").as_bytes(), 1);
            let immutable = Reply::Refused {
                reason: Refusal::Immutable,
            };
            assert_eq!(second == immutable, refused, "{path}");
        }
    }

    #[test]
    fn dates() {
        assert_eq!(day_and_month(0), (1, 1));
        assert_eq!(day_and_month(NOW), (11, 11));
        assert_eq!(day_and_month(1_709_164_800), (29, 2));
        assert_eq!(day_and_month(1_798_675_200), (31, 12));
    }
}
