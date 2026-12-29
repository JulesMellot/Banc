//! Finds a clip of a project by what one remembers of it: its name, its day,
//! its camera, its card, a time code, or what the camera wrote in it. Only
//! looks, at what is already known here.
//!
//! Everything a clip can be found by is one line of text ([`Clip::text`]),
//! made here. What was typed is compared to it by [`Query`], and by
//! `ui/src/lib/find.ts` in the window, which has the whole list and answers
//! while one types. `tests/find.json` holds both to the same answers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use banc_platform::volume::is_present;
use banc_proto::clip::ClipFacts;
use banc_proto::folders::Layout;
use banc_proto::project::{Class, Project};
use banc_proto::proxies::{is_movie, key_of_clip, key_of_original, key_of_proxy};
use icu_normalizer::DecomposingNormalizerBorrowed;
use serde::{Deserialize, Serialize};

use super::clips::Clips;
use super::notes::Notes;
use super::{scan, Index, Result, Scan, NO_NUMBER};

const DAY: u32 = 24 * 3600;

/// A clip of the rushes, on this workstation or not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Of the rush, or of its proxy as long as the team has nothing else.
    pub path: String,
    pub size: u64,
    /// On this workstation.
    pub here: bool,
    /// The proxy that the team has.
    pub proxy: Option<String>,
    pub proxy_here: bool,
    pub facts: ClipFacts,
    /// A good take: a person said so, or else the camera did.
    #[serde(default)]
    pub good: bool,
    /// What a person wrote of it, on one line.
    #[serde(default)]
    pub note: String,
    /// What it is found by, as [`folded`] writes it.
    pub text: String,
    /// The seconds of the day that its time code covers. The end may be in
    /// the next day.
    pub time: Option<(u32, u32)>,
}

/// Without accents nor capitals, however they were written.
fn folded(text: &str) -> String {
    let text = DecomposingNormalizerBorrowed::new_nfd().normalize(text);
    text.chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// `2.8`, `35`, `23.976`.
fn number(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    let short = text.trim_end_matches('0').trim_end_matches('.');
    if digits == 0 { &text } else { short }.to_owned()
}

/// `CARD_02` is also `card2`, and `D03` is `d3`.
fn short_name(folder: &str) -> String {
    let start = folder.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = folder[start.len()..].trim_start_matches('0');
    format!("{}{digits}", start.replace(['_', ' '], ""))
}

/// Everything a clip is found by.
fn text(path: &str, facts: &ClipFacts) -> String {
    let mut words = vec![path.to_owned()];
    let (folder, _) = path.rsplit_once('/').unwrap_or_default();
    words.extend(folder.split('/').skip(1).map(short_name));
    let said = [
        &facts.make,
        &facts.model,
        &facts.reel,
        &facts.clip,
        &facts.scene,
        &facts.take,
        &facts.recorded,
        &facts.timecode,
        &facts.codec,
        &facts.lens,
        &facts.gamma,
        &facts.gamut,
        &facts.lut,
    ];
    words.extend(said.into_iter().flatten().cloned());
    if let (Some(scene), Some(take)) = (&facts.scene, &facts.take) {
        words.push(format!("{scene}/{take}"));
    }
    if let (Some(width), Some(height)) = (facts.width, facts.height) {
        words.push(format!("{width}x{height}"));
    }
    for rate in [facts.rate, facts.sensor_rate].into_iter().flatten() {
        words.push(format!("{}fps", number(rate.fps(), 3)));
    }
    if let Some(iso) = facts.iso {
        words.push(format!("iso{iso} {iso}iso"));
    }
    if let Some(kelvins) = facts.white_balance {
        words.push(format!("{kelvins}k"));
    }
    if let Some(stop) = facts.f_stop {
        words.push(format!("f{0} f/{0}", number(stop, 1)));
    }
    if let Some(stop) = facts.t_stop {
        words.push(format!("t{0} t/{0}", number(stop, 1)));
    }
    if let Some(length) = facts.focal_length {
        words.push(format!("{}mm", number(length, 1)));
    }
    if let Some(angle) = facts.shutter.and_then(|shutter| shutter.angle) {
        words.push(format!("{}°", number(angle, 1)));
    }
    if let Some(speed) = facts.shutter.and_then(|shutter| shutter.speed) {
        words.push(format!("1/{}", number(speed, 0)));
    }
    folded(&words.join(" "))
}

/// The numbers of `10:12`, `10:12:05` or `10:12:05:12`.
fn numbers(text: &str) -> Option<Vec<u32>> {
    let parts: Vec<_> = text.split([':', ';', '.']).collect();
    let is_time = text.contains(':')
        && (2..=4).contains(&parts.len())
        && parts.iter().enumerate().all(|(at, part)| {
            let digits = part.bytes().all(|b| b.is_ascii_digit());
            digits && (part.len() == 2 || (at == 0 && part.len() == 1))
        });
    if !is_time {
        return None;
    }
    parts.iter().map(|part| part.parse().ok()).collect()
}

fn covered(facts: &ClipFacts) -> Option<(u32, u32)> {
    let [hours, minutes, seconds, _] = numbers(facts.timecode.as_deref()?)?[..] else {
        return None;
    };
    let start = hours * 3600 + minutes * 60 + seconds;
    let length = match (facts.frames, facts.rate) {
        (Some(frames), Some(rate)) => (frames as f64 / rate.fps()).ceil().min(f64::from(DAY)),
        _ => 0.0,
    };
    Some((start, start + (length as u32).max(1)))
}

/// One word that was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    /// One of these is in the text.
    texts: Vec<String>,
    /// Or the clip was running then.
    time: Option<(u32, u32)>,
}

