//! Opens a backup of the server, on the admin's workstation.
//!
//! The recovery code opens it, so that a team that lost the workstation of
//! its admin along with the server can still do it. Neither the code nor the
//! key goes to the server or to the depot: what leaves this machine is what
//! the new server needs, and nothing that signs in the name of the admin.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context};
use banc_backup::seal::{Opener, SealError};
use banc_backup::{bundle, About, Library, Part};
use banc_proto::admin_key;

const SERVER: &str = "server.restore";
const PASSWORD: &str = "library.password";
const LIBRARY: &str = "library.backup";

/// What [`open`] wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct Opened {
    pub about: About,
    pub folder: PathBuf,
}

impl fmt::Display for Opened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "The backup is complete. In {}:\n  {SERVER}: for the new server",
            self.folder.display()
        )?;
        match self.about.library {
            Library::Off => {}
            Library::Included { .. } => writeln!(
                f,
                "  {PASSWORD}, {LIBRARY}: the shared library, for PostgreSQL"
            )?,
            Library::Missing => writeln!(
                f,
                "  {PASSWORD}: for PostgreSQL. This backup holds no copy of the shared library"
            )?,
        }
        writeln!(
            f,
            "These files are not protected any more. Delete the folder once the server is back."
        )
    }
}

/// Opens `file` into `folder`, which must not exist. On failure the folder
/// is not there.
pub fn open(file: &Path, folder: &Path, code: &str) -> anyhow::Result<Opened> {
    let key = admin_key::from_recovery_code(code.trim()).context("reading the recovery code")?;
    let sealed = File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let input = Opener::new(&key, BufReader::new(sealed))?;
    banc_platform::fs::create_user_dir(folder)
        .with_context(|| format!("creating the folder {}", folder.display()))?;
    let result = extract(input, folder);
    if result.is_err() {
        // Created just above.
        let _ = fs::remove_dir_all(folder);
    }
    Ok(Opened {
        about: result?,
        folder: folder.to_owned(),
    })
}

fn extract(input: Opener<BufReader<File>>, folder: &Path) -> anyhow::Result<About> {
    let key = folder.join("server.key");
    let database = folder.join("banc.sqlite");
    let place = |part: Part| match part {
        Part::ServerKey => Some(key.clone()),
        Part::Database => Some(database.clone()),
        Part::LibraryPassword => Some(folder.join(PASSWORD)),
        Part::Library => Some(folder.join(LIBRARY)),
        Part::About => None,
    };
    let about = bundle::read(input, |part, _| {
        place(part)
            .map(|path| File::create_new(path).map(BufWriter::new))
            .transpose()
    })
    .map_err(|error| match error {
        bundle::BundleError::Io(error)
            if error.get_ref().is_some_and(|inner| inner.is::<SealError>()) =>
        {
            anyhow::Error::from(SealError::Damaged)
        }
        error => error.into(),
    })?;
    ensure!(
        key.is_file() && database.is_file(),
        "this backup has no database or no server key"
    );
    // The two that go together, in one file to send.
    let out = BufWriter::new(File::create_new(folder.join(SERVER))?);
    let mut parts = bundle::Writer::new(out, &about)?;
    for (part, path) in [(Part::ServerKey, &key), (Part::Database, &database)] {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        parts.add(part, size, &mut file)?;
    }
    parts
        .into_inner()
        .into_inner()
        .map_err(|error| error.into_error())?
        .sync_all()?;
    fs::remove_file(key)?;
    fs::remove_file(database)?;
    Ok(about)
}

#[cfg(test)]
mod tests {
    use banc_backup::seal::Sealer;
    use banc_proto::keys::SecretKey;

    use super::*;

    fn sealed(dir: &Path, key: &SecretKey) -> PathBuf {
        let about = About {
            made_at: 7,
            version: "1.0.0".to_owned(),
            public_url: None,
            library: Library::Included { made_at: 5 },
        };
        let out = Sealer::new(&key.public(), Vec::new()).unwrap();
        let mut parts = bundle::Writer::new(out, &about).unwrap();
        for (part, content) in [
            (Part::ServerKey, "key"),
            (Part::Database, "database"),
            (Part::LibraryPassword, "secret"),
            (Part::Library, "dump"),
        ] {
            let mut content = content.as_bytes();
            parts.add(part, content.len() as u64, &mut content).unwrap();
        }
        let path = dir.join("sealed.backup");
        fs::write(&path, parts.into_inner().finish().unwrap()).unwrap();
        path
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_recovery_code_gives_what_each_container_needs() {
        let dir = tempfile::tempdir().unwrap();
        let key = SecretKey::from_bytes(&[1; 32]);
        let file = sealed(dir.path(), &key);
        let folder = dir.path().join("out");
        let code = format!("{}\n", admin_key::recovery_code(&key));
        let opened = open(&file, &folder, &code).unwrap();
        assert_eq!(opened.about.made_at, 7);
        assert_eq!(names(&folder), [LIBRARY, PASSWORD, SERVER]);
        assert!(!opened.to_string().contains("secret"));
        let mut parts = Vec::new();
        bundle::read(File::open(folder.join(SERVER)).unwrap(), |part, _| {
            parts.push(part);
            Ok(None::<std::io::Sink>)
        })
        .unwrap();
        assert_eq!(parts, [Part::ServerKey, Part::Database]);
        // Never over something that is there.
        assert!(open(&file, &folder, &code).is_err());
        assert_eq!(names(&folder).len(), 3);
    }

    #[test]
    fn a_wrong_code_or_a_cut_file_leaves_no_folder() {
        let dir = tempfile::tempdir().unwrap();
        let key = SecretKey::from_bytes(&[1; 32]);
        let file = sealed(dir.path(), &key);
        let folder = dir.path().join("out");
        let other = admin_key::recovery_code(&SecretKey::from_bytes(&[2; 32]));
        let error = open(&file, &folder, &other).unwrap_err().to_string();
        assert!(error.contains("sealed for the admin key"), "{error}");
        assert!(open(&file, &folder, "ABCDE").is_err());

        let code = admin_key::recovery_code(&key);
        let whole = fs::read(&file).unwrap();
        fs::write(&file, &whole[..whole.len() - 1]).unwrap();
        let error = open(&file, &folder, &code).unwrap_err().to_string();
        assert!(error.contains("cut or damaged"), "{error}");
        assert!(!folder.exists());
    }
}
