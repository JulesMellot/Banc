//! Reads and writes of the server database.
//!
//! Every function takes the current time as a parameter (Unix seconds), so
//! that tests decide what time it is. Functions that change several rows run
//! in a transaction.

use std::str::FromStr;

use banc_proto::keys::PublicKey;
use banc_proto::machine::{Inventory, MachineRole, Os, PersonRole, ResolveInstall};
use banc_proto::manifest::{
    Limits, Manifest, NextResolve, Package, RequiredResolve, SignedManifest,
};
use banc_proto::packages::WorkstationReport;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

/// Lifetime of an invitation (section 2 of the plan).
pub const INVITE_LIFETIME_SECS: i64 = 7 * 24 * 3600;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("SQLite error")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON error")]
    Json(#[from] serde_json::Error),
    #[error("random number generator: {0}")]
    Random(String),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Who did something, for the audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    Server,
    Admin(i64),
    Machine(i64),
}

impl Actor {
    fn label(self) -> String {
        match self {
            Self::Server => "server".to_owned(),
            Self::Admin(id) => format!("admin:{id}"),
            Self::Machine(id) => format!("machine:{id}"),
        }
    }
}

/// Writes a line to the audit log.
pub fn log_event(
    conn: &Connection,
    now: i64,
    actor: Actor,
    kind: &str,
    machine_id: Option<i64>,
    detail: &serde_json::Value,
) -> Result<()> {
    conn.execute(
        "INSERT INTO events (at, actor, kind, machine_id, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![now, actor.label(), kind, machine_id, detail.to_string()],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- admins

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Admin {
    pub id: i64,
    pub name: String,
}

pub fn admin_count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM admins", [], |row| row.get(0))?)
}

/// Creates an admin. `None` if the name is taken.
pub fn create_admin(
    conn: &Connection,
    name: &str,
    password_hash: &str,
    now: i64,
) -> Result<Option<i64>> {
    let inserted = conn.execute(
        "INSERT INTO admins (name, password_hash, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (name) DO NOTHING",
        params![name, password_hash, now],
    )?;
    if inserted == 0 {
        return Ok(None);
    }
    let id = conn.last_insert_rowid();
    log_event(
        conn,
        now,
        Actor::Admin(id),
        "admin_created",
        None,
        &serde_json::json!({ "name": name }),
    )?;
    Ok(Some(id))
}

/// Every admin, by name.
pub fn admins(conn: &Connection) -> Result<Vec<Admin>> {
    let mut statement = conn.prepare("SELECT id, name FROM admins ORDER BY name")?;
    let rows = statement.query_map([], |row| {
        Ok(Admin {
            id: row.get(0)?,
            name: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Replaces an admin's password from the server's command line, and closes
/// their sessions: whoever knew the old password is out. The second factor
/// goes too, since the admin may have lost it. `reset_hash` is only for a
/// password that nobody can guess, see [`is_reset_password`].
pub fn reset_admin_password(
    conn: &mut Connection,
    admin: &Admin,
    password_hash: &str,
    reset_hash: Option<&[u8; 32]>,
    now: i64,
) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE admins SET password_hash = ?2, reset_hash = ?3 WHERE id = ?1",
        params![admin.id, password_hash, reset_hash],
    )?;
    crate::totp::remove(&tx, admin.id)?;
    tx.execute("DELETE FROM admin_browsers WHERE admin_id = ?1", [admin.id])?;
    tx.execute("DELETE FROM admin_sessions WHERE admin_id = ?1", [admin.id])?;
    log_event(
        &tx,
        now,
        Actor::Server,
        "admin_password_reset",
        None,
        &serde_json::json!({ "name": admin.name }),
    )?;
    tx.commit()?;
    Ok(())
}

/// Replaces the password of an admin who has just proved that they know it.
/// `false`: `old_hash` or `session` went meanwhile, and nothing changes. Only
/// this session stays, and every known browser is forgotten: whoever knew the
/// old password keeps neither.
pub fn change_admin_password(
    conn: &mut Connection,
    admin_id: i64,
    old_hash: &str,
    new_hash: &str,
    session: &[u8; 32],
    now: i64,
) -> Result<bool> {
    let tx = conn.transaction()?;
    let changed = tx.execute(
        "UPDATE admins SET password_hash = ?3, reset_hash = NULL
         WHERE id = ?1 AND password_hash = ?2 AND EXISTS (
             SELECT 1 FROM admin_sessions WHERE token_hash = ?4 AND admin_id = ?1)",
        params![admin_id, old_hash, new_hash, session],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    tx.execute("DELETE FROM admin_browsers WHERE admin_id = ?1", [admin_id])?;
    tx.execute(
        "DELETE FROM admin_sessions WHERE admin_id = ?1 AND token_hash <> ?2",
        params![admin_id, session],
    )?;
    log_event(
        &tx,
        now,
        Actor::Admin(admin_id),
        "admin_password_changed",
        None,
        &serde_json::json!({}),
    )?;
    tx.commit()?;
    Ok(true)
}

/// The admin and their password hash.
pub fn admin_by_name(conn: &Connection, name: &str) -> Result<Option<(Admin, String)>> {
    Ok(conn
        .query_row(
            "SELECT id, name, password_hash FROM admins WHERE name = ?1",
            [name],
            |row| {
                Ok((
                    Admin {
                        id: row.get(0)?,
                        name: row.get(1)?,
                    },
                    row.get(2)?,
                ))
            },
        )
        .optional()?)
}

/// Whether this is the password `--reset-password` printed, while the account
/// has no second factor. Its 120 random bits cannot be guessed, but it must
/// not open the way to guessing codes.
pub fn is_reset_password(conn: &Connection, admin_id: i64, password: &str) -> Result<bool> {
    let hash: Option<[u8; 32]> = conn
        .query_row(
            "SELECT reset_hash FROM admins WHERE id = ?1 AND NOT EXISTS (
                 SELECT 1 FROM admin_totp WHERE admin_id = ?1 AND enabled_at IS NOT NULL)",
            [admin_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    // `blake3::Hash` compares in constant time.
    Ok(hash.is_some_and(|hash| blake3::hash(password.as_bytes()) == hash))
}

/// How long a browser that signed in stays known: the longest cookie
/// browsers accept.
pub const BROWSER_LIFETIME_SECS: i64 = 400 * 24 * 3600;
/// Browsers kept per admin, the most recently used.
const MAX_BROWSERS: i64 = 20;

pub fn knows_browser(conn: &Connection, admin_id: i64, token_hash: &[u8; 32]) -> Result<bool> {
    let query = "SELECT count(*) FROM admin_browsers WHERE admin_id = ?1 AND token_hash = ?2";
    let count: i64 = conn.query_row(query, params![admin_id, token_hash], |row| row.get(0))?;
    Ok(count > 0)
}

pub fn remember_browser(
    conn: &Connection,
    admin_id: i64,
    token_hash: &[u8; 32],
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO admin_browsers (token_hash, admin_id, used_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (token_hash) DO UPDATE SET used_at = ?3",
        params![token_hash, admin_id, now],
    )?;
    conn.execute(
        "DELETE FROM admin_browsers WHERE admin_id = ?1 AND (used_at < ?2 OR token_hash NOT IN (
             SELECT token_hash FROM admin_browsers WHERE admin_id = ?1
             ORDER BY used_at DESC LIMIT ?3))",
        params![admin_id, now - BROWSER_LIFETIME_SECS, MAX_BROWSERS],
    )?;
    Ok(())
}

pub fn create_session(
    conn: &Connection,
    token_hash: &[u8; 32],
    admin_id: i64,
    now: i64,
    expires_at: i64,
) -> Result<()> {
    // Expired sessions are cleaned up here rather than by a timer: no
    // background activity on the server either.
    conn.execute("DELETE FROM admin_sessions WHERE expires_at <= ?1", [now])?;
    conn.execute(
        "INSERT INTO admin_sessions (token_hash, admin_id, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![token_hash, admin_id, now, expires_at],
    )?;
    Ok(())
}

/// The admin of a session still valid at `now`.
pub fn session_admin(conn: &Connection, token_hash: &[u8; 32], now: i64) -> Result<Option<Admin>> {
    Ok(conn
        .query_row(
            "SELECT admins.id, admins.name FROM admin_sessions
             JOIN admins ON admins.id = admin_sessions.admin_id
             WHERE token_hash = ?1 AND expires_at > ?2",
            params![token_hash, now],
            |row| {
                Ok(Admin {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            },
        )
        .optional()?)
}

pub fn delete_session(conn: &Connection, token_hash: &[u8; 32]) -> Result<()> {
    conn.execute(
        "DELETE FROM admin_sessions WHERE token_hash = ?1",
        [token_hash],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- public address

/// The public address learned from the first admin's request.
pub fn public_url(conn: &Connection) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT public_url FROM server_settings WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn set_public_url(conn: &Connection, url: &str, now: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO server_settings (id, public_url, updated_at) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET public_url = ?1, updated_at = ?2",
        params![url, now],
    )?;
    log_event(
        conn,
        now,
        Actor::Server,
        "public_url_learned",
        None,
        &serde_json::json!({ "public_url": url }),
    )
}

// ---------------------------------------------------------------- admin key

pub fn admin_key(conn: &Connection) -> Result<Option<PublicKey>> {
    let bytes: Option<Vec<u8>> = conn
        .query_row(
            "SELECT admin_public_key FROM team WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(bytes.as_deref().and_then(public_key))
}

/// Registers the team's admin key. Pending invitations made for another key
/// stop working: their link carries the old fingerprint.
pub fn set_admin_key(
    conn: &mut Connection,
    key: &PublicKey,
    admin_id: i64,
    now: i64,
) -> Result<()> {
    let tx = conn.transaction()?;
    let previous = admin_key(&tx)?;
    tx.execute(
        "INSERT INTO team (id, admin_public_key, updated_at) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET admin_public_key = ?1, updated_at = ?2",
        params![key.as_bytes(), now],
    )?;
    let detail = serde_json::json!({
        "public_key": key.to_string(),
        "previous": previous.map(|key| key.to_string()),
    });
    log_event(
        &tx,
        now,
        Actor::Admin(admin_id),
        "admin_key_set",
        None,
        &detail,
    )?;
    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------- invitations

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InviteStatus {
    Pending,
    Used,
    Expired,
    Revoked,
    /// Made for an admin key that has since been replaced.
    Obsolete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InviteRow {
    pub id: i64,
    pub user_name: String,
    pub person_role: PersonRole,
    pub machine_role: MachineRole,
    pub created_at: i64,
    pub expires_at: i64,
    pub used_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub machine_id: Option<i64>,
    pub status: InviteStatus,
}

/// Status of an invitation at `now`. A used or revoked invitation keeps that
/// status after its expiry date.
pub fn invite_status(
    used_at: Option<i64>,
    revoked_at: Option<i64>,
    expires_at: i64,
    made_for_current_key: bool,
    now: i64,
) -> InviteStatus {
    if used_at.is_some() {
        InviteStatus::Used
    } else if revoked_at.is_some() {
        InviteStatus::Revoked
    } else if now >= expires_at {
        InviteStatus::Expired
    } else if !made_for_current_key {
        InviteStatus::Obsolete
    } else {
        InviteStatus::Pending
    }
}

pub struct NewInvite<'a> {
    pub token_hash: &'a [u8; 32],
    pub user_name: &'a str,
    pub person_role: PersonRole,
    pub machine_role: MachineRole,
    pub admin_key: &'a PublicKey,
    pub created_by: i64,
}

pub fn create_invite(conn: &Connection, invite: &NewInvite<'_>, now: i64) -> Result<InviteRow> {
    let expires_at = now + INVITE_LIFETIME_SECS;
    conn.execute(
        "INSERT INTO invites (token_hash, user_name, person_role, machine_role,
                              admin_public_key, created_by, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            invite.token_hash,
            invite.user_name,
            invite.person_role.as_str(),
            invite.machine_role.as_str(),
            invite.admin_key.as_bytes(),
            invite.created_by,
            now,
            expires_at
        ],
    )?;
    let id = conn.last_insert_rowid();
    let detail = serde_json::json!({
        "invite_id": id,
        "user_name": invite.user_name,
        "person_role": invite.person_role,
        "machine_role": invite.machine_role,
    });
    log_event(
        conn,
        now,
        Actor::Admin(invite.created_by),
        "invite_created",
        None,
        &detail,
    )?;
    Ok(InviteRow {
        id,
        user_name: invite.user_name.to_owned(),
        person_role: invite.person_role,
        machine_role: invite.machine_role,
        created_at: now,
        expires_at,
        used_at: None,
        revoked_at: None,
        machine_id: None,
        status: InviteStatus::Pending,
    })
}

/// All invitations, most recent first.
pub fn list_invites(conn: &Connection, now: i64) -> Result<Vec<InviteRow>> {
    let current = admin_key(conn)?;
    let mut statement = conn.prepare(
        "SELECT id, user_name, person_role, machine_role, created_at, expires_at,
                used_at, revoked_at, machine_id, admin_public_key
         FROM invites ORDER BY created_at DESC, id DESC",
    )?;
    let rows = statement.query_map([], |row| {
        let used_at = row.get(6)?;
        let revoked_at = row.get(7)?;
        let expires_at = row.get(5)?;
        let key: Vec<u8> = row.get(9)?;
        let made_for_current_key = current.is_some_and(|current| current.as_bytes()[..] == key[..]);
        Ok(InviteRow {
            id: row.get(0)?,
            user_name: row.get(1)?,
            person_role: parse(row, 2)?,
            machine_role: parse(row, 3)?,
            created_at: row.get(4)?,
            expires_at,
            used_at,
            revoked_at,
            machine_id: row.get(8)?,
            status: invite_status(used_at, revoked_at, expires_at, made_for_current_key, now),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Revokes a pending invitation. `false` if it does not exist or can no
/// longer be used anyway.
pub fn revoke_invite(conn: &Connection, id: i64, admin_id: i64, now: i64) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE invites SET revoked_at = ?2
         WHERE id = ?1 AND used_at IS NULL AND revoked_at IS NULL",
        params![id, now],
    )?;
    if changed > 0 {
        let detail = serde_json::json!({ "invite_id": id });
        log_event(
            conn,
            now,
            Actor::Admin(admin_id),
            "invite_revoked",
            None,
            &detail,
        )?;
    }
    Ok(changed > 0)
}

// ---------------------------------------------------------------- enrollment

/// Why an enrollment is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EnrollRefusal {
    #[error("unknown invitation")]
    UnknownInvite,
    #[error("invitation already used")]
    InviteUsed,
    #[error("invitation revoked")]
    InviteRevoked,
    #[error("invitation expired")]
    InviteExpired,
    #[error("the admin key changed since the invitation was made, ask for a new one")]
    AdminKeyChanged,
    #[error("this machine key is already enrolled")]
    KeyAlreadyEnrolled,
}

#[derive(Debug, thiserror::Error)]
pub enum EnrollError {
    #[error(transparent)]
    Refused(#[from] EnrollRefusal),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<rusqlite::Error> for EnrollError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error.into())
    }
}

/// What the machine declares when it enrolls.
pub struct NewMachine<'a> {
    pub public_key: &'a PublicKey,
    pub name: &'a str,
    pub os: Os,
    pub arch: &'a str,
    pub agent_version: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrolled {
    pub machine_id: i64,
    pub machine_role: MachineRole,
    pub person_role: PersonRole,
    pub admin_key: PublicKey,
}

/// Consumes an invitation and records the machine, atomically: a token can
/// only ever produce one machine.
pub fn enroll(
    conn: &mut Connection,
    token_hash: &[u8; 32],
    machine: &NewMachine<'_>,
    now: i64,
) -> Result<Enrolled, EnrollError> {
    let tx = conn.transaction()?;
    let invite = tx
        .query_row(
            "SELECT id, user_name, person_role, machine_role, admin_public_key,
                    expires_at, used_at, revoked_at
             FROM invites WHERE token_hash = ?1",
            [token_hash],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    parse::<PersonRole>(row, 2)?,
                    parse::<MachineRole>(row, 3)?,
                    row.get::<_, Vec<u8>>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                ))
            },
        )
        .optional()?;
    let Some((
        invite_id,
        user_name,
        person_role,
        machine_role,
        invite_key,
        expires_at,
        used_at,
        revoked_at,
    )) = invite
    else {
        return Err(EnrollRefusal::UnknownInvite.into());
    };
    let current_key = admin_key(&tx)?;
    let made_for_current_key =
        current_key.is_some_and(|current| current.as_bytes()[..] == invite_key[..]);
    match invite_status(used_at, revoked_at, expires_at, made_for_current_key, now) {
        InviteStatus::Pending => {}
        InviteStatus::Used => return Err(EnrollRefusal::InviteUsed.into()),
        InviteStatus::Revoked => return Err(EnrollRefusal::InviteRevoked.into()),
        InviteStatus::Expired => return Err(EnrollRefusal::InviteExpired.into()),
        InviteStatus::Obsolete => return Err(EnrollRefusal::AdminKeyChanged.into()),
    }
    let Some(admin_key) = current_key else {
        return Err(EnrollRefusal::AdminKeyChanged.into());
    };

    // A revoked key stays refused: a machine that comes back enrolls with a
    // new key.
    let key_known: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM machines WHERE public_key = ?1)",
        [machine.public_key.as_bytes()],
        |row| row.get(0),
    )?;
    if key_known {
        return Err(EnrollRefusal::KeyAlreadyEnrolled.into());
    }

    tx.execute(
        "INSERT INTO machines (name, public_key, os, arch, role, user_name, person_role,
                               enrolled_at, agent_version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            machine.name,
            machine.public_key.as_bytes(),
            machine.os.as_str(),
            machine.arch,
            machine_role.as_str(),
            user_name,
            person_role.as_str(),
            now,
            machine.agent_version
        ],
    )?;
    let machine_id = tx.last_insert_rowid();
    tx.execute(
        "UPDATE invites SET used_at = ?2, machine_id = ?3 WHERE id = ?1",
        params![invite_id, now, machine_id],
    )?;
    let detail = serde_json::json!({
        "invite_id": invite_id,
        "name": machine.name,
        "os": machine.os,
        "arch": machine.arch,
        "public_key": machine.public_key.to_string(),
    });
    log_event(
        &tx,
        now,
        Actor::Machine(machine_id),
        "machine_enrolled",
        Some(machine_id),
        &detail,
    )?;
    tx.commit()?;
    Ok(Enrolled {
        machine_id,
        machine_role,
        person_role,
        admin_key,
    })
}

// ---------------------------------------------------------------- machines

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineRow {
    pub id: i64,
    pub name: String,
    pub public_key: String,
    pub os: Os,
    pub arch: String,
    pub role: MachineRole,
    pub user_name: String,
    pub person_role: PersonRole,
    pub enrolled_at: i64,
    pub last_seen_at: Option<i64>,
    pub agent_version: String,
    pub os_version: Option<String>,
    pub hostname: Option<String>,
    pub resolve: Option<ResolveInstall>,
    pub revoked_at: Option<i64>,
    /// Its Banc knows [`banc_proto::folders::Layout::Numbered`].
    pub numbered_folders: bool,
}

impl MachineRow {
    /// The workstation of a camera assistant: it brings rushes, and has no
    /// part in what happens in Resolve.
    pub fn is_camera(&self) -> bool {
        self.role == MachineRole::Workstation && self.person_role == PersonRole::Camera
    }
}

const MACHINE_COLUMNS: &str = "id, name, public_key, os, arch, role, user_name, person_role,
    enrolled_at, last_seen_at, agent_version, os_version, hostname, resolve_edition,
    resolve_version, revoked_at, numbered_folders";

fn machine_row(row: &Row<'_>) -> rusqlite::Result<MachineRow> {
    let key: Vec<u8> = row.get(2)?;
    let edition: Option<String> = row.get(13)?;
    let version: Option<String> = row.get(14)?;
    let edition = edition
        .map(|edition| edition.parse().map_err(|e| conversion(13, e)))
        .transpose()?;
    let resolve = version.map(|version| ResolveInstall { edition, version });
    Ok(MachineRow {
        id: row.get(0)?,
        name: row.get(1)?,
        public_key: public_key(&key).map(|k| k.to_string()).unwrap_or_default(),
        os: parse(row, 3)?,
        arch: row.get(4)?,
        role: parse(row, 5)?,
        user_name: row.get(6)?,
        person_role: parse(row, 7)?,
        enrolled_at: row.get(8)?,
        last_seen_at: row.get(9)?,
        agent_version: row.get(10)?,
        os_version: row.get(11)?,
        hostname: row.get(12)?,
        resolve,
        revoked_at: row.get(15)?,
        numbered_folders: row.get(16)?,
    })
}

/// All machines, revoked ones included, by name.
pub fn list_machines(conn: &Connection) -> Result<Vec<MachineRow>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {MACHINE_COLUMNS} FROM machines ORDER BY name COLLATE NOCASE, id"
    ))?;
    let rows = statement.query_map([], machine_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The non-revoked machine with this key.
pub fn active_machine(conn: &Connection, key: &PublicKey) -> Result<Option<MachineRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {MACHINE_COLUMNS} FROM machines
                 WHERE public_key = ?1 AND revoked_at IS NULL"
            ),
            [key.as_bytes()],
            machine_row,
        )
        .optional()?)
}

