//! Whether two exports (`.drp`) hold the same state of a project.
//!
//! Resolve does not write the same bytes twice for a project that nobody
//! changed: it makes new identifiers for thumbnails and presets, orders some
//! lines another way, and dates its caches inside binary blobs. All of it was
//! measured on real exports, see `docs/projects.md`.
//!
//! What [`saved_state`] compares is what a save cannot leave as it was: `project.xml` holds
//! the date of the last save and a number that goes up at each one. The
//! timelines are compared whole, blobs included, and so is the readable part of
//! the rest. Only what was seen to change by itself is left out, by its exact
//! name. Anything else, even unknown, is a difference: it costs a version, and
//! never misses a change.
//!
//! It says nothing of what is not saved yet: an export of an open project can
//! come before the save of a change. Only trust it for a closed project.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

use banc_proto::hash::Hash;
use zip::result::ZipResult;

const PROJECT: &str = "project.xml";
const TIMELINES: &str = "SeqContainer/";
const BIN: &str = "MpFolder.xml";
/// The date of the last save, and the number of the save of each object.
const SAVED_AT: &[u8] = b"<LastModTimeInSecs>";
const SAVE_NUMBER: &[u8] = b"<DbSavedTime>";
/// Elements that get a new identifier at each export.
const RENEWED: [&[u8]; 2] = [b"<BtThumnail DbId=\"", b"<SmPTZRPreset DbId=\""];
/// Blobs of the project and of its bins that hold dates and caches.
const DATED: [&[u8]; 4] = [
    b"<FieldsBlob>",
    b"<Body>",
    b"<RenderCacheBA>",
    b"<AuxRenderCacheBA>",
];
const IDENTIFIER: usize = 36;

/// Every byte of the files inside a `.drp`, without their dates. If it is not
/// a zip, every byte of it.
pub(crate) fn content(file: &Path) -> io::Result<Hash> {
    match entries(file) {
        Ok(entries) if !entries.is_empty() => Ok(Hash::of(entries.concat().as_bytes())),
        _ => Ok(Hash::of(&std::fs::read(file)?)),
    }
}

/// Every file by name, size and checksum, without its date.
fn entries(file: &Path) -> ZipResult<Vec<String>> {
    let mut archive = zip::ZipArchive::new(File::open(file)?)?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index)?;
        let (name, size, sum) = (entry.name()?, entry.size(), entry.crc32());
        entries.push(format!("{name:?} {size} {sum}\n"));
    }
    entries.sort_unstable();
    Ok(entries)
}

/// Equal for two exports of the same saved state. `None` if the export does
/// not say when it was saved, or cannot be read: it is then like no other.
pub(crate) fn saved_state(file: &Path) -> Option<Hash> {
    read_state(file).ok().flatten()
}

fn read_state(file: &Path) -> ZipResult<Option<Hash>> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(file)?))?;
    let mut parts = Vec::new();
    let mut dated = false;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name()?.into_owned();
        let mut lines = Lines::of(&name);
        lines.read(entry)?;
        if name == PROJECT {
            dated = lines.dates == 1 && lines.numbers > 0;
        }
        parts.push(format!("{name:?} {}\n", lines.finish()));
    }
    parts.sort_unstable();
    Ok(dated.then(|| Hash::of(format!("saved state 1\n{}", parts.concat()).as_bytes())))
}

/// The lines of one file, each as its hash: a project may be large.
struct Lines {
    /// Whether what changes by itself is left out of the blobs.
    without_dated: bool,
    /// Resolve writes the lines of the project in an order of its own.
    any_order: bool,
    hashes: Vec<Hash>,
    dates: usize,
    numbers: usize,
}

impl Lines {
    fn of(name: &str) -> Self {
        let project = name == PROJECT;
        let bin = name.rsplit('/').next() == Some(BIN) && !name.starts_with(TIMELINES);
        Self {
            without_dated: project || bin,
            any_order: project,
            hashes: Vec::new(),
            dates: 0,
            numbers: 0,
        }
    }

    fn read(&mut self, file: impl Read) -> io::Result<()> {
        let mut file = BufReader::new(file);
        let mut line = Vec::new();
        while file.read_until(b'\n', &mut line)? > 0 {
            // A Mac and a PC do not end their lines the same way.
            if line.ends_with(b"\r\n") {
                line.truncate(line.len() - 2);
                line.push(b'\n');
            }
            self.dates += usize::from(has_number(&line, SAVED_AT));
            self.numbers += usize::from(has_number(&line, SAVE_NUMBER));
            for element in RENEWED {
                blank(&mut line, element, |rest| {
                    let id = rest.get(..IDENTIFIER)?;
                    let known = id.iter().all(|b| b.is_ascii_hexdigit() || *b == b'-');
                    (known && rest.get(IDENTIFIER) == Some(&b'"')).then_some(IDENTIFIER)
                });
            }
            if self.without_dated {
                for element in DATED {
                    blank(&mut line, element, |rest| {
                        let end = rest.iter().position(|b| !b.is_ascii_hexdigit())?;
                        rest[end..].starts_with(b"</").then_some(end)
                    });
                }
            }
            self.hashes.push(Hash::of(&line));
            line.clear();
        }
        Ok(())
    }

    fn finish(self) -> Hash {
        let mut hashes: Vec<[u8; 32]> = self.hashes.iter().map(|hash| *hash.as_bytes()).collect();
        if self.any_order {
            hashes.sort_unstable();
        }
        Hash::of(hashes.as_flattened())
    }
}

