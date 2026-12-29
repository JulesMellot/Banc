//! Which files of a disk go to the rushes, and with which others: a camera
//! card is copied whole, a loose clip with the small files that describe it,
//! an image sequence with all its images.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use banc_proto::folders::Folder;

use super::super::cameras::is_card_folder;
use super::super::consolidate::{folder_for, Skip, CAMERA};
use super::super::is_clutter;
use super::super::originals::Sequence;
use super::super::sort::PRIVATE;

/// Beside the folders of [`is_structure`], at the root of a card.
const BESIDE: &[&str] = &[
    "CANONMSC", "CLIP", "DATABASE", "GENERAL", "LOG", "MISC", "SUB", "THMBNL",
];
const DESCRIPTIONS: &[&str] = &[
    "bin", "cdl", "cpf", "csv", "cube", "dat", "ind", "inf", "lut", "rmd", "sidecar", "thm", "txt",
    "xml",
];

/// Files copied together, from one folder of the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub root: PathBuf,
    /// `None`: the whole folder.
    pub only: Option<BTreeSet<String>>,
}

fn extension(path: &Path) -> String {
    let extension = path.extension().unwrap_or_default();
    extension.to_string_lossy().to_lowercase()
}

/// The visible entries of a folder, and whether each is a folder. Without the
/// links: a copy follows none.
type Entries = Rc<Vec<(String, bool)>>;

fn list(folder: &Path) -> Option<Entries> {
    let read = |entry: io::Result<fs::DirEntry>| {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        let name = entry.file_name().to_str()?.to_owned();
        Some((name, kind.is_dir(), kind.is_symlink()))
    };
    let all: Option<Vec<_>> = fs::read_dir(folder).ok()?.map(read).collect();
    let visible = all?.into_iter().filter(|one| !one.2 && !is_clutter(&one.0));
    Some(Rc::new(visible.map(|one| (one.0, one.1)).collect()))
}

/// The folders already read. Hundreds of clips lie in one, maybe on a
/// network share.
#[derive(Debug, Default)]
pub struct Disk(RefCell<BTreeMap<PathBuf, Option<Entries>>>);

/// A folder that only a camera makes, by the names that sort what is dropped.
/// Those must be in capitals here, as cameras write them, because nobody
/// showed this folder: `/private` is one of macOS, and `Contents` one of its
/// applications.
fn is_structure(name: &str, extension: &str) -> bool {
    let end = name.to_ascii_lowercase();
    end.ends_with(".rdc")
        || end.ends_with(".rdm")
        || (name == name.to_ascii_uppercase()
            && (is_card_folder(name)
                || name.eq_ignore_ascii_case(PRIVATE)
                || (name == "CONTENTS" && extension == "mxf")))
}

impl Disk {
    /// `None` if the folder cannot be read whole.
    fn entries(&self, folder: &Path) -> Option<Entries> {
        if let Some(known) = self.0.borrow().get(folder) {
            return known.clone();
        }
        let read = list(folder);
        self.0.borrow_mut().insert(folder.to_owned(), read.clone());
        read
    }

    /// The card that a file lies in: the parent of the folders that the camera
    /// made, if there is nothing else beside them, or the first of them.
    fn card(&self, path: &Path) -> Option<PathBuf> {
        let end = extension(path);
        let name = |folder: &Path| {
            let name = folder.file_name().and_then(OsStr::to_str);
            name.is_some_and(|name| is_structure(name, &end))
        };
        let top = path.ancestors().skip(1).filter(|one| name(one)).last()?;
        let parent = top.parent().filter(|parent| parent.parent().is_some());
        let is_card = |parent: &&Path| {
            self.entries(parent).is_some_and(|entries| {
                entries.iter().all(|(name, is_folder)| {
                    if *is_folder {
                        is_structure(name, "mxf") || BESIDE.contains(&&**name)
                    } else {
                        DESCRIPTIONS.contains(&&*extension(Path::new(name)))
                    }
                })
            })
        };
        Some(parent.filter(is_card).unwrap_or(top).to_owned())
    }

    /// Whether a folder holds nothing but clips and what describes them.
    fn is_only_clips(&self, folder: &Path) -> bool {
        let is_clip = |name: &str| {
            let end = extension(Path::new(name));
            DESCRIPTIONS.contains(&&*end)
                || CAMERA.contains(&&*end)
                || folder_for(Path::new(name)) == Ok(Folder::Media)
        };
        self.entries(folder).is_some_and(|entries| {
            entries.iter().all(|(name, is_folder)| {
                let proxies = || {
                    let inside = name.eq_ignore_ascii_case("proxy");
                    let inside = inside.then(|| self.entries(&folder.join(name))).flatten();
                    inside
                        .is_some_and(|files| files.iter().all(|(name, sub)| !sub && is_clip(name)))
                };
                if *is_folder {
                    proxies()
                } else {
                    is_clip(name)
                }
            })
        })
    }

