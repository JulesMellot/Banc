//! Rebuilds a server from a backup.
//!
//! `banc-server --restore` reads the parts that the admin opened on their
//! workstation, checks them and sets them aside ([`stage`]). They take their
//! place at the next start ([`apply`]), before anything is open. What was
//! there is moved to a folder next to it, never deleted.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{bail, ensure, Context};
use banc_backup::{bundle, Library, Part};
use banc_proto::keys::SecretKey;
use rusqlite::{params, Connection, OpenFlags};

use crate::config::Config;
use crate::{db, packages, store};

const INCOMING: &str = "restore.partial";
const STAGED: &str = "restore";
const DATABASE: &str = "banc.sqlite";
const KEY: &str = "server.key";

/// What the person is told.
#[derive(Debug, PartialEq, Eq)]
pub struct Staged {
    pub made_at: i64,
    pub public_url: Option<String>,
    pub admins: Vec<String>,
    pub machines: usize,
    pub library: Library,
    /// The package files that this server does not have, to upload again.
    pub missing_packages: Vec<String>,
}

/// A file that only this account reads.
fn private(path: &Path) -> io::Result<File> {
    banc_platform::fs::write_private(path, b"")?;
    fs::OpenOptions::new().write(true).open(path)
}

/// Reads the parts and checks that a server can start with them. On failure,
/// nothing changes.
pub fn stage(config: &Config, input: impl Read, now: i64) -> anyhow::Result<Staged> {
    let incoming = config.data_dir.join(INCOMING);
    let staged = config.data_dir.join(STAGED);
    banc_platform::fs::create_private_dir(&incoming)
        .with_context(|| format!("writing in {}", config.data_dir.display()))?;
    let result = receive(config, &incoming, input, now);
    let result = result.and_then(|found| {
        if staged.exists() {
            // Of an earlier try, never applied.
            fs::remove_dir_all(&staged)?;
        }
        fs::rename(&incoming, &staged)?;
        Ok(found)
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&incoming);
    }
    result
}

fn receive(config: &Config, folder: &Path, input: impl Read, now: i64) -> anyhow::Result<Staged> {
    let database = folder.join(DATABASE);
    let key = folder.join(KEY);
    let about = bundle::read(input, |part, _| {
        Ok(match part {
            Part::Database => Some(Synced(private(&database)?)),
            Part::ServerKey => Some(Synced(private(&key)?)),
            // They go to the container of PostgreSQL.
            _ => None,
        })
    })
    .context("reading the backup")?;
    ensure!(
        database.is_file() && key.is_file(),
        "this backup has no database or no server key"
    );
    let text = fs::read_to_string(&key)?;
    if SecretKey::from_str(text.trim()).is_err() {
        // Without the text, on purpose.
        bail!("the server key of this backup is unreadable");
    }

    check(&database)?;
    let conn = db::open(&database).context(
        "opening the database of the backup: is this server older than the one that made it?",
    )?;
    conn.execute(
        "INSERT INTO restores (restored_at, made_at) VALUES (?1, ?2)",
        params![now, about.made_at],
    )?;
    // Told since, or too old to be told.
    conn.execute("DELETE FROM webhook_events", [])?;
    conn.execute("UPDATE review_links SET untold_since = NULL", [])?;
    crate::news::renumber(&conn, now)?;
    let packages = config.packages_dir();
    let missing_packages = store::list_package_files(&conn)?
        .into_iter()
        .filter(|file| !packages::is_stored(&packages, &file.blake3))
        .map(|file| file.name)
        .collect();
    let found = Staged {
        made_at: about.made_at,
        public_url: store::public_url(&conn)?,
        admins: store::admins(&conn)?
            .into_iter()
            .map(|admin| admin.name)
            .collect(),
        machines: store::list_machines(&conn)?
            .iter()
            .filter(|machine| machine.revoked_at.is_none())
            .count(),
        library: about.library,
        missing_packages,
    };
    // Back to a single file: nothing else is moved into place.
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    conn.close().map_err(|(_, error)| error)?;
    File::options().write(true).open(&database)?.sync_all()?;
    ensure!(!found.admins.is_empty(), "this backup has no admin");
    Ok(found)
}

fn check(database: &Path) -> anyhow::Result<()> {
    let conn = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let word: String = conn
        .query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))
        .context("the database of this backup is unreadable")?;
    ensure!(
        word == "ok",
        "the database of this backup is damaged: {word}"
    );
    Ok(())
}