/// Whether `element` is there with a number that is not 0.
fn has_number(line: &[u8], element: &[u8]) -> bool {
    let Some(at) = find(line, element) else {
        return false;
    };
    let digits = line[at + element.len()..]
        .iter()
        .take_while(|b| b.is_ascii_digit());
    digits.copied().any(|digit| digit != b'0')
}

/// Removes what follows each `mark`, as long as `length` says. What it does
/// not recognize stays.
fn blank(line: &mut Vec<u8>, mark: &[u8], length: impl Fn(&[u8]) -> Option<usize>) {
    let mut from = 0;
    while let Some(at) = find(&line[from..], mark) {
        let start = from + at + mark.len();
        if let Some(length) = length(&line[start..]) {
            line.drain(start..start + length);
        }
        from = start;
    }
}

fn find(line: &[u8], mark: &[u8]) -> Option<usize> {
    line.windows(mark.len()).position(|part| part == mark)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// An export with the shape of those of Resolve 21.1, by its parts that
    /// change from one to the next.
    #[derive(Clone)]
    struct Drp {
        saved_at: &'static str,
        save_number: &'static str,
        /// Of a thumbnail and of a preset.
        renewed: &'static str,
        /// Dates and caches of the bins and of the project.
        blob: &'static str,
        turned: bool,
        clip: &'static str,
        timeline: &'static str,
        timeline_blob: &'static str,
        gallery: &'static str,
        more: Option<&'static str>,
        line_end: &'static str,
    }

    const FIRST: Drp = Drp {
        saved_at: "1798204289",
        save_number: "128",
        renewed: "641b02cc-27cf-4f00-9d20-0123456789ab",
        blob: "00000001789c",
        turned: false,
        clip: "tone.wav",
        timeline: "0",
        timeline_blob: "8128b52ffd",
        gallery: "<Gallery/>",
        more: None,
        line_end: "\r\n",
    };

    impl Drp {
        fn state(&self) -> Option<Hash> {
            let mut sets = ["<Element>one</Element>\n", "<Element>two</Element>\n"];
            if self.turned {
                sets.reverse();
            }
            let project = format!(
                "<Project>\n<LastModTimeInSecs>{}</LastModTimeInSecs>\n<DbSavedTime>{}</DbSavedTime>\n<FieldsBlob>{}</FieldsBlob>\n{}</Project>\n",
                self.saved_at, self.save_number, self.blob, sets.concat()
            );
            let bin = format!(
                "<SmPTZRPreset DbId=\"{}\">\n<Name>{}</Name>\n<FieldsBlob>{b}</FieldsBlob>\n<Body>{b}</Body>\n<RenderCacheBA>{b}</RenderCacheBA>\n<AuxRenderCacheBA>{b}</AuxRenderCacheBA>\n",
                self.renewed, self.clip, b = self.blob
            );
            let timeline = format!(
                "<BtThumnail DbId=\"{}\">\n<Start>{}</Start>\n<FieldsBlob>{}</FieldsBlob>\n",
                self.renewed, self.timeline, self.timeline_blob
            );
            let mut files = vec![
                ("project.xml", project),
                ("MediaPool/Master/MpFolder.xml", bin),
                ("SeqContainer/9c26.xml", timeline),
                ("Gallery.xml", self.gallery.to_owned()),
            ];
            files.extend(self.more.map(|name| (name, String::new())));
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("a.drp");
            let mut archive = zip::ZipWriter::new(File::create(&path).unwrap());
            for (name, text) in files {
                archive
                    .start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                let text = text.replace('\n', self.line_end);
                archive.write_all(text.as_bytes()).unwrap();
            }
            archive.finish().unwrap();
            saved_state(&path)
        }
    }

    #[test]
    fn what_resolve_changes_by_itself_is_no_change() {
        let again = Drp {
            renewed: "ff704cf8-7de0-4600-8000-ba9876543210",
            blob: "00000001789d01",
            turned: true,
            ..FIRST
        };
        assert!(FIRST.state().is_some());
        assert_eq!(again.state(), FIRST.state());
        let on_a_mac = Drp {
            line_end: "\n",
            ..FIRST
        };
        assert_eq!(on_a_mac.state(), FIRST.state());
    }

    #[test]
    fn everything_else_is_a_change() {
        let changes = [
            // Saved, whatever for: the blobs may hold a change.
            Drp {
                saved_at: "1798204310",
                ..FIRST
            },
            // Twice in one second.
            Drp {
                save_number: "129",
                ..FIRST
            },
            // Not seen by the date: another person, perhaps.
            Drp {
                timeline: "1",
                ..FIRST
            },
            Drp {
                timeline_blob: "8128b52ffe",
                ..FIRST
            },
            Drp {
                clip: "other.wav",
                ..FIRST
            },
            Drp {
                gallery: "<Gallery>1</Gallery>",
                ..FIRST
            },
            Drp {
                more: Some("SeqContainer/new.xml"),
                ..FIRST
            },
            // Not the forms that were measured.
            Drp {
                renewed: "another form",
                ..FIRST
            },
            Drp {
                blob: "not hexadecimal",
                ..FIRST
            },
        ];
        for (index, change) in changes.iter().enumerate() {
            assert_ne!(change.state(), FIRST.state(), "change {index}");
        }
    }

    #[test]
    fn without_the_marks_of_a_save_nothing_is_known() {
        for unmarked in [
            Drp {
                saved_at: "",
                ..FIRST
            },
            Drp {
                saved_at: "0",
                ..FIRST
            },
            Drp {
                save_number: "0",
                ..FIRST
            },
        ] {
            assert_eq!(unmarked.state(), None);
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.drp");
        assert_eq!(saved_state(&path), None);
        std::fs::write(&path, b"not a zip").unwrap();
        assert_eq!(saved_state(&path), None);
    }
}
