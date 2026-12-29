//! Deleting the content of an archived project for good, signed by the admin
//! key.
//!
//! The server says what would be deleted. The window shows it, keeps the list
//! here, and signs that very list once the admin has typed the name of the
//! project: nothing that the page or the server sends later is signed.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use banc_proto::erase::{Candidate, Look, LookRequest, Order, SignedOrder, LOOK_PATH, ORDER_PATH};
use banc_proto::hash::Hash;
use banc_proto::keys::SecretKey;
use banc_proto::project::LOCAL_DIR;
use serde::Deserialize;

use crate::error::{CommandError, CommandResult};

/// What the admin is reading.
struct Session {
    server: String,
    candidate: Candidate,
    files: Vec<(Hash, u64)>,
}

#[derive(Default)]
pub struct PendingErasure(Mutex<Option<Session>>);

impl PendingErasure {
    fn replace(&self, session: Option<Session>) -> Option<Session> {
        let mut pending = self.0.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::replace(&mut pending, session)
    }
}

/// The archived projects whose content can be deleted.
#[tauri::command]
pub async fn erase_list(server: String) -> CommandResult<Vec<Candidate>> {
    Ok(look(&server, None).await?.projects)
}

/// Reads what would be deleted of one project, for the admin to confirm.
#[tauri::command]
pub async fn erase_prepare(
    pending: tauri::State<'_, PendingErasure>,
    server: String,
    project: String,
) -> CommandResult<Candidate> {
    pending.replace(None);
    let answer = look(&server, Some(project.clone())).await?;
    let (candidate, files) = proposal(answer, &project)?;
    let list: HashSet<_> = files.iter().map(|(hash, _)| *hash).collect();
    tokio::task::spawn_blocking(move || check_here(banc_platform::volume::path(), &project, &list))
        .await
        .map_err(|e| CommandError::new("internal", e))??;
    pending.replace(Some(Session {
        server,
        candidate: candidate.clone(),
        files,
    }));
    Ok(candidate)
}

/// Signs what the admin has just read, and sends it.
#[tauri::command]
pub async fn erase_confirm(
    pending: tauri::State<'_, PendingErasure>,
    typed: String,
) -> CommandResult<()> {
    let session = pending
        .replace(None)
        .ok_or_else(|| CommandError::new("no_pending_erasure", "read the project first"))?;
    if !same_name(&typed, &session.candidate.name) {
        // Still on the screen: the admin types it again.
        pending.replace(Some(session));
        return Err(CommandError::new(
            "wrong_project_name",
            "the name typed is not the project's",
        ));
    }
    let signed = sign(&crate::admin::held()?, &session, crate::server::now()?)?;
    crate::server::post(&format!("{}{ORDER_PATH}", session.server), &signed).await?;
    tracing::info!(name: "project_erased", files = session.files.len(), "content of an archived project deleted");
    Ok(())
}

/// The admin decided not to.
#[tauri::command]
pub fn erase_cancel(pending: tauri::State<'_, PendingErasure>) {
    pending.replace(None);
}

async fn look(server: &str, project: Option<String>) -> CommandResult<Look> {
    let request = LookRequest::signed(&crate::admin::held()?, project, crate::server::now()?);
    crate::server::post(&format!("{server}{LOOK_PATH}"), &request)
        .await?
        .json()
        .await
        .map_err(|e| CommandError::new("internal", e))
}

/// The one project that was asked, and a list that matches what is shown.
fn proposal(answer: Look, project: &str) -> CommandResult<(Candidate, Vec<(Hash, u64)>)> {
    let Look { projects, files } = answer;
    let candidate = projects
        .into_iter()
        .find(|candidate| candidate.project == project)
        .ok_or_else(|| CommandError::new("project_moved", "the project is not archived"))?;
    let bytes = files
        .iter()
        .fold(0_u64, |sum, (_, size)| sum.saturating_add(*size));
    if candidate.files != files.len() as u64 || candidate.bytes != bytes {
        return Err(CommandError::new(
            "erase_changed",
            "the list is not the one announced",
        ));
    }
    Ok((candidate, files))
}

fn same_name(typed: &str, name: &str) -> bool {
    typed.trim() == name.trim()
}

fn sign(key: &SecretKey, session: &Session, at: i64) -> CommandResult<SignedOrder> {
    let order = Order::new(
        session.candidate.project.clone(),
        session.candidate.name.clone(),
        &session.files,
        at,
    );
    SignedOrder::sign(key, &order).map_err(|e| CommandError::new("internal", e))
}

