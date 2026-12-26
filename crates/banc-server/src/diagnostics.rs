//! Bounded, replay-safe diagnostic journal, distinct from the audit trail.
//! The producing machine and receipt time are always supplied by this server.

use std::sync::Arc;

use banc_platform::logging::capture::{Receiver, Record};
use banc_proto::diagnostics::{self, Component, Event, Level, BATCH};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::state::AppState;
use crate::store::{self, Result};

const KEEP: i64 = 14 * 86400;
const PER_PRODUCER: i64 = 2_000;
const TOTAL: i64 = 10_000;

pub fn append(db: &mut Connection, producer: i64, records: &[Record], now: i64) -> Result<()> {
    let tx = db.transaction()?;
    {
        let mut insert = tx.prepare_cached(
            "INSERT INTO diagnostics(received_at, producer, machine_id, component, level, run, seq, event)
             VALUES (?1, ?2, ?3, json_extract(?4, '$.component'), json_extract(?4, '$.level'), ?5, ?6, ?4)
             ON CONFLICT(producer, component, run, seq) DO NOTHING"
        )?;
        for Record { machine, event } in records {
            insert.execute(params![
                now,
                producer,
                machine,
                serde_json::to_string(event)?,
                event.run,
                event.seq
            ])?;
        }
    }
    tx.execute(
        "DELETE FROM diagnostics WHERE received_at < ?1",
        [now.saturating_sub(KEEP)],
    )?;
    tx.execute(
        "DELETE FROM diagnostics WHERE producer = ?1 AND id <=
        (SELECT id FROM diagnostics WHERE producer = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
        params![producer, PER_PRODUCER],
    )?;
    tx.execute(
        "DELETE FROM diagnostics WHERE id <=
        (SELECT id FROM diagnostics ORDER BY id DESC LIMIT 1 OFFSET ?1)",
        [TOTAL],
    )?;
    tx.commit()?;
    Ok(())
}

/// Drain after shutdown too. Never report failures through the same sink.
pub async fn collect(state: Arc<AppState>, mut rx: Receiver, mut shutdown: oneshot::Receiver<()>) {
    let mut batch = Vec::new();
    let mut stopping = false;
    loop {
        tokio::select! {
            _ = &mut shutdown, if !stopping => {
                rx.close();
                stopping = true;
            }
            n = rx.recv_many(&mut batch, BATCH) => {
                if n == 0 { break; }
                if let Err(error) = append(&mut state.db(), 0, &batch, state.now()) {
                    tracing::error!(target: "diagnostic_store", "saving server diagnostics: {error}");
                }
                batch.clear();
            }
        }
    }
}

#[derive(Default, Deserialize)]
pub struct Filter {
    pub machine_id: Option<i64>,
    pub component: Option<Component>,
    pub level: Option<Level>,
    pub before: Option<i64>,
    #[serde(default)]
    pub export: bool,
}

#[derive(Serialize)]
pub struct Row {
    pub id: i64,
    pub machine_id: Option<i64>,
    pub received_at: i64,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Serialize)]
pub struct Journal {
    pub format: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_revision: Option<&'static str>,
    pub generated_at: i64,
    pub events: Vec<Row>,
    pub more: bool,
    pub storage: crate::catalog::Summary,
    #[serde(skip_serializing_if = "Option::is_none")]
    machines: Option<Vec<serde_json::Value>>,
}

/// The commit this server was built from, when a workflow built it.
pub(crate) fn server_revision() -> Option<&'static str> {
    option_env!("BANC_REVISION").and_then(revision)
}

fn revision(value: &str) -> Option<&str> {
    (value.len() == 40 && value.bytes().all(|c| c.is_ascii_hexdigit())).then_some(value)
}

pub fn read(state: &AppState, filter: &Filter) -> Result<Journal> {
    query(state.db(), state.now(), filter, Some(&state.connections))
}

/// Local recovery path when the reverse proxy or web admin is down. Opening
/// read-only prevents implicit creation, migrations and server startup.
pub fn export(path: &std::path::Path, now: i64) -> Result<Journal> {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let snapshot = db.unchecked_transaction()?;
    query(
        snapshot,
        now,
        &Filter {
            export: true,
            ..Filter::default()
        },
        None,
    )
}