    /// The clip and the small files that describe it: `A001.sidecar`,
    /// `C0001M01.XML`.
    fn with_descriptions(&self, folder: &Path, name: &str) -> BTreeSet<String> {
        let stem = Path::new(name).file_stem().unwrap_or_default();
        let stem = stem.to_string_lossy().into_owned();
        let describes = |other: &str| {
            let path = Path::new(other);
            let start = path.file_stem().unwrap_or_default().to_string_lossy();
            DESCRIPTIONS.contains(&&*extension(path))
                && start
                    .strip_prefix(&*stem)
                    .is_some_and(|rest| ["", "M01"].contains(&rest))
        };
        let mut files: BTreeSet<_> = self
            .entries(folder)
            .iter()
            .flat_map(|entries| entries.iter())
            .filter(|(other, is_folder)| !is_folder && describes(other))
            .map(|(other, _)| other.clone())
            .collect();
        files.insert(name.to_owned());
        files
    }

    /// What goes with a file that a person wants among the rushes. `None` for a
    /// name that Banc cannot write.
    pub fn loose(&self, path: &Path) -> Option<Group> {
        let root = path.parent()?.to_owned();
        let name = path.file_name()?.to_str()?;
        Some(Group {
            only: Some(self.with_descriptions(&root, name)),
            root,
        })
    }

    /// What goes with a file of a camera, `None` for any other file. `path` has
    /// no link.
    pub fn group_of(&self, path: &Path) -> Option<Group> {
        if let Some(root) = self.card(path) {
            return Some(Group { root, only: None });
        }
        if folder_for(path) != Err(Skip::Camera) {
            return None;
        }
        let loose = self.loose(path)?;
        // The folder of a card that was copied by hand.
        if CAMERA.contains(&&*extension(path)) && self.is_only_clips(&loose.root) {
            return Some(Group {
                only: None,
                ..loose
            });
        }
        Some(loose)
    }

    /// The images of a sequence, `folder` without links. `None` if one is
    /// missing: a hole is said, not copied.
    pub fn images(&self, folder: &Path, raw: &str) -> Option<Group> {
        let name = raw.rsplit(['/', '\\']).next()?;
        let sequence = Sequence::of(name)?;
        let images: BTreeSet<_> = self
            .entries(folder)?
            .iter()
            .filter(|(name, is_folder)| !is_folder && sequence.holds(name))
            .map(|(name, _)| name.clone())
            .collect();
        let whole = images.len() as u64 == sequence.length();
        whole.then(|| Group {
            root: folder.to_owned(),
            only: Some(images),
        })
    }
}

/// Groups that overlap become one, so that no file is copied twice.
#[derive(Debug, Default)]
pub struct Groups(BTreeMap<PathBuf, Option<BTreeSet<String>>>);

impl Groups {
    pub fn add(&mut self, group: Group) {
        match (self.0.get_mut(&group.root), group.only) {
            (Some(Some(known)), Some(only)) => known.extend(only),
            (_, None) => {
                self.0.insert(group.root, None);
            }
            (None, only) => {
                self.0.insert(group.root, only);
            }
            (Some(None), Some(_)) => {}
        }
    }

    /// A folder inside a card that is copied whole goes with it.
    pub fn merge(&mut self) {
        let whole = self.0.iter().filter(|(_, only)| only.is_none());
        let whole: Vec<_> = whole.map(|(root, _)| root.clone()).collect();
        self.0
            .retain(|root, _| !whole.iter().any(|one| one != root && root.starts_with(one)));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&PathBuf, Option<&BTreeSet<String>>)> {
        self.0.iter().map(|(root, only)| (root, only.as_ref()))
    }