/// What the synchronization remembers of a project (`banc_agent::project`).
#[derive(Deserialize)]
struct Index {
    uid: String,
    #[serde(default)]
    team: std::collections::BTreeMap<String, Content>,
    #[serde(default)]
    here: std::collections::BTreeMap<String, Content>,
}

#[derive(Deserialize)]
struct Content {
    hash: Hash,
}

/// The server could list the files of another project, by mistake or on
/// purpose. This workstation knows the content of the projects it
/// synchronizes: none of them may be in the list.
fn check_here(volume: &Path, project: &str, list: &HashSet<Hash>) -> CommandResult<()> {
    if !banc_platform::volume::is_present(volume) {
        return Ok(());
    }
    let folders = std::fs::read_dir(volume).map_err(|e| CommandError::new("project_disk", e))?;
    for folder in folders.flatten() {
        let file = folder.path().join(LOCAL_DIR).join("index.json");
        let Some(index) = std::fs::read(file)
            .ok()
            .and_then(|json| serde_json::from_slice::<Index>(&json).ok())
        else {
            continue;
        };
        let mut known = index.team.values().chain(index.here.values());
        if index.uid != project && known.any(|content| list.contains(&content.hash)) {
            return Err(CommandError::new(
                "erase_used_here",
                folder.file_name().to_string_lossy(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(files: u64, bytes: u64) -> Candidate {
        Candidate {
            project: "uid-1".to_owned(),
            name: "Film".to_owned(),
            title: Some("Le film".to_owned()),
            archived_at: 5,
            files,
            bytes,
            shared: 1,
        }
    }

    fn files() -> Vec<(Hash, u64)> {
        vec![(Hash::of(b"a"), 1), (Hash::of(b"b"), 20)]
    }

    #[test]
    fn only_a_list_that_matches_what_is_shown_is_kept() {
        let look = |candidate, files| Look {
            projects: vec![candidate],
            files,
        };
        let kept = proposal(look(candidate(2, 21), files()), "uid-1").unwrap();
        assert_eq!(kept.1, files());
        let code = |look, uid: &str| proposal(look, uid).unwrap_err().code;
        assert_eq!(
            code(look(candidate(1, 21), files()), "uid-1"),
            "erase_changed"
        );
        assert_eq!(
            code(look(candidate(2, 1), files()), "uid-1"),
            "erase_changed"
        );
        assert_eq!(
            code(look(candidate(2, 21), files()), "uid-2"),
            "project_moved"
        );
    }

    #[test]
    fn the_order_is_the_list_that_was_read() {
        let key = SecretKey::from_bytes(&[3; 32]);
        let session = Session {
            server: String::new(),
            candidate: candidate(2, 21),
            files: files(),
        };
        let order = sign(&key, &session, 9)
            .unwrap()
            .open(&key.public())
            .unwrap();
        assert!(order.lists(&files()));
        assert_eq!(
            (order.project.as_str(), order.name.as_str()),
            ("uid-1", "Film")
        );
        assert_eq!(order.at, 9);
    }

    #[test]
    fn the_name_is_typed_exactly() {
        assert!(same_name(" Film ", "Film"));
        assert!(!same_name("film", "Film"));
        assert!(!same_name("", "Film"));
    }

    #[test]
    fn a_file_of_another_project_here_stops_everything() {
        let volume = tempfile::tempdir().unwrap();
        let index = |name: &str, uid: &str, content: &[u8], list: &str| {
            let private = volume.path().join(name).join(LOCAL_DIR);
            std::fs::create_dir_all(&private).unwrap();
            let mut json = serde_json::json!({ "uid": uid, "change": 1, "team": {}, "here": {} });
            json[list]["Audio/a.wav"] =
                serde_json::json!({ "hash": Hash::of(content), "revision": 1, "size": 1 });
            std::fs::write(private.join("index.json"), json.to_string()).unwrap();
        };
        let list: HashSet<_> = files().into_iter().map(|(hash, _)| hash).collect();
        let check = || check_here(volume.path(), "uid-1", &list);

        index("Film", "uid-1", b"a", "team");
        index("Clip", "uid-2", b"other", "team");
        check().unwrap();
        for part in ["team", "here"] {
            index("Clip", "uid-2", b"b", part);
            let error = check().unwrap_err();
            assert_eq!(error.code, "erase_used_here");
            assert_eq!(error.message, "Clip");
        }
        // Without a volume, there is nothing to compare with.
        check_here(&volume.path().join("absent"), "uid-1", &list).unwrap();
    }
}