/// Reaches the disk before it counts.
struct Synced(File);

impl Write for Synced {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.sync_all()
    }
}

/// Puts a staged backup in place, before the server opens anything. A server
/// that is cut in the middle goes on at its next start: each file is staged
/// until the rename that puts it in place.
pub(crate) fn apply(config: &Config) -> anyhow::Result<()> {
    let staged = config.data_dir.join(STAGED);
    if !staged.is_dir() {
        return Ok(());
    }
    let before = before_folder(&config.data_dir)?;
    for (name, place) in [
        (DATABASE, config.database_path()),
        (KEY, config.server_key_path()),
    ] {
        let new = staged.join(name);
        if !new.exists() {
            continue;
        }
        // The log of the old database first: next to the new one, it would
        // damage it.
        let mut old = Vec::new();
        if name == DATABASE {
            for suffix in ["-wal", "-shm"] {
                let mut file = place.clone().into_os_string();
                file.push(suffix);
                old.push(PathBuf::from(file));
            }
        }
        old.push(place.clone());
        for file in old {
            let Some(name) = file.file_name() else {
                continue;
            };
            match fs::rename(&file, before.join(name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(error).with_context(|| format!("moving {}", file.display()))
                }
                _ => {}
            }
        }
        fs::rename(&new, &place).with_context(|| format!("writing {}", place.display()))?;
    }
    fs::remove_dir_all(&staged)?;
    tracing::warn!(name: "backup_restored", before = %before.display(), "server restored from a backup");
    Ok(())
}

/// A new folder for what the backup replaces.
fn before_folder(data_dir: &Path) -> anyhow::Result<PathBuf> {
    for number in 1..1000 {
        let path = data_dir.join(format!("before-restore-{number}"));
        if !path.exists() {
            banc_platform::fs::create_private_dir(&path)?;
            return Ok(path);
        }
    }
    bail!("too many before-restore folders in {}", data_dir.display())
}

#[cfg(test)]
mod tests {
    use banc_backup::About;

    use super::*;

    struct Server {
        dir: tempfile::TempDir,
        config: Config,
    }

    /// A server with one admin, or a new one.
    fn server(admin: Option<&str>, key: &str) -> Server {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::parse("data_dir = \"data\"", dir.path()).unwrap();
        let conn = db::open(&config.database_path()).unwrap();
        if let Some(name) = admin {
            store::create_admin(&conn, name, "hash", 1).unwrap();
        }
        fs::write(config.server_key_path(), key.repeat(32)).unwrap();
        Server { dir, config }
    }

    fn bundle(server: &Server, parts: &[(Part, &Path)]) -> Vec<u8> {
        let about = About {
            made_at: 77,
            version: "1.0.0".to_owned(),
            public_url: None,
            library: Library::Missing,
        };
        let mut writer = bundle::Writer::new(Vec::new(), &about).unwrap();
        for (part, path) in parts {
            let mut file = File::open(path).unwrap();
            let size = file.metadata().unwrap().len();
            writer.add(*part, size, &mut file).unwrap();
        }
        assert!(server.dir.path().exists());
        writer.into_inner()
    }

    fn whole(server: &Server) -> Vec<u8> {
        let (key, database) = (
            server.config.server_key_path(),
            server.config.database_path(),
        );
        bundle(
            server,
            &[(Part::ServerKey, &key), (Part::Database, &database)],
        )
    }

    fn admins(server: &Server) -> Vec<String> {
        let conn = db::open(&server.config.database_path()).unwrap();
        let admins = store::admins(&conn).unwrap();
        admins.into_iter().map(|admin| admin.name).collect()
    }

    fn key(server: &Server) -> String {
        fs::read_to_string(server.config.server_key_path()).unwrap()
    }