/// What was typed. A clip answers when it has each word, in any order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query(Vec<Word>);

impl Query {
    pub fn new(typed: &str) -> Self {
        Self(folded(typed).split_whitespace().map(Word::new).collect())
    }

    pub fn finds(&self, text: &str, time: Option<(u32, u32)>) -> bool {
        self.0
            .iter()
            .all(|word| word.texts.iter().any(|one| text.contains(one)) || word.is_during(time))
    }
}

impl Word {
    fn new(word: &str) -> Self {
        let mut texts = vec![word.to_owned()];
        // `f2,8`
        if word.contains(',') {
            texts.push(word.replace(',', "."));
        }
        texts.extend(date(word));
        let time = numbers(word).map(|parts| {
            let seconds = parts.get(2).copied();
            let start = parts[0] * 3600 + parts[1] * 60 + seconds.unwrap_or(0);
            (start, start + if seconds.is_some() { 1 } else { 60 })
        });
        Self { texts, time }
    }

    fn is_during(&self, clip: Option<(u32, u32)>) -> bool {
        let (Some((from, to)), Some((start, end))) = (self.time, clip) else {
            return false;
        };
        // Past midnight, the clip still runs.
        (from < end && start < to) || from + DAY < end
    }
}

/// `15/8` or `15/08/2026`, as the facts write it.
fn date(word: &str) -> Option<String> {
    let parts: Vec<_> = word.split('/').collect();
    let digits = parts
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if !digits {
        return None;
    }
    match parts[..] {
        [day, month] if day.len() <= 2 && month.len() <= 2 => {
            Some(format!("-{month:0>2}-{day:0>2}"))
        }
        [day, month, year] if day.len() <= 2 && month.len() <= 2 && year.len() == 4 => {
            Some(format!("{year}-{month:0>2}-{day:0>2}"))
        }
        _ => None,
    }
}

/// The clips of a project that answer, by path. Every one for no word.
pub async fn look(
    socket: &Path,
    volume: &Path,
    project: &Project,
    typed: &str,
) -> Result<Vec<Clip>> {
    let root = volume.join(&project.name);
    let mut index = Index::of(project, &root)?;
    // While the server does not answer, what is known here.
    if project.id != NO_NUMBER {
        index.refresh(socket, project.id).await?;
    }
    let mut known = Clips::load(&root, project);
    if let Err(error) = known.refresh(socket, project.id).await {
        // An older server does not know them.
        tracing::debug!("only the facts already here: {error}");
    }
    let mut notes = Notes::load(&root, project);
    if let Err(error) = notes.refresh(socket, project.id).await {
        tracing::debug!("only the notes already here: {error}");
    }
    let here = if is_present(volume) && root.is_dir() {
        scan(&root)?
    } else {
        Scan::default()
    };
    let mut clips = all(&index, &here, &known, &notes);
    let query = Query::new(typed);
    clips.retain(|clip| query.finds(&clip.text, clip.time));
    Ok(clips)
}

struct File<'a> {
    path: &'a str,
    size: u64,
    here: bool,
}

fn all(index: &Index, here: &Scan, known: &Clips, notes: &Notes) -> Vec<Clip> {
    let layout: Layout = index.layout;
    let paths: BTreeSet<&String> = index.team.keys().chain(here.files.keys()).collect();
    let files = paths.into_iter().filter_map(|path| {
        let team = index.team.get(path);
        if !is_movie(path) || team.is_some_and(|team| team.retired) {
            return None;
        }
        let stamp = here.files.get(path);
        let size = team.map(|team| team.size).or(stamp.map(|one| one.size))?;
        Some(File {
            path,
            size,
            // Another size is not this file.
            here: stamp.is_some_and(|stamp| stamp.size == size),
        })
    });
    let mut proxies = BTreeMap::new();
    let mut originals = Vec::new();
    for file in files {
        match layout.class_of(file.path) {
            Class::Original => originals.push(file),
            Class::Proxy => {
                // Always one: a proxy whose place is strange is shown alone.
                let key = key_of_proxy(layout, file.path);
                proxies.insert(key.unwrap_or_else(|| file.path.to_owned()), file);
            }
            Class::Media | Class::Export => {}
        }
    }
    let clip = |file: &File<'_>, proxy: Option<&File<'_>>| {
        let hash = index.team.get(file.path).map(|team| team.version.hash);
        let facts = hash
            .and_then(|hash| known.known.get(&hash))
            .map(|known| known.facts.clone())
            .unwrap_or_default();
        let said = key_of_clip(layout, file.path).and_then(|key| notes.of(&key));
        let note = said.map(|one| one.text.clone()).unwrap_or_default();
        Clip {
            path: file.path.to_owned(),
            size: file.size,
            here: file.here,
            proxy: proxy.map(|proxy| proxy.path.to_owned()),
            proxy_here: proxy.is_some_and(|proxy| proxy.here),
            text: format!("{} {}", text(file.path, &facts), folded(&note)),
            time: covered(&facts),
            good: said.map_or(facts.good_take == Some(true), |one| one.good),
            note,
            facts,
        }
    };
    let mut clips: Vec<_> = originals
        .iter()
        .map(|file| {
            let proxy = key_of_original(layout, file.path).and_then(|key| proxies.remove(&key));
            clip(file, proxy.as_ref())
        })
        .collect();
    // On a shoot, the rushes come later.
    clips.extend(proxies.values().map(|file| clip(file, Some(file))));
    clips.sort_by(|a, b| a.path.cmp(&b.path));
    clips
}

