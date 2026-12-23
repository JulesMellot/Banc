//! Recovery of a forgotten admin password, from the server's command line.
//!
//! Whoever can run this command can already read and write the database, so
//! it asks for no other proof. It works next to a running server.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::{auth, store};

#[derive(Debug, thiserror::Error)]
pub enum RecoveryError {
    #[error("cannot open the database")]
    Open(#[source] rusqlite::Error),
    #[error("there is no admin yet: create the first one with the setup token")]
    NoAdmin,
    #[error("several admins exist, choose one with --admin <name>: {}", .0.join(", "))]
    SeveralAdmins(Vec<String>),
    #[error("no admin is named {name:?}, the admins are: {}", .known.join(", "))]
    UnknownAdmin { name: String, known: Vec<String> },
    #[error(transparent)]
    Auth(#[from] auth::AuthError),
    #[error(transparent)]
    Store(#[from] store::StoreError),
}

/// The login to give to the admin. The password is stored nowhere else.
pub struct NewLogin {
    pub name: String,
    pub password: String,
}

/// Gives an admin a new random password, closes their sessions and removes
/// their second factor. `name` can be left out when there is only one admin.
pub fn reset_password(
    database: &Path,
    name: Option<&str>,
    now: i64,
) -> Result<NewLogin, RecoveryError> {
    // Never creates a database: a wrong `data_dir` must be an error.
    let mut conn = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(RecoveryError::Open)?;
    // The running server writes to the same file.
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(RecoveryError::Open)?;

    let admin = choose(store::admins(&conn)?, name)?;
    let password = random_password()?;
    let hash = auth::hash_password(&password)?;
    let reset_hash = auth::token_hash(password.as_bytes());
    store::reset_admin_password(&mut conn, &admin, &hash, &reset_hash, now)?;
    Ok(NewLogin {
        name: admin.name,
        password,
    })
}

fn choose(
    mut admins: Vec<store::Admin>,
    name: Option<&str>,
) -> Result<store::Admin, RecoveryError> {
    let names = |admins: Vec<store::Admin>| admins.into_iter().map(|admin| admin.name).collect();
    if admins.is_empty() {
        return Err(RecoveryError::NoAdmin);
    }
    let position = match name.map(str::trim) {
        Some(name) => admins
            .iter()
            .position(|admin| admin.name == name)
            .ok_or_else(|| name.to_owned()),
        None if admins.len() == 1 => Ok(0),
        None => return Err(RecoveryError::SeveralAdmins(names(admins))),
    };
    match position {
        Ok(position) => Ok(admins.swap_remove(position)),
        Err(name) => Err(RecoveryError::UnknownAdmin {
            name,
            known: names(admins),
        }),
    }
}

/// 120 random bits, as four groups of six characters.
fn random_password() -> Result<String, auth::AuthError> {
    let bytes: [u8; 15] = auth::random_bytes()?;
    let mut password = String::new();
    for (i, c) in data_encoding::BASE32_NOPAD
        .encode(&bytes)
        .to_ascii_lowercase()
        .chars()
        .enumerate()
    {
        if i > 0 && i % 6 == 0 {
            password.push('-');
        }
        password.push(c);
    }
    Ok(password)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const NOW: i64 = 1_800_000_000;

    fn database(admins: &[&str]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("banc.sqlite");
        let conn = db::open(&path).unwrap();
        for name in admins {
            store::create_admin(&conn, name, "old", NOW)
                .unwrap()
                .unwrap();
        }
        (dir, path)
    }

    fn hash_of(path: &Path, name: &str) -> String {
        let conn = db::open(path).unwrap();
        store::admin_by_name(&conn, name).unwrap().unwrap().1
    }

    #[test]
    fn the_only_admin_needs_no_name() {
        let (_dir, path) = database(&["jules"]);
        let login = reset_password(&path, None, NOW).unwrap();
        assert_eq!(login.name, "jules");
        assert_eq!(login.password.len(), 27);
        assert!(auth::password_acceptable(&login.password));
        assert!(auth::verify_password(
            &hash_of(&path, "jules"),
            &login.password
        ));
        let again = reset_password(&path, None, NOW).unwrap();
        assert_ne!(login.password, again.password);
    }

    #[test]
    fn several_admins_need_a_name() {
        let (_dir, path) = database(&["jules", "lea"]);
        let error = reset_password(&path, None, NOW).err().unwrap();
        assert!(error.to_string().ends_with("jules, lea"), "{error}");
        let error = reset_password(&path, Some("paul"), NOW).err().unwrap();
        assert!(matches!(error, RecoveryError::UnknownAdmin { .. }));
        assert_eq!(hash_of(&path, "lea"), "old");

        let login = reset_password(&path, Some("lea"), NOW).unwrap();
        assert_eq!(login.name, "lea");
        assert_ne!(hash_of(&path, "lea"), "old");
        assert_eq!(hash_of(&path, "jules"), "old");
    }

    #[test]
    fn nothing_to_reset() {
        let (dir, path) = database(&[]);
        let error = reset_password(&path, None, NOW).err().unwrap();
        assert!(matches!(error, RecoveryError::NoAdmin));

        let missing = dir.path().join("missing.sqlite");
        let error = reset_password(&missing, None, NOW).err().unwrap();
        assert!(matches!(error, RecoveryError::Open(_)));
        assert!(!missing.exists());
    }
}