/// The agent connected: records its version, what it knows and its inventory. Logs an event
/// when the Resolve version changes.
pub fn record_hello(
    conn: &mut Connection,
    machine_id: i64,
    (agent_version, numbered_folders): (&str, bool),
    inventory: &Inventory,
    now: i64,
) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE machines SET agent_version = ?2, last_seen_at = ?3, numbered_folders = ?4
         WHERE id = ?1",
        params![machine_id, agent_version, now, numbered_folders],
    )?;
    record_inventory(&tx, machine_id, inventory, now)?;
    tx.commit()?;
    Ok(())
}

/// A new inventory from a connected agent.
pub fn record_report(
    conn: &mut Connection,
    machine_id: i64,
    inventory: &Inventory,
    now: i64,
) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE machines SET last_seen_at = ?2 WHERE id = ?1",
        params![machine_id, now],
    )?;
    record_inventory(&tx, machine_id, inventory, now)?;
    tx.commit()?;
    Ok(())
}

fn record_inventory(
    conn: &Connection,
    machine_id: i64,
    inventory: &Inventory,
    now: i64,
) -> Result<()> {
    let previous: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT resolve_edition, resolve_version FROM machines WHERE id = ?1",
            [machine_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let edition = inventory
        .resolve
        .as_ref()
        .and_then(|r| r.edition)
        .map(|edition| edition.as_str());
    let version = inventory.resolve.as_ref().map(|r| r.version.as_str());
    conn.execute(
        "UPDATE machines SET os_version = ?2, hostname = ?3, resolve_edition = ?4,
                             resolve_version = ?5, last_report = ?6
         WHERE id = ?1",
        params![
            machine_id,
            inventory.os_version,
            inventory.hostname,
            edition,
            version,
            serde_json::to_string(inventory)?
        ],
    )?;
    if let Some((old_edition, old_version)) = previous {
        if old_edition.as_deref() != edition || old_version.as_deref() != version {
            let detail = serde_json::json!({
                "from": old_version,
                "to": version,
                "edition": edition,
            });
            log_event(
                conn,
                now,
                Actor::Machine(machine_id),
                "resolve_changed",
                Some(machine_id),
                &detail,
            )?;
        }
    }
    Ok(())
}

/// Heartbeat: the machine is alive.
pub fn touch_machine(conn: &Connection, machine_id: i64, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE machines SET last_seen_at = ?2 WHERE id = ?1",
        params![machine_id, now],
    )?;
    Ok(())
}

