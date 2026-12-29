//! Makes one sealed file of what a rebuilt server cannot make again.
//!
//! In it: the database (accounts, machines, projects, templates, settings,
//! signed manifests), the server's key, and with the shared library its
//! password and its latest backup. Left out: the files of the packages,
//! gigabytes that the admin has and can upload again, the logs, the
//! configuration, and the files of the projects, which the depot has.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{ensure, Context};
use banc_backup::bundle;
use banc_backup::dates;
use banc_backup::seal::Sealer;
use banc_backup::{About, Library, Part};
use banc_proto::hash::Hash;
use banc_proto::keys::PublicKey;
use rusqlite::{Connection, OpenFlags};

use super::Places;

const SNAPSHOT: &str = "snapshot.sqlite";
const PARTIAL: &str = "sealed.partial";

pub(super) struct Sealed {
    pub hash: Hash,
    pub size: u64,
    pub library: Library,
}

/// The copy in clear, which goes whatever happens.
struct Plain(PathBuf);

impl Drop for Plain {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Hashes what goes through it.
struct Hashed {
    file: File,
    hasher: blake3::Hasher,
    size: u64,
}

impl Write for Hashed {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.file.write(data)?;
        self.hasher.update(&data[..written]);
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Deletes what a server that was cut left, a copy in clear for one.
pub(super) fn clean(folder: &Path) -> io::Result<()> {
    for name in [SNAPSHOT, PARTIAL] {
        match fs::remove_file(folder.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Writes `<folder>/<hash>`. Until its last step, the folder holds the
/// previous backup, untouched.
pub(super) fn seal(places: &Places, key: &PublicKey, about: About) -> anyhow::Result<Sealed> {
    banc_platform::fs::ensure_private_dir(&places.folder).context("the folder of the backups")?;
    clean(&places.folder)?;
    let plain = Plain(places.folder.join(SNAPSHOT));
    snapshot(&places.database, &plain.0)?;

    let password = places
        .library_password
        .as_deref()
        .and_then(|file| File::open(file).ok());
    let dump = match (&password, &places.library_backups) {
        (Some(_), Some(folder)) => latest_dump(folder),
        _ => None,
    };
    let library = match (&password, &dump) {
        (None, _) => Library::Off,
        (Some(_), Some((_, made_at))) => Library::Included { made_at: *made_at },
        (Some(_), None) => Library::Missing,
    };

    let partial = places.folder.join(PARTIAL);
    let out = Hashed {
        file: File::create(&partial)?,
        hasher: blake3::Hasher::new(),
        size: 0,
    };
    let mut parts = bundle::Writer::new(Sealer::new(key, out)?, &About { library, ..about })?;
    let mut add = |part, mut file: File| -> anyhow::Result<()> {
        let size = file.metadata()?.len();
        parts
            .add(part, size, &mut file)
            .with_context(|| format!("adding {part:?}"))
    };
    add(Part::ServerKey, File::open(&places.server_key)?)?;
    add(Part::Database, File::open(&plain.0)?)?;
    if let Some(password) = password {
        add(Part::LibraryPassword, password)?;
    }
    if let Some((dump, _)) = dump {
        add(Part::Library, dump)?;
    }
    let out = parts.into_inner().finish()?;
    out.file.sync_all()?;
    let hash = Hash::from(out.hasher.finalize());
    fs::rename(&partial, places.folder.join(hash.to_string()))?;
    Ok(Sealed {
        hash,
        size: out.size,
        library,
    })
}

/// A consistent copy of a database in use. `VACUUM INTO` reads one state of
/// it through its own connection: with the write-ahead log, the server goes
/// on writing meanwhile, and the pages do not go through memory all at once.
fn snapshot(database: &Path, to: &Path) -> anyhow::Result<()> {
    let source = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .context("opening the database")?;
    source.busy_timeout(std::time::Duration::from_secs(30))?;
    let name = to.to_str().context("the folder's name is not text")?;
    source
        .execute("VACUUM INTO ?1", [name])
        .context("copying the database")?;
    let copy = Connection::open_with_flags(to, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let word: String = copy.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    ensure!(word == "ok", "the copy of the database is damaged: {word}");
    Ok(())
}

/// The last finished backup of the shared library, and its date. Those that
/// a restore keeps apart, or that are being written, have other names.
fn latest_dump(folder: &Path) -> Option<(File, i64)> {
    let name = fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_dump(name))
        .max()?;
    let file = File::open(folder.join(name)).ok()?;
    let modified = file.metadata().ok()?.modified().ok()?;
    let seconds = modified.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some((file, i64::try_from(seconds).ok()?))
}

/// The last finished backup of the library that began after this moment. The
/// name says when it began, the date of the file when it ended.
pub(super) fn dump_after(folder: &Path, at: i64) -> Option<super::Dump> {
    let (_, name) = fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_dump(name))
        .filter_map(|name| Some((dates::parse(name.strip_suffix(".backup")?)?, name)))
        .filter(|(began, _)| *began > at)
        .max()?;
    let modified = fs::metadata(folder.join(&name)).ok()?.modified().ok()?;
    let seconds = modified.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(super::Dump {
        name,
        finished_at: i64::try_from(seconds).ok()?,
    })
}

/// `20270115T080000Z.backup`, see `packaging/server/postgres/backup.sh`.
fn is_dump(name: &str) -> bool {
    let shape: String = name
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    shape == "00000000T000000Z.backup"
}

/// Removes everything but this backup.
pub(super) fn tidy(folder: &Path, keep: Option<&Hash>) {
    let keep = keep.map(Hash::to_string);
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_str() != keep.as_deref() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use banc_backup::seal::Opener;
    use banc_proto::keys::SecretKey;

    use super::*;
    use crate::db;

    fn places(dir: &Path) -> Places {
        Places {
            folder: dir.join("backup"),
            database: dir.join("banc.sqlite"),
            server_key: dir.join("server.key"),
            library_password: Some(dir.join("password")),
            library_backups: Some(dir.join("dumps")),
            dump_request: None,
        }
    }

    fn about() -> About {
        About {
            made_at: 1,
            version: "1.2.3".to_owned(),
            public_url: None,
            library: Library::Off,
        }
    }

    fn open(places: &Places, sealed: &Sealed, key: &SecretKey, to: &Path) -> About {
        fs::create_dir(to).unwrap();
        let file = File::open(places.folder.join(sealed.hash.to_string())).unwrap();
        bundle::read(Opener::new(key, file).unwrap(), |part, _| {
            File::create(to.join(format!("{part:?}"))).map(Some)
        })
        .unwrap()
    }

    #[test]
    fn the_copy_is_whole_while_the_server_writes() {
        let dir = tempfile::tempdir().unwrap();
        let places = places(dir.path());
        fs::write(&places.server_key, "ab".repeat(32)).unwrap();
        let mut live = db::open(&places.database).unwrap();
        live.execute(
            "INSERT INTO restores (restored_at, made_at) VALUES (1, 1)",
            [],
        )
        .unwrap();
        // A write in progress, and a commit that is only in the log.
        let tx = live.transaction().unwrap();
        tx.execute(
            "INSERT INTO restores (restored_at, made_at) VALUES (2, 2)",
            [],
        )
        .unwrap();
        let key = SecretKey::from_bytes(&[1; 32]);
        let sealed = seal(&places, &key.public(), about()).unwrap();
        tx.commit().unwrap();

        let out = dir.path().join("out");
        assert_eq!(open(&places, &sealed, &key, &out).library, Library::Off);
        let copy = db::open(&out.join("Database")).unwrap();
        let rows: i64 = copy
            .query_row("SELECT count(*) FROM restores", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1);
        assert_eq!(db::schema(&copy).unwrap(), db::schema(&live).unwrap());
        // Nothing in clear is left.
        assert_eq!(fs::read_dir(&places.folder).unwrap().count(), 1);
    }

    #[test]
    fn the_library_comes_along_once_it_is_turned_on() {
        let dir = tempfile::tempdir().unwrap();
        let places = places(dir.path());
        fs::write(&places.server_key, "ab".repeat(32)).unwrap();
        drop(db::open(&places.database).unwrap());
        let key = SecretKey::from_bytes(&[1; 32]);
        let dumps = dir.path().join("dumps");
        fs::create_dir(&dumps).unwrap();
        for name in [
            "20270114T080000Z.backup",
            "20270115T080000Z.backup",
            "20270116T080000Z-before-restore.backup",
            "20270117T080000Z.backup.partial",
        ] {
            fs::write(dumps.join(name), name).unwrap();
        }
        // Dumps of a library that was turned off.
        let sealed = seal(&places, &key.public(), about()).unwrap();
        assert_eq!(sealed.library, Library::Off);

        fs::write(dir.path().join("password"), "secret\n").unwrap();
        let sealed = seal(&places, &key.public(), about()).unwrap();
        assert!(matches!(sealed.library, Library::Included { .. }));
        let out = dir.path().join("out");
        assert_eq!(open(&places, &sealed, &key, &out).library, sealed.library);
        assert_eq!(
            fs::read_to_string(out.join("Library")).unwrap(),
            "20270115T080000Z.backup"
        );
        assert_eq!(
            fs::read_to_string(out.join("LibraryPassword")).unwrap(),
            "secret\n"
        );

        fs::remove_dir_all(&dumps).unwrap();
        let sealed = seal(&places, &key.public(), about()).unwrap();
        assert_eq!(sealed.library, Library::Missing);
        // What a server cut in the middle leaves goes at its next start.
        fs::write(places.folder.join(SNAPSHOT), "in clear").unwrap();
        clean(&places.folder).unwrap();
        clean(&dir.path().join("no folder yet")).unwrap();
        assert!(!places.folder.join(SNAPSHOT).exists());
        tidy(&places.folder, Some(&sealed.hash));
        assert_eq!(fs::read_dir(&places.folder).unwrap().count(), 1);
    }

    #[test]
    fn a_backup_of_the_library_is_dated_by_its_beginning() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "20270115T075959Z.backup",
            "20270115T080000Z.backup",
            "20270115T090000Z-before-switchover.backup",
            "20270115T090000Z.backup.partial",
        ] {
            fs::write(dir.path().join(name), name).unwrap();
        }
        // 08:00:00. All of them ended today, which proves nothing.
        let after = |at| dump_after(dir.path(), at).map(|dump| dump.name);
        let eight = 1_800_000_000;
        assert_eq!(after(eight - 1).as_deref(), Some("20270115T080000Z.backup"));
        assert_eq!(after(eight), None, "it began before, or at that moment");
        assert!(dump_after(&dir.path().join("nothing"), 0).is_none());
    }

    #[test]
    fn a_failure_leaves_the_previous_backup_and_nothing_in_clear() {
        let dir = tempfile::tempdir().unwrap();
        let places = places(dir.path());
        fs::write(&places.server_key, "ab".repeat(32)).unwrap();
        drop(db::open(&places.database).unwrap());
        let key = SecretKey::from_bytes(&[1; 32]).public();
        let sealed = seal(&places, &key, about()).unwrap();
        fs::remove_file(&places.server_key).unwrap();
        assert!(seal(&places, &key, about()).is_err());
        assert!(places.folder.join(sealed.hash.to_string()).exists());
        assert!(!places.folder.join(SNAPSHOT).exists());
        // What a server cut in the middle leaves goes at its next start.
        fs::write(places.folder.join(SNAPSHOT), "in clear").unwrap();
        clean(&places.folder).unwrap();
        clean(&dir.path().join("no folder yet")).unwrap();
        assert!(!places.folder.join(SNAPSHOT).exists());
        tidy(&places.folder, Some(&sealed.hash));
        assert_eq!(fs::read_dir(&places.folder).unwrap().count(), 1);
    }
}
