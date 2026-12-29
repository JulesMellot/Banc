//! The files a timeline uses, found among those of the project: what is
//! here, what can be fetched, and what cannot.
//!
//! The paths come from Resolve, in the form of whichever system imported the
//! clip. They are data to check: only a path that the team or this folder
//! already has goes any further.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Context;
use banc_platform::volume::{UNIX_PATH, WINDOWS_PATH};
use banc_proto::folders::Layout;
use banc_proto::project::{valid_path, Project};
use banc_proto::proxies::{key_of_original, key_of_proxy};
use icu_normalizer::ComposingNormalizerBorrowed;
use serde::Serialize;

pub(super) use super::ingest::plan::fits;
use super::{folder_of, scan, Index, Result, Scan, PARALLEL};

/// What fetching the files of a timeline takes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// To fetch, as paths of the project.
    pub files: Vec<String>,
    pub bytes: u64,
    /// Files already in the folder.
    pub here: usize,
    /// In the project's folder for Resolve, but neither here nor published,
    /// or only a part of an image sequence. As Resolve gives them.
    pub unpublished: Vec<String>,
    /// Here, and not published yet: the other workstations cannot have them.
    /// As paths of the project.
    pub only_here: Vec<String>,
    /// Not here, and retired from the project: nobody receives them, until
    /// someone brings them back. As paths of the project.
    pub retired: Vec<String>,
    /// Outside the project's folder: Banc does not fetch them.
    pub outside: Vec<String>,
    /// Clips still on their proxies, as paths of the project. Their originals
    /// are counted above, when the team has them.
    pub on_proxies: Vec<String>,
    /// Free space on the volume.
    pub available: u64,
    /// Whether the files fit there, counting the second copy that a file
    /// being received takes.
    pub fits: bool,
}

/// Looks, and changes nothing.
pub async fn plan(
    socket: &Path,
    volume: &Path,
    project: &Project,
    paths: &[String],
) -> Result<Plan> {
    let root = folder_of(volume, &project.name)?;
    let mut index = Index::of(project, &root)?;
    index.refresh(socket, project.id).await?;
    let here = if root.is_dir() {
        scan(&root)?
    } else {
        Scan::default()
    };
    let team = index
        .team
        .iter()
        .map(|(path, remote)| (path.as_str(), remote.size))
        .collect();
    let is_retired = |path: &&str| index.team[*path].retired;
    let retired = index.team.keys().map(String::as_str);
    let retired = retired.filter(is_retired).collect();
    let here = here.files.keys().map(String::as_str).collect();
    let volume_text = volume.to_string_lossy();
    let mut plan = sort(
        paths,
        &[&volume_text],
        &project.name,
        project.layout,
        &team,
        &retired,
        &here,
    );
    plan.available = banc_platform::fs::available_space(volume).context("measuring the disk")?;
    let sizes = plan.files.iter().map(|path| team[path.as_str()]).collect();
    plan.fits = fits(on_the_way(sizes), plan.available);
    Ok(plan)
}

/// The space needed at the worst moment: a file takes twice its size until it
/// is in place, and a few are received at once.
fn on_the_way(mut sizes: Vec<u64>) -> u64 {
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let twice = sizes.iter().take(PARALLEL);
    sizes.iter().chain(twice).sum()
}

