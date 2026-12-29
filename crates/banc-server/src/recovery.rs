//! Recovery of a forgotten admin password, from the server's command line.
//!
//! Whoever can run this command can already read and write the database, so
//! it asks for no other proof. It works next to a running server.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use banc_platform::terminal::HiddenError;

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
    #[error(
        "a password needs {} characters at least, nothing was changed",
        auth::MIN_PASSWORD_LEN
    )]
    TooShort,
    #[error(
        "a password takes {} characters at most, nothing was changed",
        auth::MAX_PASSWORD_LEN
    )]
    TooLong,
    #[error("the two passwords are not the same, nothing was changed")]
    Different,
    #[error("no password was read, nothing was changed")]
    Asking(#[from] HiddenError),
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
    let (mut conn, admin) = open(database, name)?;
    let password = random_password()?;
    let hash = auth::hash_password(&password)?;
    let reset_hash = auth::token_hash(password.as_bytes());
    store::reset_admin_password(&mut conn, &admin, &hash, Some(&reset_hash), now)?;
    Ok(NewLogin {
        name: admin.name,
        password,
    })
}

/// The same as [`reset_password`], with a password that a person chooses.
/// `ask` shows a question and reads the answer. Returns the admin's name.
///
/// Such a password can be guessed, so sign-in slows down after failures as
/// for any other.
pub fn choose_password(
    database: &Path,
    name: Option<&str>,
    now: i64,
    mut ask: impl FnMut(&str) -> Result<String, HiddenError>,
) -> Result<String, RecoveryError> {
    let (mut conn, admin) = open(database, name)?;
    let password = ask(&format!(
        "New password for {}, {} characters at least: ",
        admin.name,
        auth::MIN_PASSWORD_LEN
    ))?;
    if !auth::password_acceptable(&password) {
        return Err(if password.chars().count() < auth::MIN_PASSWORD_LEN {
            RecoveryError::TooShort
        } else {
            RecoveryError::TooLong
        });
    }
    if ask("The same password again: ")? != password {
        return Err(RecoveryError::Different);
    }
    let hash = auth::hash_password(&password)?;
    store::reset_admin_password(&mut conn, &admin, &hash, None, now)?;
    Ok(admin.name)
}

fn open(database: &Path, name: Option<&str>) -> Result<(Connection, store::Admin), RecoveryError> {
    // Never creates a database: a wrong `data_dir` must be an error.
    let conn = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(RecoveryError::Open)?;
    // The running server writes to the same file.
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(RecoveryError::Open)?;

    let admin = choose(store::admins(&conn)?, name)?;
    Ok((conn, admin))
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
    fn a_chosen_password_is_asked_twice() {
        let (_dir, path) = database(&["jules", "lea"]);
        let choose = |name, answers: [&str; 2]| {
            let mut answers = answers.into_iter();
            choose_password(&path, name, NOW, |_| Ok(answers.next().unwrap().to_owned()))
        };
        let good = "correct horse battery";
        let error = choose(None, [good, good]).err().unwrap();
        assert!(matches!(error, RecoveryError::SeveralAdmins(_)));
        let error = choose(Some("lea"), ["short", "short"]).err().unwrap();
        assert!(matches!(error, RecoveryError::TooShort));
        let long = "x".repeat(auth::MAX_PASSWORD_LEN + 1);
        let error = choose(Some("lea"), [&long, &long]).err().unwrap();
        assert!(matches!(error, RecoveryError::TooLong));
        let error = choose(Some("lea"), [good, "correct horse batterY"]);
        assert!(matches!(error, Err(RecoveryError::Different)));
        let error = choose_password(&path, Some("lea"), NOW, |_| Err(HiddenError::Cancelled));
        assert!(matches!(error, Err(RecoveryError::Asking(_))));
        assert_eq!(hash_of(&path, "lea"), "old");

        assert_eq!(choose(Some("lea"), [good, good]).unwrap(), "lea");
        assert!(auth::verify_password(&hash_of(&path, "lea"), good));
        assert_eq!(hash_of(&path, "jules"), "old");
    }

    /// Only 120 random bits may skip the delay after failures.
    #[test]
    fn a_chosen_password_does_not_skip_the_delay() {
        let (_dir, path) = database(&["jules"]);
        let skips = |password: &str| {
            let conn = db::open(&path).unwrap();
            store::is_reset_password(&conn, 1, password).unwrap()
        };
        let printed = reset_password(&path, None, NOW).unwrap().password;
        assert!(skips(&printed));
        let good = "correct horse battery";
        choose_password(&path, None, NOW, |_| Ok(good.to_owned())).unwrap();
        assert!(!skips(good) && !skips(&printed));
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