    #[test]
    fn a_new_server_becomes_the_old_one_at_its_next_start() {
        let old = server(Some("jules"), "11");
        let conn = db::open(&old.config.database_path()).unwrap();
        let file = store::PackageFileRow {
            blake3: "a".repeat(64),
            name: "glow.pkg".to_owned(),
            size: 3,
            uploaded_at: 1,
        };
        store::add_package_file(&conn, &file, 1).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, uid, name, name_key, created_at) VALUES (1, 'u', 'F', 'f', 1);
             INSERT INTO review_links (project_id, token_hash, title, created_at, expires_at)
             VALUES (1, zeroblob(32), 'Pub', 1, 2);",
        )
        .unwrap();
        drop(conn);

        let new = server(None, "22");
        // Its log is still there, as after a cut.
        let wal = new.config.data_dir.join("banc.sqlite-wal");
        fs::write(&wal, b"of the other database").unwrap();
        let found = stage(&new.config, &whole(&old)[..], 500).unwrap();
        assert_eq!(found.made_at, 77);
        assert_eq!(found.admins, ["jules"]);
        assert_eq!(found.missing_packages, ["glow.pkg"]);
        // Nothing changes under a running server.
        assert_eq!(key(&new), "22".repeat(32));

        apply(&new.config).unwrap();
        assert_eq!(key(&new), "11".repeat(32));
        assert!(!wal.exists());
        assert_eq!(admins(&new), ["jules"]);
        let conn = db::open(&new.config.database_path()).unwrap();
        assert_eq!(super::super::restored(&conn).unwrap(), 500);
        // The links that people were given still open.
        let title = "SELECT title FROM review_links WHERE token_hash = zeroblob(32)";
        let title: String = conn.query_row(title, [], |row| row.get(0)).unwrap();
        assert_eq!(title, "Pub");
        let before = new.config.data_dir.join("before-restore-1");
        assert_eq!(
            fs::read_to_string(before.join("server.key")).unwrap(),
            "22".repeat(32)
        );
        assert!(before.join("banc.sqlite").exists());

        // Nothing is left to do at the next start.
        apply(&new.config).unwrap();
        assert!(!new.config.data_dir.join("before-restore-2").exists());
    }

    #[test]
    fn a_cut_between_two_files_is_finished_at_the_next_start() {
        let old = server(Some("jules"), "11");
        let new = server(None, "22");
        stage(&new.config, &whole(&old)[..], 500).unwrap();
        // The state after the first rename.
        let staged = new.config.data_dir.join(STAGED);
        fs::rename(staged.join(DATABASE), new.config.database_path()).unwrap();
        apply(&new.config).unwrap();
        assert_eq!(key(&new), "11".repeat(32));
        assert_eq!(admins(&new), ["jules"]);
        assert!(!staged.exists());
    }

    #[test]
    fn a_backup_that_cannot_start_a_server_changes_nothing() {
        let old = server(Some("jules"), "11");
        let new = server(Some("paul"), "22");
        let good = whole(&old);
        let bad_key = old.dir.path().join("bad");
        fs::write(&bad_key, "not a key").unwrap();
        let database = old.config.database_path();
        let damaged = old.dir.path().join("damaged");
        let mut bytes = fs::read(&database).unwrap();
        bytes[4096..8192].fill(0xff);
        fs::write(&damaged, bytes).unwrap();
        let real_key = old.config.server_key_path();
        let nobody = server(None, "11");
        for (what, input) in [
            ("nothing", Vec::new()),
            ("cut", good[..good.len() - 1].to_vec()),
            ("no key", bundle(&old, &[(Part::Database, &database)])),
            ("no database", bundle(&old, &[(Part::ServerKey, &real_key)])),
            (
                "bad key",
                bundle(
                    &old,
                    &[(Part::ServerKey, &bad_key), (Part::Database, &database)],
                ),
            ),
            (
                "damaged",
                bundle(
                    &old,
                    &[(Part::ServerKey, &real_key), (Part::Database, &damaged)],
                ),
            ),
            ("no admin", whole(&nobody)),
        ] {
            assert!(stage(&new.config, &input[..], 1).is_err(), "{what}");
            assert!(!new.config.data_dir.join(STAGED).exists(), "{what}");
            assert!(!new.config.data_dir.join(INCOMING).exists(), "{what}");
        }
        apply(&new.config).unwrap();
        assert_eq!(admins(&new), ["paul"]);
        assert_eq!(key(&new), "22".repeat(32));
    }

    #[test]
    fn a_backup_from_a_newer_server_is_refused() {
        let old = server(Some("jules"), "11");
        let conn = db::open(&old.config.database_path()).unwrap();
        conn.pragma_update(None, "user_version", 9999).unwrap();
        drop(conn);
        let new = server(None, "22");
        let error = stage(&new.config, &whole(&old)[..], 1).unwrap_err();
        assert!(error.to_string().contains("older"), "{error:#}");
    }
}