/// Sorts the paths of Resolve. `team` has the published files with their
/// size, `retired` those of them that are retired, `here` the files of the
/// folder.
fn sort(
    paths: &[String],
    volumes: &[&str],
    project: &str,
    layout: Layout,
    team: &BTreeMap<&str, u64>,
    retired: &BTreeSet<&str>,
    here: &BTreeSet<&str>,
) -> Plan {
    let mut known: BTreeMap<String, &str> = BTreeMap::new();
    for path in team.keys().chain(here) {
        known.entry(same(path)).or_insert(path);
    }
    let mut plan = Plan::default();
    let mut found = BTreeSet::new();
    for raw in paths {
        let Some(path) = inside(raw, volumes, project) else {
            plan.outside.push(raw.clone());
            continue;
        };
        let (files, complete) = lookup(&path, &known, team, here);
        if !complete {
            plan.unpublished.push(raw.clone());
        }
        found.extend(files);
    }
    // Fetched, the original gets under its clip by itself.
    let keys = found
        .iter()
        .filter_map(|path| Some((key_of_proxy(layout, path)?, *path)));
    let on_proxies: BTreeMap<_, _> = keys.collect();
    if !on_proxies.is_empty() {
        let originals = team.keys().filter(|path| {
            let key = key_of_original(layout, path);
            !retired.contains(*path) && key.is_some_and(|key| on_proxies.contains_key(&key))
        });
        found.extend(originals);
        plan.on_proxies = on_proxies.into_values().map(str::to_owned).collect();
    }
    for path in found {
        if here.contains(path) {
            plan.here += 1;
            if !team.contains_key(path) {
                plan.only_here.push(path.to_owned());
            }
        } else if retired.contains(path) {
            plan.retired.push(path.to_owned());
        } else if let Some(size) = team.get(path) {
            plan.files.push(path.to_owned());
            plan.bytes += size;
        }
    }
    plan
}

/// How two spellings of a path compare: macOS and Windows ignore case, and
/// macOS writes an accent as one character or two.
pub(super) fn same(path: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(&path.to_lowercase())
        .into_owned()
}

/// The path inside the project, with `/`, of a path given by Resolve. The
/// volume has two forms, that of macOS and Linux and that of Windows, and a
/// project holds both. `None` for a file elsewhere.
pub(super) fn inside(raw: &str, volumes: &[&str], project: &str) -> Option<String> {
    let slashes = |path: &str| {
        // A Unix name may hold a backslash.
        let windows = path.as_bytes().get(1) == Some(&b':') || path.starts_with(r"\\");
        if windows {
            path.replace('\\', "/")
        } else {
            path.to_owned()
        }
    };
    let raw = slashes(raw);
    let names: Vec<&str> = raw.split('/').collect();
    if names.iter().any(|name| matches!(*name, "." | "..")) {
        return None;
    }
    volumes
        .iter()
        .copied()
        .chain([UNIX_PATH, WINDOWS_PATH])
        .find_map(|volume| {
            let root = format!("{}/{project}", slashes(volume).trim_end_matches('/'));
            let depth = root.split('/').count();
            let start = names.get(..depth)?.join("/");
            (same(&start) == same(&root) && names.len() > depth).then(|| names[depth..].join("/"))
        })
}

/// The files behind a path of Resolve, and whether all of them are known.
fn lookup<'a>(
    path: &str,
    known: &BTreeMap<String, &'a str>,
    team: &BTreeMap<&'a str, u64>,
    here: &BTreeSet<&'a str>,
) -> (Vec<&'a str>, bool) {
    let folded = same(path);
    // As written first: Linux may hold two files that differ by the case.
    let exact = team.get_key_value(path).map(|(path, _)| *path);
    let exact = exact.or_else(|| here.get(path).copied());
    if let Some(file) = exact.or_else(|| known.get(&folded).copied()) {
        let mut files = vec![file];
        if let Some(start) = companions(&folded) {
            files.extend(starting_with(known, &start).map(|(_, path)| path));
        }
        return (files, true);
    }
    let Some(sequence) = Sequence::of(&folded).filter(|_| valid_path(path)) else {
        return (Vec::new(), false);
    };
    let files: Vec<_> = starting_with(known, sequence.start)
        .filter(|(folded, _)| sequence.holds(folded))
        .map(|(_, path)| path)
        .collect();
    let complete = files.len() as u64 == sequence.length();
    (files, complete)
}