    /// The group that copies this file, and the path of the file in it.
    pub fn holding(&self, path: &Path) -> Option<(&Path, String)> {
        path.ancestors().skip(1).find_map(|root| {
            let (root, only) = self.0.get_key_value(root)?;
            let names = path.strip_prefix(root).ok()?.iter();
            let names: Option<Vec<_>> = names.map(OsStr::to_str).collect();
            let relative = names?.join("/");
            let holds = only.as_ref().is_none_or(|only| only.contains(&relative));
            holds.then_some((&**root, relative))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Drive(tempfile::TempDir);

    impl Drive {
        fn with(files: &[&str]) -> Self {
            let disk = Self(tempfile::tempdir().unwrap());
            for file in files {
                let path = disk.at(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, file).unwrap();
            }
            disk
        }

        fn at(&self, path: &str) -> PathBuf {
            self.0.path().join("disk").join(path)
        }

        /// The folder copied with a file, and the files named in it.
        fn group(&self, path: &str) -> Option<(String, Option<Vec<String>>)> {
            let group = Disk::default().group_of(&self.at(path))?;
            let root = group.root.strip_prefix(self.at("")).unwrap();
            let only = group.only.map(|only| only.into_iter().collect());
            Some((root.to_str().unwrap().replace('\\', "/"), only))
        }
    }

    #[test]
    fn a_file_of_a_card_brings_the_whole_card() {
        let disk = Drive::with(&[
            "sony/PRIVATE/M4ROOT/CLIP/C0001.MP4",
            "sony/PRIVATE/M4ROOT/CLIP/C0001M01.XML",
            "sony/DCIM/a.jpg",
            "red/A001.RDM/A001_C001.RDC/A001_C001_001.R3D",
            "p2/CONTENTS/VIDEO/0001.MXF",
            "p2/LASTCLIP.TXT",
        ]);
        for (file, root) in [
            ("sony/PRIVATE/M4ROOT/CLIP/C0001.MP4", "sony"),
            ("red/A001.RDM/A001_C001.RDC/A001_C001_001.R3D", "red"),
            ("p2/CONTENTS/VIDEO/0001.MXF", "p2"),
        ] {
            assert_eq!(disk.group(file), Some((root.to_owned(), None)), "{file}");
        }
    }

    /// A disk with a card in a folder among others: the others stay.
    #[test]
    fn what_is_beside_a_card_is_not_taken_with_it() {
        let disk = Drive::with(&["DCIM/100GOPRO/GX01.MP4", "Factures/a.pdf"]);
        let group = disk.group("DCIM/100GOPRO/GX01.MP4");
        assert_eq!(group, Some(("DCIM".to_owned(), None)));
        // The folder of an application, and one of macOS.
        let disk = Drive::with(&["A.app/Contents/a.mov", "private/b.mov"]);
        assert_eq!(disk.group("A.app/Contents/a.mov"), None);
        assert_eq!(disk.group("private/b.mov"), None);
    }

    /// The same names as those that sort what is dropped, as cameras write
    /// them.
    #[test]
    fn folders_of_cameras_are_in_capitals() {
        for name in ["M4ROOT", "DCIM", "MP_ROOT", "PRIVATE", "A001.RDC"] {
            assert!(is_structure(name, "mp4"), "{name}");
        }
        for name in ["dcim", "Private", "CONTENTS", "Contents", "CLIP"] {
            assert!(!is_structure(name, "mp4"), "{name}");
        }
        assert!(is_structure("CONTENTS", "mxf"));
    }

    #[test]
    fn camera_files_copied_by_hand() {
        let disk = Drive::with(&[
            "J1/A001.braw",
            "J1/A001.sidecar",
            "J1/A002.braw",
            "J1/Proxy/A001.mov",
            "vrac/A003.braw",
            "vrac/A003.sidecar",
            "vrac/A004.braw",
            "vrac/theme.wav",
            "vrac/C0001.MP4",
            "vrac/C0001M01.XML",
        ]);
        assert_eq!(disk.group("J1/A001.braw"), Some(("J1".to_owned(), None)));
        let only = |files: &[&str]| {
            let files = files.iter().map(|file| (*file).to_owned()).collect();
            Some(("vrac".to_owned(), Some(files)))
        };
        assert_eq!(
            disk.group("vrac/A003.braw"),
            only(&["A003.braw", "A003.sidecar"])
        );
        assert_eq!(
            disk.group("vrac/C0001.MP4"),
            only(&["C0001.MP4", "C0001M01.XML"])
        );
        assert_eq!(disk.group("vrac/theme.wav"), None);
    }

    #[test]
    fn a_sequence_is_taken_whole_or_not_at_all() {
        let disk = Drive::with(&[
            "s/a.0001.dpx",
            "s/a.0002.dpx",
            "s/a.0003.dpx",
            "s/b.0001.dpx",
        ]);
        let images = |name| Disk::default().images(&disk.at("s"), &format!("/elsewhere/{name}"));
        let group = images("a.[0001-0002].dpx").unwrap();
        let expected = ["a.0001.dpx", "a.0002.dpx"].map(str::to_owned);
        assert_eq!(group.only, Some(BTreeSet::from(expected)));
        assert_eq!(images("a.[0001-0004].dpx"), None);
    }

    #[test]
    fn no_file_is_copied_twice() {
        let only = |root: &str, files: &[&str]| Group {
            root: root.into(),
            only: Some(files.iter().map(|file| (*file).to_owned()).collect()),
        };
        let mut groups = Groups::default();
        groups.add(only("/d/vrac", &["a"]));
        groups.add(only("/d/vrac", &["b"]));
        groups.add(only("/d/card/CLIP", &["c"]));
        groups.add(Group {
            root: "/d/card".into(),
            only: None,
        });
        groups.merge();
        assert_eq!(groups.iter().count(), 2);
        let holding = |path: &str| {
            let (root, relative) = groups.holding(Path::new(path))?;
            Some((root.to_str().unwrap().to_owned(), relative))
        };
        let found = |root: &str, path: &str| Some((root.to_owned(), path.to_owned()));
        assert_eq!(holding("/d/vrac/b"), found("/d/vrac", "b"));
        assert_eq!(holding("/d/vrac/x"), None);
        assert_eq!(holding("/d/card/CLIP/c"), found("/d/card", "CLIP/c"));
    }
}