#[cfg(test)]
mod tests {
    use banc_blobs::Hash;
    use banc_proto::clip::{Rate, Shutter};

    use super::super::clips::Known;
    use super::super::{Remote, Stamp, Version};
    use super::*;

    #[derive(Deserialize)]
    struct Cases {
        clips: BTreeMap<String, Sample>,
        queries: Vec<Case>,
    }

    #[derive(Deserialize)]
    struct Sample {
        path: String,
        #[serde(default)]
        facts: ClipFacts,
        text: String,
        time: Option<(u32, u32)>,
    }

    #[derive(Deserialize)]
    struct Case {
        typed: String,
        finds: Vec<String>,
    }

    /// The window has the same test on the same file.
    #[test]
    fn the_answers_are_those_of_the_window() {
        let cases: Cases = serde_json::from_str(include_str!("../../tests/find.json")).unwrap();
        for sample in cases.clips.values() {
            assert_eq!(text(&sample.path, &sample.facts), sample.text);
            assert_eq!(covered(&sample.facts), sample.time, "{}", sample.path);
        }
        for case in cases.queries {
            let query = Query::new(&case.typed);
            let found = cases.clips.iter();
            let found: Vec<_> = found
                .filter(|(_, clip)| query.finds(&clip.text, clip.time))
                .map(|(name, _)| name.clone())
                .collect();
            assert_eq!(found, case.finds, "{:?}", case.typed);
        }
    }

    #[test]
    fn a_number_is_written_as_people_type_it() {
        let facts = ClipFacts {
            rate: Rate::of(23.976),
            f_stop: Some(4.0),
            shutter: Some(Shutter::time(1.0 / 50.0)),
            ..ClipFacts::default()
        };
        let text = text("Rushes/a.mov", &facts);
        assert!(text.contains("23.976fps"), "{text}");
        assert!(text.contains("f4 "), "{text}");
        assert!(text.contains("1/50"), "{text}");
        assert_eq!(number(100.0, 0), "100");
        assert_eq!(number(100.0, 1), "100");
    }

    #[test]
    fn a_clip_is_there_once_whatever_the_team_has_of_it() {
        const CARD: &str = "01_RUSHES/D01/CAM_A/CARD_01";
        let mut index = Index {
            layout: Layout::Numbered,
            ..Index::default()
        };
        let mut here = Scan::default();
        let mut add = |name: &str, team: bool, on_disk: bool| {
            let path = format!("{CARD}/{name}");
            if team {
                let version = Version {
                    hash: Hash::of(name.as_bytes()),
                    revision: 1,
                };
                let remote = Remote {
                    version,
                    size: 5,
                    retired: false,
                };
                index.team.insert(path.clone(), remote);
            }
            if on_disk {
                let stamp = Stamp {
                    size: 5,
                    modified: None,
                };
                here.files.insert(path, stamp);
            }
        };
        add("A001.braw", true, false);
        add("Proxy/A001.mp4", true, true);
        add("Proxy/A002.mp4", true, false);
        add("A003.braw", false, true);
        add("A001.wav", true, true);
        let mut known = Clips::default();
        let facts = ClipFacts {
            iso: Some(800),
            ..ClipFacts::default()
        };
        known
            .known
            .insert(Hash::of(b"A001.braw"), Known { reader: 1, facts });

        let clips = all(&index, &here, &known, &Notes::default());
        let seen: Vec<_> = clips
            .iter()
            .map(|clip| {
                let name = &clip.path[CARD.len() + 1..];
                (name, clip.here, clip.proxy.is_some(), clip.proxy_here)
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("A001.braw", false, true, true),
                ("A003.braw", true, false, false),
                ("Proxy/A002.mp4", false, true, false),
            ]
        );
        assert_eq!(clips[0].facts.iso, Some(800));
        assert!(Query::new("card1 iso800").finds(&clips[0].text, None));
    }
}
