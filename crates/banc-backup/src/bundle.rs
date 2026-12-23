//! What a backup holds, once open.
//!
//! The parts follow one another. Each starts with the length of its title on
//! four bytes, the title in JSON (name and size), then its content. The names
//! are a closed list: nothing in a backup chooses where a file goes.

use std::io::{self, ErrorKind, Read, Write};

use serde::{Deserialize, Serialize};

const MAX_TITLE: u32 = 1024;
const MAX_ABOUT: u64 = 64 * 1024;

/// The parts, in the order in which they are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Part {
    #[serde(rename = "about.json")]
    About,
    /// The identity of the server, without which no machine connects to it.
    #[serde(rename = "server.key")]
    ServerKey,
    #[serde(rename = "banc.sqlite")]
    Database,
    /// The password of the shared library.
    #[serde(rename = "library.password")]
    LibraryPassword,
    /// The latest backup of the shared library, as `pg_dump` wrote it.
    #[serde(rename = "library.backup")]
    Library,
}

/// The first part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub made_at: i64,
    /// The version of the server that made it.
    pub version: String,
    #[serde(default)]
    pub public_url: Option<String>,
    #[serde(default)]
    pub library: Library,
}

/// The backup of the shared library that comes along.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Library {
    /// This team has no shared library.
    #[default]
    Off,
    Included {
        made_at: i64,
    },
    /// There is a library, and no backup of it could be found.
    Missing,
}