fn starting_with<'a, 'b>(
    known: &'b BTreeMap<String, &'a str>,
    start: &'b str,
) -> impl Iterator<Item = (&'b str, &'a str)> + use<'a, 'b> {
    known
        .range::<str, _>((std::ops::Bound::Included(start), std::ops::Bound::Unbounded))
        .take_while(move |(path, _)| path.starts_with(start))
        .map(|(folded, path)| (folded.as_str(), *path))
}

/// How the other files of a clip begin, when Resolve only names one: the
/// segments of a RED clip fill their folder, and a Blackmagic RAW clip keeps
/// its settings in a file beside it.
fn companions(folded: &str) -> Option<String> {
    let (folder, _) = folded.rsplit_once('/')?;
    if folder.ends_with(".rdc") {
        return Some(format!("{folder}/"));
    }
    let clip = folded.strip_suffix(".braw")?;
    Some(format!("{clip}.sidecar"))
}

/// An image sequence as Resolve writes it, `name.[0001-0240].dpx`.
pub(super) struct Sequence<'a> {
    start: &'a str,
    end: &'a str,
    first: u64,
    last: u64,
    /// Fewest digits in a number.
    digits: usize,
}

impl<'a> Sequence<'a> {
    pub(super) fn of(path: &'a str) -> Option<Self> {
        let (start, rest) = path.rsplit_once('[')?;
        let (range, end) = rest.split_once(']')?;
        let (first, last) = range.split_once('-')?;
        let sequence = Self {
            start,
            end,
            first: number(first)?,
            last: number(last)?,
            digits: first.len(),
        };
        (sequence.first <= sequence.last && !end.contains('/')).then_some(sequence)
    }

    pub(super) fn first_image(&self) -> String {
        let Self {
            start,
            end,
            first,
            digits,
            ..
        } = self;
        format!("{start}{first:0digits$}{end}")
    }

    pub(super) fn length(&self) -> u64 {
        (self.last - self.first).saturating_add(1)
    }

    pub(super) fn holds(&self, path: &str) -> bool {
        let digits = path
            .strip_prefix(self.start)
            .and_then(|rest| rest.strip_suffix(self.end));
        digits.is_some_and(|digits| {
            let padded = digits.len() == self.digits
                || (digits.len() > self.digits && !digits.starts_with('0'));
            let number = number(digits);
            padded && number.is_some_and(|number| (self.first..=self.last).contains(&number))
        })
    }
}

