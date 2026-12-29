//! The folders of a project: the only place that names them, for the two
//! layouts that live side by side. `ui/src/lib/folders.ts` says the same to the
//! window and to the web admin, and `tests/folders.json` holds both to it.
//!
//! A project keeps for good the layout it was created with: the paths that
//! Resolve keeps contain the names. The class of a file follows from its path
//! *and* its layout. What a layout says of a path never changes once projects
//! have it, or two machines of a team would not agree: a new rule needs a new
//! layout.

use serde::{Deserialize, Serialize};

use crate::project::Class;

/// In [`crate::project::LOCAL_DIR`], the layout of the project, for the
/// programs that do not ask the server. Absent: [`Layout::Classic`].
pub const LAYOUT: &str = "layout";
/// Beside the originals, in both layouts: Resolve looks for them there.
pub const PROXY: &str = "Proxy";
/// The folder of the drawings of a review, in the one of the graphics.
pub const REVIEW: &str = "Banc review";
/// What a person names `Carte20261224` is not a number of ours.
const LAST_CARD: u32 = 999;

/// Which names the folders of a project have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// `Rushes/D01/CamA/Carte01`. Of every project made before the other one,
    /// or by a workstation that does not know it.
    #[default]
    Classic,
    /// `01_RUSHES/D01/CAM_A/CARD_01`. The server only shows such a project to
    /// the programs that say they know it.
    Numbered,
}

/// The folders at the top of a project, whatever their names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Folder {
    Rushes,
    Audio,
    Graphics,
    /// Added videos: stock, archives.
    Media,
    Exports,
}

/// What a folder of sounds holds, when its name says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Sound {
    Music,
    Voice,
    Effects,
}

impl Sound {
    /// Whole words only, in lower case and without accents. `Son` or
    /// `Ambiances` say nothing sure.
    const WORDS: [(Self, &'static [&'static str]); 3] = [
        (
            Self::Music,
            &["music", "musics", "musique", "musiques", "soundtrack"],
        ),
        (
            Self::Voice,
            &["voice", "voices", "voiceover", "voix", "vo", "narration"],
        ),
        (
            Self::Effects,
            &["sfx", "bruitage", "bruitages", "foley", "soundfx"],
        ),
    ];

    fn folder(self) -> &'static str {
        match self {
            Self::Music => "02_AUDIO/MUSIC",
            Self::Voice => "02_AUDIO/VOICE",
            Self::Effects => "02_AUDIO/SFX",
        }
    }

    fn of_word(word: &str) -> Option<Self> {
        let word = word.to_lowercase();
        let known = Self::WORDS.iter();
        let mut known = known.filter(|(_, words)| words.contains(&&*word));
        known.next().map(|(kind, _)| *kind)
    }
}

/// `01_RUSH`, `Rushes` or `rush` for the stem `rush`: a person who makes the
/// folder by hand does not always write it as Banc does.
fn is_near(name: &str, stem: &str) -> bool {
    let name = name.to_lowercase();
    let word = name
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .trim_start_matches([' ', '_', '-']);
    word.strip_prefix(stem)
        .is_some_and(|end| ["", "s", "es"].contains(&end))
}

fn starts_with<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let end = text.get(start.len()..)?;
    text.get(..start.len())?
        .eq_ignore_ascii_case(start)
        .then_some(end)
}

/// A number without a sign, from 1.
fn number(digits: &str) -> Option<u32> {
    let number = digits.parse().ok()?;
    (digits.bytes().all(|c| c.is_ascii_digit()) && number > 0).then_some(number)
}