#[derive(Serialize, Deserialize)]
struct Title {
    name: Part,
    size: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("the content of this backup is not what Banc writes: {0}")]
    Malformed(&'static str),
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// Writes the parts, `about` first.
pub struct Writer<W> {
    out: W,
    last: Part,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W, about: &About) -> Result<Self, BundleError> {
        let mut writer = Self {
            out,
            last: Part::About,
        };
        let text = serde_json::to_vec(about).map_err(io::Error::from)?;
        writer.write(Part::About, text.len() as u64, &mut text.as_slice())?;
        Ok(writer)
    }

    /// Adds a part of exactly `size` bytes.
    pub fn add(
        &mut self,
        part: Part,
        size: u64,
        content: &mut impl Read,
    ) -> Result<(), BundleError> {
        if part <= self.last {
            return Err(BundleError::Malformed("parts out of order"));
        }
        self.write(part, size, content)
    }

    fn write(&mut self, part: Part, size: u64, content: &mut impl Read) -> Result<(), BundleError> {
        let title = serde_json::to_vec(&Title { name: part, size }).map_err(io::Error::from)?;
        self.out.write_all(&(title.len() as u32).to_be_bytes())?;
        self.out.write_all(&title)?;
        copy_exactly(content, &mut self.out, size)?;
        self.last = part;
        Ok(())
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

/// Reads the parts. `place` says where the content of each goes; without a
/// place it is read and forgotten. What was written only counts once this
/// function returned: the end of the file is what proves it whole.
pub fn read<W: Write>(
    mut input: impl Read,
    mut place: impl FnMut(Part, u64) -> io::Result<Option<W>>,
) -> Result<About, BundleError> {
    let mut about = None;
    let mut last = None;
    while let Some(title) = title(&mut input)? {
        if last.is_some_and(|last| title.name <= last) {
            return Err(BundleError::Malformed("parts out of order"));
        }
        last = Some(title.name);
        if title.name == Part::About {
            if title.size > MAX_ABOUT {
                return Err(BundleError::Malformed("a description that is too long"));
            }
            let mut text = Vec::new();
            copy_exactly(&mut input, &mut text, title.size)?;
            about = Some(
                serde_json::from_slice(&text)
                    .map_err(|_| BundleError::Malformed("an unreadable description"))?,
            );
            continue;
        }
        if about.is_none() {
            return Err(BundleError::Malformed("no description"));
        }
        match place(title.name, title.size)? {
            Some(mut out) => {
                copy_exactly(&mut input, &mut out, title.size)?;
                out.flush()?;
            }
            None => copy_exactly(&mut input, &mut io::sink(), title.size)?,
        }
    }
    about.ok_or(BundleError::Malformed("nothing in it"))
}

/// The title of the next part, `None` at the end.
fn title(input: &mut impl Read) -> Result<Option<Title>, BundleError> {
    let mut length = Vec::new();
    input.by_ref().take(4).read_to_end(&mut length)?;
    if length.is_empty() {
        return Ok(None);
    }
    let length: [u8; 4] = length
        .try_into()
        .map_err(|_| BundleError::Malformed("cut in a title"))?;
    let length = u32::from_be_bytes(length);
    if length > MAX_TITLE {
        return Err(BundleError::Malformed("a title that is too long"));
    }
    let mut text = Vec::new();
    copy_exactly(input, &mut text, u64::from(length))?;
    serde_json::from_slice(&text)
        .map(Some)
        .map_err(|_| BundleError::Malformed("an unknown part"))
}

fn copy_exactly(input: &mut impl Read, out: &mut impl Write, size: u64) -> io::Result<()> {
    if io::copy(&mut input.take(size), out)? == size {
        Ok(())
    } else {
        Err(ErrorKind::UnexpectedEof.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about() -> About {
        About {
            made_at: 1_800_000_000,
            version: "0.30.0".to_owned(),
            public_url: Some("https://banc.example.com".to_owned()),
            library: Library::Included { made_at: 7 },
        }
    }

    fn bundle() -> Vec<u8> {
        let mut writer = Writer::new(Vec::new(), &about()).unwrap();
        writer.add(Part::ServerKey, 3, &mut &b"key"[..]).unwrap();
        writer
            .add(Part::Database, 8, &mut &b"database"[..])
            .unwrap();
        writer.into_inner()
    }

    fn parts(input: &[u8]) -> Result<Vec<Part>, BundleError> {
        let mut seen = Vec::new();
        read(input, |part, _| {
            seen.push(part);
            Ok(None::<io::Sink>)
        })?;
        Ok(seen)
    }

    #[test]
    fn the_parts_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let found = read(&bundle()[..], |part, size| {
            let name = match part {
                Part::Database => "database",
                _ => return Ok(None),
            };
            assert_eq!(size, 8);
            std::fs::File::create(dir.path().join(name)).map(Some)
        })
        .unwrap();
        assert_eq!(found, about());
        let content = std::fs::read(dir.path().join("database")).unwrap();
        assert_eq!(content, b"database");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_cut_bundle_is_refused_unless_a_part_ends_there() {
        let whole = bundle();
        let ends: Vec<usize> = (0..whole.len())
            .filter(|&end| parts(&whole[..end]).is_ok())
            .collect();
        // After the description and after the key. The seal, or the one who
        // reads the parts, sees that some are missing.
        assert_eq!(ends.len(), 2, "{ends:?}");
        assert_eq!(parts(&whole).unwrap(), [Part::ServerKey, Part::Database]);
    }

    #[test]
    fn an_unknown_repeated_or_first_part_is_refused() {
        let mut writer = Writer::new(Vec::new(), &about()).unwrap();
        writer.add(Part::Database, 1, &mut &b"a"[..]).unwrap();
        assert!(writer.add(Part::Database, 1, &mut &b"a"[..]).is_err());
        assert!(writer.add(Part::ServerKey, 1, &mut &b"a"[..]).is_err());

        let named = |name: &str| {
            let title = format!(r#"{{"name":"{name}","size":0}}"#);
            let mut out = (title.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(title.as_bytes());
            out
        };
        assert!(parts(&named("server.key")).is_err());
        let escaping = [bundle(), named("../../etc/passwd")].concat();
        assert!(parts(&escaping).is_err());
        assert!(parts(&[bundle(), named("server.key")].concat()).is_err());
        assert!(parts(b"").is_err());
        assert!(parts(&[0xff; 64]).is_err());
    }

    #[test]
    fn a_part_shorter_than_announced_is_refused() {
        let mut writer = Writer::new(Vec::new(), &about()).unwrap();
        assert!(writer.add(Part::Database, 9, &mut &b"short"[..]).is_err());
    }
}