/// Digits only: `parse` also takes a sign.
fn number(digits: &str) -> Option<u64> {
    let valid = digits.bytes().all(|b| b.is_ascii_digit());
    valid.then(|| digits.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUSH: &str = "Rushes/D01/CamA/A001.mov";

    fn place(raw: &str) -> Option<String> {
        inside(raw, &["/tmp/volume"], "Film")
    }

    fn sorted(paths: &[&str], team: &[(&str, u64)], here: &[&str]) -> Plan {
        let paths: Vec<_> = paths.iter().map(|path| (*path).to_owned()).collect();
        let team = team.iter().copied().collect();
        let here = here.iter().copied().collect();
        sort(
            &paths,
            &["/tmp/volume"],
            "Film",
            Layout::Classic,
            &team,
            &BTreeSet::new(),
            &here,
        )
    }

    #[test]
    fn a_path_of_any_system_leads_to_the_same_file() {
        for raw in [
            "/Volumes/Banc/Film/Rushes/D01/CamA/A001.mov",
            r"B:\Film\Rushes\D01\CamA\A001.mov",
            "B:/Film/Rushes/D01/CamA/A001.mov",
            "/tmp/volume/Film/Rushes/D01/CamA/A001.mov",
        ] {
            assert_eq!(place(raw).as_deref(), Some(RUSH), "{raw}");
        }
        assert_eq!(
            place(r"b:\film\Rushes\a.mov").as_deref(),
            Some("Rushes/a.mov")
        );
    }

    #[test]
    fn a_clip_on_its_proxy_brings_its_original() {
        let proxy = "Rushes/D01/CamA/Proxy/A001.mp4";
        let raw = format!("/Volumes/Banc/Film/{proxy}");
        let team = [(RUSH, 7), (proxy, 1), ("Rushes/D01/CamA/A002.mov", 9)];
        let plan = sorted(&[&raw], &team, &[proxy]);
        assert_eq!(plan.files, [RUSH]);
        assert_eq!(plan.on_proxies, [proxy]);
        // Nobody published it yet.
        let plan = sorted(&[&raw], &team[1..], &[proxy]);
        assert!(plan.files.is_empty() && plan.on_proxies == [proxy]);
        // A clip on its original has nothing to tell.
        let raw = format!("/Volumes/Banc/Film/{RUSH}");
        assert!(sorted(&[&raw], &team, &[proxy]).on_proxies.is_empty());
    }

    #[test]
    fn a_retired_file_is_named_unless_it_is_here() {
        let paths = ["a.png", "b.png"].map(|name| format!("/Volumes/Banc/Film/{name}"));
        let team = BTreeMap::from([("a.png", 1), ("b.png", 2)]);
        let retired = BTreeSet::from(["a.png", "b.png"]);
        let here = BTreeSet::from(["b.png"]);
        let plan = sort(&paths, &[], "Film", Layout::Classic, &team, &retired, &here);
        assert_eq!(plan.retired, ["a.png"]);
        assert_eq!((plan.files.len(), plan.bytes, plan.here), (0, 0, 1));
        assert!(plan.unpublished.is_empty());
    }

    #[test]
    fn what_is_elsewhere_stays_there() {
        for raw in [
            "/Users/lea/Downloads/a.mov",
            r"C:\Film\a.mov",
            "/Volumes/Banc/Pub/Rushes/a.mov",
            "/Volumes/Banc/Film 2/Rushes/a.mov",
            "/Volumes/Banc/Film",
            "/Volumes/Banc2/Film/a.mov",
            "/Volumes/Banc/Film/../Pub/a.mov",
            r"B:\Film\..\Pub\a.mov",
            "Film/Rushes/a.mov",
            "",
        ] {
            assert_eq!(place(raw), None, "{raw}");
        }
    }

    #[test]
    fn each_file_is_counted_once_and_only_if_it_is_missing() {
        let team = [
            (RUSH, 100),
            ("Rushes/D01/CamA/A002.mov", 20),
            ("Rushes/D01/CamA/A003.mov", 3),
            ("Audio/a.wav", 4),
        ];
        let plan = sorted(
            &[
                "/Volumes/Banc/Film/Rushes/D01/CamA/A001.mov",
                r"B:\Film\Rushes\D01\CamA\A001.mov",
                r"B:\Film\Rushes\D01\CamA\A002.mov",
                "/Volumes/Banc/Film/Audio/a.wav",
                "/Volumes/Banc/Film/Rushes/D01/CamA/new.mov",
                "/Volumes/Banc/Film/Rushes/D01/CamA/lost.mov",
                "/Users/lea/a.mov",
            ],
            &team,
            &["Rushes/D01/CamA/A002.mov", "Rushes/D01/CamA/new.mov"],
        );
        assert_eq!(plan.files, ["Audio/a.wav", RUSH]);
        assert_eq!((plan.bytes, plan.here), (104, 2));
        assert_eq!(
            plan.unpublished,
            ["/Volumes/Banc/Film/Rushes/D01/CamA/lost.mov"]
        );
        assert_eq!(plan.outside, ["/Users/lea/a.mov"]);
    }

    #[test]
    fn case_and_accents_do_not_hide_a_file() {
        // Published by a Mac with the accent apart, read back in one piece.
        let published = "Rushes/E\u{301}te\u{301}/A001.MOV";
        let plan = sorted(
            &["/Volumes/Banc/Film/Rushes/\u{c9}t\u{e9}/A001.mov"],
            &[(published, 1)],
            &[],
        );
        assert_eq!(plan.files, [published]);
        // The exact name wins when both exist.
        let team = [("Rushes/a.mov", 1), ("Rushes/A.mov", 2)];
        let plan = sorted(&["/Volumes/Banc/Film/Rushes/A.mov"], &team, &[]);
        assert_eq!(plan.files, ["Rushes/A.mov"]);
    }

    #[test]
    fn an_image_sequence_is_all_its_images() {
        let team = [
            ("Rushes/s/plan.0009.dpx", 1),
            ("Rushes/s/plan.0010.dpx", 1),
            ("Rushes/s/plan.0011.dpx", 1),
            ("Rushes/s/plan.0012.dpx", 1),
            ("Rushes/s/plan.10.dpx", 1),
            ("Rushes/s/plan.0010.exr", 1),
            ("Rushes/s/plan.+010.dpx", 1),
        ];
        let sequence = r"B:\Film\Rushes\s\plan.[0010-0011].dpx";
        let plan = sorted(&[sequence], &team, &["Rushes/s/plan.0011.dpx"]);
        assert_eq!(plan.files, ["Rushes/s/plan.0010.dpx"]);
        assert_eq!((plan.here, plan.unpublished.len()), (1, 0));

        // Images are missing: the others come, and it is said.
        let longer = "/Volumes/Banc/Film/Rushes/s/plan.[0011-0020].dpx";
        let plan = sorted(&[longer], &team, &[]);
        assert_eq!(plan.files.len(), 2);
        assert_eq!(plan.unpublished, [longer]);

        // Numbers without zeros in front grow.
        let team = [("Rushes/9.png", 1), ("Rushes/10.png", 1)];
        let plan = sorted(&["/Volumes/Banc/Film/Rushes/[9-10].png"], &team, &[]);
        assert_eq!((plan.files.len(), plan.unpublished.len()), (2, 0));

        // A file may really have such a name.
        let name = "Rushes/prise [1-2].mov";
        let plan = sorted(&[&format!("/Volumes/Banc/Film/{name}")], &[(name, 1)], &[]);
        assert_eq!(plan.files, [name]);

        for odd in [
            "a[2-1].png",
            "a[-].png",
            "a[1-x].png",
            "a[1-99999999999999999999].png",
        ] {
            let plan = sorted(&[&format!("/Volumes/Banc/Film/{odd}")], &team, &[]);
            assert_eq!((plan.files.len(), plan.unpublished.len()), (0, 1), "{odd}");
        }
    }

    #[test]
    fn a_clip_of_several_files_comes_whole() {
        let team = [
            ("Rushes/A001.RDC/A001_001.R3D", 1),
            ("Rushes/A001.RDC/A001_002.R3D", 1),
            ("Rushes/A002.RDC/A002_001.R3D", 1),
            ("Rushes/B001.braw", 1),
            ("Rushes/B001.sidecar", 1),
            ("Rushes/B001.wav", 1),
        ];
        let plan = sorted(
            &[
                "/Volumes/Banc/Film/Rushes/A001.RDC/A001_001.R3D",
                "/Volumes/Banc/Film/Rushes/B001.braw",
            ],
            &team,
            &[],
        );
        assert_eq!(
            plan.files,
            [
                "Rushes/A001.RDC/A001_001.R3D",
                "Rushes/A001.RDC/A001_002.R3D",
                "Rushes/B001.braw",
                "Rushes/B001.sidecar",
            ]
        );
    }

    #[test]
    fn the_largest_files_count_twice() {
        assert_eq!(on_the_way(Vec::new()), 0);
        assert_eq!(on_the_way(vec![10]), 20);
        assert_eq!(on_the_way(vec![1, 2, 3, 4, 5, 6]), 21 + 18);
    }
}