impl Layout {
    pub fn is_classic(&self) -> bool {
        *self == Self::Classic
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Numbered => "numbered",
        }
    }

    pub fn folder(self, folder: Folder) -> &'static str {
        match (self, folder) {
            (Self::Classic, Folder::Rushes) => "Rushes",
            (Self::Classic, Folder::Audio) => "Audio",
            (Self::Classic, Folder::Graphics) => "Graphics",
            (Self::Classic, Folder::Media) => "Media",
            (Self::Classic, Folder::Exports) => "Exports",
            (Self::Numbered, Folder::Rushes) => "01_RUSHES",
            (Self::Numbered, Folder::Audio) => "02_AUDIO",
            (Self::Numbered, Folder::Graphics) => "03_GRAPHICS",
            (Self::Numbered, Folder::Media) => "04_VIDEOS",
            (Self::Numbered, Folder::Exports) => "05_EXPORTS",
        }
    }

    /// Made in every project, empty ones included, so that a person can put
    /// files in the right place by hand.
    pub fn created(self) -> &'static [&'static str] {
        match self {
            Self::Classic => &["Rushes", "Audio", "Graphics", "Media", "Exports"],
            Self::Numbered => &[
                "01_RUSHES",
                "02_AUDIO/MUSIC",
                "02_AUDIO/VOICE",
                "02_AUDIO/SFX",
                "03_GRAPHICS",
                "04_VIDEOS",
                "05_EXPORTS",
            ],
        }
    }

    /// Whether the first folder of a path is this one.
    fn is_folder(self, name: &str, folder: Folder) -> bool {
        if name.eq_ignore_ascii_case(self.folder(folder)) {
            return true;
        }
        // An older agent reads `Export/` of a classic project as media, for
        // good: see `misplaced_export`. Everyone who sees a numbered project
        // follows the same rule from the start.
        self == Self::Numbered
            && match folder {
                Folder::Rushes => is_near(name, "rush"),
                Folder::Exports => is_near(name, "export"),
                _ => false,
            }
    }

    /// How a file is distributed and whether it may change.
    pub fn class_of(self, path: &str) -> Class {
        let mut folders = path.split('/');
        let file = folders.next_back();
        debug_assert!(file.is_some());
        let Some(first) = folders.next() else {
            return Class::Media;
        };
        if self.is_folder(first, Folder::Rushes) {
            if folders.any(|folder| folder.eq_ignore_ascii_case(PROXY)) {
                Class::Proxy
            } else {
                Class::Original
            }
        } else if self.is_folder(first, Folder::Exports) {
            Class::Export
        } else {
            Class::Media
        }
    }

    /// Where a file was probably meant to go, for one in `Export/` or
    /// `05_EXPORTS/` of a classic project. It stays a media file for everyone,
    /// and no link shows it: Banc offers to put it in the right folder.
    pub fn misplaced_export(self, path: &str) -> Option<String> {
        let (first, rest) = path.split_once('/')?;
        let is_misplaced = is_near(first, "export") && self.class_of(path) != Class::Export;
        is_misplaced.then(|| format!("{}/{rest}", self.folder(Folder::Exports)))
    }

    /// The folder of a camera, where its cards go, or `None` for a day or a
    /// camera that cannot be.
    ///
    /// Capitals only: two spellings of a camera would be one folder on macOS
    /// and Windows, and two on Linux.
    pub fn camera(self, day: u16, camera: &str) -> Option<String> {
        let valid = (1..=999).contains(&day)
            && (1..=8).contains(&camera.len())
            && camera.bytes().all(|c| c.is_ascii_alphanumeric());
        let rushes = self.folder(Folder::Rushes);
        let start = match self {
            Self::Classic => "Cam",
            Self::Numbered => "CAM_",
        };
        valid.then(|| format!("{rushes}/D{day:02}/{start}{}", camera.to_ascii_uppercase()))
    }

    /// Whether a folder of a day is one of a camera.
    pub fn is_camera(self, name: &str) -> bool {
        let start = match self {
            Self::Classic => "cam",
            Self::Numbered => "cam_",
        };
        starts_with(name, start).is_some_and(|camera| !camera.is_empty())
    }

    /// The shooting day of a path of the project.
    pub fn day_of(self, path: &str) -> Option<u16> {
        let (first, rest) = path.split_once('/')?;
        if !first.eq_ignore_ascii_case(self.folder(Folder::Rushes)) {
            return None;
        }
        let day = number(starts_with(rest.split('/').next()?, "d")?)?;
        u16::try_from(day).ok().filter(|day| *day <= 999)
    }

    fn card_start(self) -> &'static str {
        match self {
            Self::Classic => "Carte",
            Self::Numbered => "CARD_",
        }
    }

    /// The name of the folder of a card in the one of its camera. `None`
    /// after the last number.
    pub fn card(self, number: u32) -> Option<String> {
        let start = self.card_start();
        (1..=LAST_CARD)
            .contains(&number)
            .then(|| format!("{start}{number:02}"))
    }

    pub fn card_number(self, name: &str) -> Option<u32> {
        number(starts_with(name, self.card_start())?).filter(|number| *number <= LAST_CARD)
    }

    /// The bins of a folder in the Media Pool of Resolve. Those of a classic
    /// project start with the day of the rushes, the others are the folders.
    pub fn bins(self, folder: &str) -> Vec<String> {
        let names = || folder.split('/').filter(|name| !name.is_empty());
        let of_rushes = names().count() > 1
            && names()
                .next()
                .is_some_and(|first| self.is_folder(first, Folder::Rushes));
        let skipped = usize::from(self == Self::Classic && of_rushes);
        names().skip(skipped).map(str::to_owned).collect()
    }

    /// Where the sounds of a folder go, from the names that lead to it: into
    /// the music, the voices or the effects when they say one of these and no
    /// other.
    pub fn sounds<'a>(self, folders: impl IntoIterator<Item = &'a str>) -> &'static str {
        let mut said = None;
        if self == Self::Numbered {
            for name in folders {
                let words = name.split(|c: char| !c.is_alphanumeric());
                for kind in words.filter_map(Sound::of_word) {
                    if said.is_some_and(|said| said != kind) {
                        return self.folder(Folder::Audio);
                    }
                    said = Some(kind);
                }
            }
        }
        said.map_or(self.folder(Folder::Audio), Sound::folder)
    }

    /// Whether a folder of a person would only say again where it goes:
    /// `Audio`, `02_AUDIO` or `Musiques` in `02_AUDIO/MUSIC`.
    pub fn says_again(self, name: &str, target: &str) -> bool {
        let is_named = |part: &str| {
            let word = part.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_');
            [part, word]
                .iter()
                .any(|one| name.eq_ignore_ascii_case(one))
        };
        target.split('/').any(is_named)
            || (self == Self::Numbered
                && Sound::of_word(name).is_some_and(|kind| kind.folder() == target))
    }

    /// The folder of the pictures that Banc makes from the drawings of a
    /// review, so that every workstation gets them as any other picture.
    /// `bridge.py` has the same.
    pub fn review_pictures(self) -> String {
        format!("{}/{REVIEW}", self.folder(Folder::Graphics))
    }
}

