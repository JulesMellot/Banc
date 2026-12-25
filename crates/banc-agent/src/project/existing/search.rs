//! Looks in a folder for files that a project does not find any more. A name
//! is only a first sort: what Resolve remembers of the clip decides, and this
//! module cannot see it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use banc_blobs::Hash;
use banc_proto::existing::Match;

use super::super::ingest::ends;
use super::super::is_clutter;
use super::super::originals::{same, Sequence};
use super::rushes::Disk;

/// Someone waits for the answer, maybe with a whole disk to read.
const BUDGET: Duration = Duration::from_secs(60);
const MOST_FOLDERS: usize = 100_000;
/// Files of one name. Beyond, the name says nothing.
const MOST_ALIKE: usize = 10;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Search {
    pub matches: Vec<Match>,
    /// The folder was not read to its end.
    pub cut: bool,
}

/// The name of a path of any system.
fn name_of(raw: &str) -> &str {
    let is_windows = raw.as_bytes().get(1) == Some(&b':') || raw.starts_with(r"\\");
    let ends: &[char] = if is_windows { &['/', '\\'] } else { &['/'] };
    raw.rsplit(ends).next().unwrap_or(raw)
}

pub fn search(folder: &Path, missing: &[&str]) -> Search {
    search_for(folder, missing, BUDGET)
}

fn search_for(folder: &Path, missing: &[&str], budget: Duration) -> Search {
    let start = Instant::now();
    let mut wanted: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for raw in missing.iter().copied().collect::<BTreeSet<_>>() {
        let name = name_of(raw);
        // A sequence is found by its first image.
        let name = Sequence::of(name).map_or_else(|| name.to_owned(), |one| one.first_image());
        wanted.entry(same(&name)).or_default().push(raw);
    }
    let mut found = Search::default();
    let mut alike: BTreeMap<&str, usize> = BTreeMap::new();
    let mut folders: Vec<PathBuf> = vec![folder.to_owned()];
    let mut read = 0;
    while let Some(folder) = folders.pop() {
        read += 1;
        if read > MOST_FOLDERS || start.elapsed() > budget {
            found.cut = true;
            break;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            found.cut = true;
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|name| !is_clutter(name)) else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if let Some(raws) = wanted.get(&same(name)).filter(|_| kind.is_file()) {
                let path = entry.path();
                let Some((size, mark)) = mark(&path) else {
                    continue;
                };
                for raw in raws {
                    let count = alike.entry(raw).or_default();
                    *count += 1;
                    if let Some(at) = at(raw, &path).filter(|_| *count <= MOST_ALIKE) {
                        found.matches.push(Match {
                            path: (*raw).to_owned(),
                            at,
                            size,
                            mark,
                        });
                    }
                }
            }
        }
    }
    found
        .matches
        .sort_by(|a, b| (&a.path, &a.at).cmp(&(&b.path, &b.at)));
    found
}

/// The found file, or the sequence it starts, as Resolve writes it.
fn at(raw: &str, found: &Path) -> Option<String> {
    let name = name_of(raw);
    if Sequence::of(name).is_some() {
        Disk::default().images(found.parent()?, name)?;
        return Some(found.with_file_name(name).to_str()?.to_owned());
    }
    Some(found.to_str()?.to_owned())
}

fn mark(path: &Path) -> Option<(u64, Hash)> {
    let size = path.metadata().ok()?.len();
    let mut read = size.to_le_bytes().to_vec();
    read.extend(ends(path, size).ok()?);
    Some((size, Hash::of(&read)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_gives_every_file_that_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, content: &str| {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write("1/THEME.wav", "one");
        write("2/theme.wav", "one");
        write("3/theme.wav", "two");
        write("3/other.wav", "one");
        write("s/a.01.dpx", "a");
        write("s/a.02.dpx", "b");
        let missing = [
            r"D:\Sons\theme.wav",
            "/gone/none.wav",
            "/gone/a.[01-02].dpx",
        ];
        let found = search(dir.path(), &missing);
        assert!(!found.cut);
        let of = |raw: &str| {
            let of = found.matches.iter().filter(|one| one.path == raw);
            of.collect::<Vec<_>>()
        };
        let themes = of(missing[0]);
        assert_eq!(themes.len(), 3);
        assert_eq!(themes[0].mark, themes[1].mark);
        assert_ne!(themes[0].mark, themes[2].mark);
        assert_eq!(of(missing[1]).len(), 0);
        assert!(of(missing[2])[0].at.ends_with("a.[01-02].dpx"));
        // A disk too large to be read whole is said.
        assert!(search_for(dir.path(), &missing, Duration::ZERO).cut);
        assert!(search(&dir.path().join("none"), &missing).cut);
    }
}