fn query(
    db: impl std::ops::Deref<Target = Connection>,
    now: i64,
    filter: &Filter,
    live: Option<&crate::control::Registry>,
) -> Result<Journal> {
    let limit = if filter.export { TOTAL } else { 100 };
    let (rows, storage, snapshot) = {
        let mut query = db.prepare_cached(
            "SELECT id, machine_id, received_at, event FROM diagnostics
             WHERE received_at >= ?1 AND (?2 IS NULL OR machine_id = ?2)
             AND (?3 IS NULL OR component = ?3) AND (?4 IS NULL OR level = ?4)
             AND (?5 IS NULL OR id < ?5) ORDER BY id DESC LIMIT ?6",
        )?;
        let rows = query
            .query_map(
                params![
                    now.saturating_sub(KEEP),
                    filter.machine_id,
                    serde_json::to_value(filter.component)?.as_str(),
                    serde_json::to_value(filter.level)?.as_str(),
                    filter.before,
                    limit + 1,
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let snapshot = if filter.export {
            Some((store::list_machines(&db)?, store::machine_packages(&db)?))
        } else {
            None
        };
        (rows, crate::catalog::summary(&db)?, snapshot)
    };
    drop(db);
    let more = rows.len() > limit as usize;
    let events = rows
        .into_iter()
        .take(limit as usize)
        .map(|(id, machine_id, received_at, json)| {
            Ok(Row {
                id,
                machine_id,
                received_at,
                event: serde_json::from_str(&json)?,
            })
        })
        .collect::<Result<_>>()?;

    // Explicit projection only. Neither MachineRow nor WorkstationReport
    // may be serialized wholesale: both contain user-provided strings.
    let machines = snapshot.map(|(machines, reports)| machines.into_iter()
        .filter(|m| filter.machine_id.is_none_or(|id| id == m.id))
        .map(|m| {
            let report = reports.iter().find(|r| r.machine_id == m.id).map(|r| &r.report);
            let packages = report.map(|r| r.packages.iter().map(|p| serde_json::json!({
                "item": diagnostics::item_tag(p.id.as_bytes()), "state": p.state,
            })).collect::<Vec<_>>());
            let resolve = m.resolve.as_ref().and_then(|r| {
                let v = &r.version;
                (v.len() <= 24 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.')).then_some(v)
            });
            serde_json::json!({
                "id": m.id, "role": m.role, "os": m.os,
                "build": diagnostics::build(&m.agent_version), "resolve": resolve,
                "online": live.map(|registry| m.public_key.parse().is_ok_and(|key| registry.is_connected(&key))),
                "revoked": m.revoked_at.is_some(), "last_seen_at": m.last_seen_at,
                "manifest": report.and_then(|r| r.manifest_version),
                "refused": report.is_some_and(|r| r.refused.is_some()),
                "resolve_mismatch": report.is_some_and(|r| r.resolve_mismatch), "packages": packages,
            })
        }).collect());
    Ok(Journal {
        format: 1,
        server_revision: server_revision(),
        generated_at: now,
        events,
        more,
        storage,
        machines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_full_commit_id_identifies_the_exporting_build() {
        let id = "1234567890abcdef1234567890abcdef12345678";
        assert_eq!(revision(id), Some(id));
        assert_eq!(revision("local"), None);
        assert_eq!(revision(&"x".repeat(40)), None);
    }

    #[test]
    fn retention_is_bounded_even_with_duplicates_and_a_bad_client_clock() {
        let mut db = crate::db::open_in_memory().unwrap();
        let event: Event = serde_json::from_str(
            r#"{"component":"server","level":"debug","code":"connected",
            "build":[1,2,3],"line":21,"at_ms":9999999999999,"run":1,"seq":0,"dropped":0}"#,
        )
        .unwrap();
        let records = (0..PER_PRODUCER as u32 + 3)
            .map(|seq| Record {
                machine: None,
                event: Event { seq, ..event },
            })
            .collect::<Vec<_>>();
        append(&mut db, 0, &records, 1).unwrap();
        append(&mut db, 0, &records[3..], 2).unwrap();
        let range = db
            .query_row(
                "SELECT count(*), min(seq), max(received_at) FROM diagnostics",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(range, (PER_PRODUCER, 3, 1));
        append(&mut db, 0, &records[0..1], KEEP + 2).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM diagnostics", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn an_offline_export_never_creates_a_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.sqlite");
        assert!(export(&path, 1).is_err());
        assert!(!path.exists());
    }
}