pub fn person_role(conn: &Connection, machine_id: i64) -> Result<Option<PersonRole>> {
    let query = "SELECT person_role FROM machines WHERE id = ?1";
    Ok(conn
        .query_row(query, [machine_id], |row| parse(row, 0))
        .optional()?)
}

/// Another role for the person of a workstation. `false` when there is no such
/// workstation in the team.
pub fn change_person_role(
    conn: &mut Connection,
    machine_id: i64,
    admin_id: i64,
    role: PersonRole,
    now: i64,
) -> Result<bool> {
    let tx = conn.transaction()?;
    let before: Option<String> = tx
        .query_row(
            "SELECT person_role FROM machines
             WHERE id = ?1 AND role = 'workstation' AND revoked_at IS NULL",
            [machine_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(before) = before else {
        return Ok(false);
    };
    if before != role.as_str() {
        tx.execute(
            "UPDATE machines SET person_role = ?2 WHERE id = ?1",
            params![machine_id, role.as_str()],
        )?;
        log_event(
            &tx,
            now,
            Actor::Admin(admin_id),
            "person_role_changed",
            Some(machine_id),
            &serde_json::json!({ "from": before, "to": role }),
        )?;
    }
    tx.commit()?;
    Ok(true)
}

/// Revokes a machine. Returns its key, to cut its connections, or `None` if
/// it does not exist or is already revoked.
pub fn revoke_machine(
    conn: &Connection,
    machine_id: i64,
    admin_id: i64,
    now: i64,
) -> Result<Option<PublicKey>> {
    let key: Option<Vec<u8>> = conn
        .query_row(
            "UPDATE machines SET revoked_at = ?2
             WHERE id = ?1 AND revoked_at IS NULL
             RETURNING public_key",
            params![machine_id, now],
            |row| row.get(0),
        )
        .optional()?;
    let Some(key) = key else {
        return Ok(None);
    };
    log_event(
        conn,
        now,
        Actor::Admin(admin_id),
        "machine_revoked",
        Some(machine_id),
        &serde_json::json!({}),
    )?;
    Ok(public_key(&key))
}

// ---------------------------------------------------------------- packages

/// A file of the package store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackageFileRow {
    pub blake3: String,
    pub name: String,
    pub size: u64,
    pub uploaded_at: i64,
}

/// SQLite integers are signed.
fn to_integer(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn from_integer(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn package_file_row(row: &Row<'_>) -> rusqlite::Result<PackageFileRow> {
    Ok(PackageFileRow {
        blake3: row.get(0)?,
        name: row.get(1)?,
        size: from_integer(row.get(2)?),
        uploaded_at: row.get(3)?,
    })
}

/// Records an uploaded file. The same content uploaded again keeps its row.
pub fn add_package_file(
    conn: &Connection,
    file: &PackageFileRow,
    admin_id: i64,
) -> Result<PackageFileRow> {
    conn.execute(
        "INSERT INTO package_files (blake3, name, size, uploaded_by, uploaded_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (blake3) DO NOTHING",
        params![
            file.blake3,
            file.name,
            to_integer(file.size),
            admin_id,
            file.uploaded_at
        ],
    )?;
    log_event(
        conn,
        file.uploaded_at,
        Actor::Admin(admin_id),
        "package_file_uploaded",
        None,
        &serde_json::json!({ "blake3": file.blake3, "name": file.name, "size": file.size }),
    )?;
    Ok(conn.query_row(
        "SELECT blake3, name, size, uploaded_at FROM package_files WHERE blake3 = ?1",
        [&file.blake3],
        package_file_row,
    )?)
}

pub fn list_package_files(conn: &Connection) -> Result<Vec<PackageFileRow>> {
    let mut statement = conn.prepare(
        "SELECT blake3, name, size, uploaded_at FROM package_files
         ORDER BY uploaded_at DESC, name",
    )?;
    let rows = statement.query_map([], package_file_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Forgets a file. The caller checked that no manifest uses it.
pub fn delete_package_file(conn: &Connection, blake3: &str, admin_id: i64, now: i64) -> Result<()> {
    let deleted = conn.execute("DELETE FROM package_files WHERE blake3 = ?1", [blake3])?;
    if deleted > 0 {
        log_event(
            conn,
            now,
            Actor::Admin(admin_id),
            "package_file_deleted",
            None,
            &serde_json::json!({ "blake3": blake3 }),
        )?;
    }
    Ok(())
}

/// The size of a stored file, `None` if the store does not have it.
pub fn package_file_size(conn: &Connection, blake3: &str) -> Result<Option<u64>> {
    Ok(conn
        .query_row(
            "SELECT size FROM package_files WHERE blake3 = ?1",
            [blake3],
            |row| row.get(0).map(from_integer),
        )
        .optional()?)
}

/// What the admin is preparing: a manifest without its version.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestDraft {
    #[serde(default)]
    pub resolve: Option<RequiredResolve>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve_next: Option<NextResolve>,
    #[serde(default)]
    pub packages: Vec<Package>,
    #[serde(default)]
    pub limits: Limits,
}

impl ManifestDraft {
    pub fn into_manifest(self, version: u64) -> Manifest {
        Manifest {
            version,
            resolve: self.resolve,
            resolve_next: self.resolve_next,
            packages: self.packages,
            limits: self.limits,
        }
    }
}

impl From<Manifest> for ManifestDraft {
    fn from(manifest: Manifest) -> Self {
        Self {
            resolve: manifest.resolve,
            resolve_next: manifest.resolve_next,
            packages: manifest.packages,
            limits: manifest.limits,
        }
    }
}

/// A manifest as the server keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedManifest {
    pub version: u64,
    pub signed: SignedManifest,
    pub published_at: i64,
}

/// The manifest that applies, `None` before the first publication.
pub fn latest_manifest(conn: &Connection) -> Result<Option<PublishedManifest>> {
    let row: Option<(i64, String, String, i64)> = conn
        .query_row(
            "SELECT version, payload, signature, published_at FROM manifests
             ORDER BY version DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    row.map(|(version, payload, signature, published_at)| {
        Ok(PublishedManifest {
            version: from_integer(version),
            signed: SignedManifest {
                payload,
                signature: serde_json::from_str(&signature)?,
            },
            published_at,
        })
    })
    .transpose()
}

/// Records a signed manifest, checked by the caller. The draft it came from
/// is finished.
pub fn publish_manifest(
    conn: &mut Connection,
    version: u64,
    signed: &SignedManifest,
    admin_id: Option<i64>,
    now: i64,
) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO manifests (version, payload, signature, published_by, published_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            to_integer(version),
            signed.payload,
            serde_json::to_string(&signed.signature)?,
            admin_id,
            now
        ],
    )?;
    tx.execute("DELETE FROM manifest_draft", [])?;
    log_event(
        &tx,
        now,
        // Without a session, the admin key is what vouches for it.
        admin_id.map_or(Actor::Server, Actor::Admin),
        "manifest_published",
        None,
        &serde_json::json!({ "version": version }),
    )?;
    tx.commit()?;
    Ok(())
}

pub fn manifest_draft(conn: &Connection) -> Result<Option<ManifestDraft>> {
    let content: Option<String> = conn
        .query_row("SELECT content FROM manifest_draft", [], |row| row.get(0))
        .optional()?;
    Ok(content
        .map(|content| serde_json::from_str(&content))
        .transpose()?)
}

pub fn save_manifest_draft(
    conn: &Connection,
    draft: &ManifestDraft,
    admin_id: i64,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO manifest_draft (id, content, updated_by, updated_at)
         VALUES (1, ?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET content = ?1, updated_by = ?2, updated_at = ?3",
        params![serde_json::to_string(draft)?, admin_id, now],
    )?;
    Ok(())
}

/// A workstation's latest report.
pub fn record_packages(
    conn: &Connection,
    machine_id: i64,
    report: &WorkstationReport,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO machine_packages (machine_id, report, reported_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (machine_id) DO UPDATE SET report = ?2, reported_at = ?3",
        params![machine_id, serde_json::to_string(report)?, now],
    )?;
    conn.execute(
        "UPDATE machines SET last_seen_at = ?2 WHERE id = ?1",
        params![machine_id, now],
    )?;
    Ok(())
}

/// One line of the machines-by-packages grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachinePackages {
    pub machine_id: i64,
    pub reported_at: i64,
    pub report: WorkstationReport,
}

pub fn machine_packages(conn: &Connection) -> Result<Vec<MachinePackages>> {
    let mut statement = conn.prepare(
        "SELECT p.machine_id, p.reported_at, p.report
         FROM machine_packages p JOIN machines m ON m.id = p.machine_id
         WHERE m.revoked_at IS NULL
         ORDER BY p.machine_id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    rows.map(|row| {
        let (machine_id, reported_at, report) = row?;
        Ok(MachinePackages {
            machine_id,
            reported_at,
            report: serde_json::from_str(&report)?,
        })
    })
    .collect()
}

// ---------------------------------------------------------------- helpers

fn public_key(bytes: &[u8]) -> Option<PublicKey> {
    let bytes: [u8; 32] = bytes.try_into().ok()?;
    PublicKey::from_bytes(&bytes).ok()
}

pub(crate) fn parse<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<T>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let text: String = row.get(index)?;
    text.parse().map_err(|e| conversion(index, e))
}

fn conversion<E>(index: usize, error: E) -> rusqlite::Error
where
    E: std::error::Error + Send + Sync + 'static,
{
    rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(error))
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