impl std::str::FromStr for Layout {
    type Err = UnknownLayout;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.trim() {
            "classic" => Ok(Self::Classic),
            "numbered" => Ok(Self::Numbered),
            _ => Err(UnknownLayout),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("a layout of folders that this version does not know")]
pub struct UnknownLayout;

/// Whether a folder may hold the rushes of a project, in any layout, to look
/// at a path whose project is not known yet. `rushes.py` has the same.
pub fn may_hold_rushes(name: &str) -> bool {
    is_near(name, "rush")
}

/// Whether a folder is the one of the review pictures, in any layout.
pub(crate) fn is_review_pictures(folder: &str) -> bool {
    [Layout::Classic, Layout::Numbered]
        .iter()
        .any(|layout| folder.eq_ignore_ascii_case(&layout.review_pictures()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [Layout; 2] = [Layout::Classic, Layout::Numbered];

    #[derive(Deserialize)]
    struct Cases {
        folders: Vec<Names>,
        places: Vec<Placed>,
        paths: Vec<Case>,
    }

    #[derive(Deserialize)]
    struct Names {
        layout: Layout,
        rushes: String,
        audio: String,
        graphics: String,
        media: String,
        exports: String,
    }

    #[derive(Deserialize)]
    struct Placed {
        layout: Layout,
        path: String,
        day: Option<u16>,
        camera: Option<String>,
        card: Option<u32>,
    }

    #[derive(Deserialize)]
    struct Case {
        layout: Layout,
        path: String,
        class: Class,
        #[serde(default)]
        belongs: Option<String>,
    }

    #[test]
    fn the_interface_and_the_programs_agree() {
        let cases: Cases = serde_json::from_str(include_str!("../tests/folders.json")).unwrap();
        for one in cases.folders {
            for (folder, name) in [
                (Folder::Rushes, one.rushes),
                (Folder::Audio, one.audio),
                (Folder::Graphics, one.graphics),
                (Folder::Media, one.media),
                (Folder::Exports, one.exports),
            ] {
                assert_eq!(one.layout.folder(folder), name);
            }
        }
        for case in cases.places {
            let Placed { layout, path, .. } = &case;
            assert_eq!(layout.day_of(path), case.day, "{path}");
            let Some(day) = case.day else { continue };
            let mut parts = path.split('/').skip(2);
            let camera = parts.next().unwrap();
            assert_eq!(layout.is_camera(camera), case.camera.is_some(), "{path}");
            if let Some(name) = &case.camera {
                let folder = layout.camera(day, name).unwrap();
                assert!(folder.to_lowercase().ends_with(&camera.to_lowercase()));
                let card = parts.next().and_then(|name| layout.card_number(name));
                assert_eq!(card, case.card, "{path}");
            }
        }
        for case in cases.paths {
            let Case { layout, path, .. } = &case;
            assert_eq!(layout.class_of(path), case.class, "{layout:?} {path}");
            assert_eq!(
                layout.misplaced_export(path),
                case.belongs,
                "{layout:?} {path}"
            );
        }
    }

    #[test]
    fn every_folder_that_is_made_has_the_class_of_its_name() {
        for layout in BOTH {
            for folder in layout.created() {
                let class = layout.class_of(&format!("{folder}/a.mov"));
                let first = folder.split('/').next().unwrap();
                let expected = if first == layout.folder(Folder::Rushes) {
                    Class::Original
                } else if first == layout.folder(Folder::Exports) {
                    Class::Export
                } else {
                    Class::Media
                };
                assert_eq!(class, expected, "{folder}");
                assert!(crate::project::valid_path(folder));
            }
            assert_eq!(layout.as_str().parse::<Layout>().unwrap(), layout);
        }
        assert!("of_a_later_version".parse::<Layout>().is_err());
    }

    #[test]
    fn a_card_has_its_folder_and_its_bins() {
        for (layout, camera, card, bins) in [
            (
                Layout::Classic,
                "Rushes/D03/CamA",
                "Carte02",
                &["D03", "CamA", "Carte02"][..],
            ),
            (
                Layout::Numbered,
                "01_RUSHES/D03/CAM_A",
                "CARD_02",
                &["01_RUSHES", "D03", "CAM_A", "CARD_02"],
            ),
        ] {
            assert_eq!(layout.camera(3, "a").as_deref(), Some(camera));
            assert_eq!(layout.card(2).as_deref(), Some(card));
            assert_eq!(layout.card_number(card), Some(2));
            assert_eq!(layout.card_number(&card.to_lowercase()), Some(2));
            let folder = format!("{camera}/{card}");
            assert_eq!(layout.bins(&folder), bins);
            assert_eq!(layout.day_of(&folder), Some(3));
            assert_eq!(layout.day_of(&folder.to_lowercase()), Some(3));
            assert!(layout.is_camera(camera.rsplit('/').next().unwrap()));
            assert_eq!(layout.camera(0, "A"), None);
            assert_eq!(layout.camera(1, "A B"), None);
            assert_eq!(layout.card(0), None);
            assert_eq!(layout.card(1000), None);
        }
        for name in [
            "Carte02",
            "CARD_",
            "CARD_0",
            "CARD_+5",
            "CARD_1000",
            "CARD_05b",
            "CARD_é5",
        ] {
            assert_eq!(Layout::Numbered.card_number(name), None, "{name}");
        }
        assert!(!Layout::Numbered.is_camera("CAM_"));
    }

    #[test]
    fn the_bins_are_the_folders() {
        for (layout, folder, bins) in [
            (Layout::Classic, "Rushes", &["Rushes"][..]),
            (Layout::Classic, "Audio/Musiques", &["Audio", "Musiques"]),
            (Layout::Classic, "", &[]),
            (Layout::Numbered, "01_RUSHES", &["01_RUSHES"]),
            (Layout::Numbered, "02_AUDIO/MUSIC", &["02_AUDIO", "MUSIC"]),
        ] {
            assert_eq!(layout.bins(folder), bins, "{folder}");
        }
    }

    #[test]
    fn sounds_are_only_told_apart_when_their_folders_say_so() {
        let of = |names: &[&str]| Layout::Numbered.sounds(names.iter().copied());
        assert_eq!(of(&["Musiques"]), "02_AUDIO/MUSIC");
        assert_eq!(of(&["Film", "03 - Musique du film"]), "02_AUDIO/MUSIC");
        assert_eq!(of(&["VOIX_OFF"]), "02_AUDIO/VOICE");
        assert_eq!(of(&["Sons", "SFX"]), "02_AUDIO/SFX");
        for unsure in [
            &[][..],
            &["Sons"],
            &["Ambiances"],
            &["Voyage"],
            &["Musicien"],
            &["Musiques", "Voix"],
            &["Musique et voix"],
        ] {
            assert_eq!(of(unsure), "02_AUDIO", "{unsure:?}");
        }
        assert_eq!(Layout::Classic.sounds(["Musiques"]), "Audio");
    }

    #[test]
    fn a_folder_is_not_named_twice() {
        let again = |name, target| Layout::Numbered.says_again(name, target);
        assert!(again("Musiques", "02_AUDIO/MUSIC"));
        assert!(again("audio", "02_AUDIO/MUSIC"));
        assert!(again("Audio", "02_AUDIO"));
        assert!(again("04_videos", "04_VIDEOS"));
        assert!(again("Graphics", "03_GRAPHICS"));
        assert!(!again("Musique du film", "02_AUDIO/MUSIC"));
        assert!(!again("Voix", "02_AUDIO/MUSIC"));
        assert!(Layout::Classic.says_again("audio", "Audio"));
        assert!(!Layout::Classic.says_again("Musiques", "Audio"));
    }
}
