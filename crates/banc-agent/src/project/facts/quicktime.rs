//! The QuickTime family: `.mov`, `.mp4`, and the files of makers that are
//! built the same way, `.braw`, `.crm` and `.nev`. The tables of the movie
//! give the picture. The first samples give the timecode and the settings of
//! the first image.
//!
//! The keys of Blackmagic are those that its SDK prints, as published by
//! SMPTE (`ris-osvp-metadata-camdkit`, `bmd/metadata.txt`), and their form in
//! the file is the one that telemetry-parser reads (`src/blackmagic`).

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use banc_proto::clip::{self, ClipFacts, Rate, Shutter};

use super::source::{f32_at, find, number, text_of, u16_at, u32_at, Source};
use super::xml::{self, MAX_XML};
use super::{rdd18, tiff};

/// Boxes looked at in one place, and tracks in one movie.
const MAX_BOXES: usize = 1024;
const MAX_TRACKS: usize = 32;
const MAX_SMALL: usize = 64 * 1024;
const MAX_META: usize = 512 * 1024;

const CANON: [u8; 16] = *b"\x85\xc0\xb6\x87\x82\x0f\x11\xe0\x81\x11\xf4\xce\x46\x2b\x6a\x48";

struct Atom {
    kind: [u8; 4],
    at: u64,
    end: u64,
}

fn atoms<R: Read + Seek>(source: &mut Source<R>, from: u64, to: u64) -> Vec<Atom> {
    let mut found = Vec::new();
    let mut at = from;
    while found.len() < MAX_BOXES {
        let Some(start) = source
            .read_up_to(at, to, 16)
            .filter(|start| start.len() >= 8)
        else {
            break;
        };
        let (len, header) = match number::<4>(&start, 0) {
            Some(0) => (to - at, 8),
            Some(1) => (number::<8>(&start, 8).unwrap_or(0), 16),
            len => (len.unwrap_or(0), 8),
        };
        let end = at.saturating_add(len);
        if len < header || end > to {
            break;
        }
        let kind = [start[4], start[5], start[6], start[7]];
        found.push(Atom {
            kind,
            at: at + header,
            end,
        });
        at = end;
    }
    found
}

/// The same, of a box that is in memory.
fn parts(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let len = match number::<4>(data, 0)? as usize {
            0 => data.len(),
            len => len,
        };
        let inside = data.get(8..len)?;
        let kind = data[4..8].try_into().ok()?;
        data = &data[len..];
        Some((kind, inside))
    })
}

fn part<'a>(data: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    parts(data)
        .find(|(kind, _)| kind == wanted)
        .map(|(_, inside)| inside)
}

pub(super) fn read<R: Read + Seek>(source: &mut Source<R>) -> Option<ClipFacts> {
    let first = source.read(4, 4)?;
    if !matches!(
        &first[..],
        b"ftyp" | b"wide" | b"mdat" | b"moov" | b"free" | b"skip"
    ) {
        return None;
    }
    let size = source.size;
    let mut facts = ClipFacts::default();
    let mut beside = ClipFacts::default();
    for atom in atoms(source, 0, size) {
        match &atom.kind {
            b"moov" => facts.fill(movie(source, &atom)),
            // Sony puts there what it also writes beside the clip.
            b"meta" => {
                if let Some(meta) = source.read_up_to(atom.at, atom.end, MAX_XML) {
                    let xml = part(meta.get(4..)?, b"xml ").and_then(|xml| xml.get(4..));
                    beside.fill(xml.map(xml::read).unwrap_or_default());
                }
            }
            _ => {}
        }
    }
    facts.fill(beside);
    Some(facts)
}

fn movie<R: Read + Seek>(source: &mut Source<R>, moov: &Atom) -> ClipFacts {
    let mut facts = ClipFacts::default();
    let mut said = ClipFacts::default();
    let mut tracks = 0;
    for atom in atoms(source, moov.at, moov.end) {
        match &atom.kind {
            b"trak" if tracks < MAX_TRACKS => {
                tracks += 1;
                // The first picture, and the first of the others.
                facts.fill(track(source, &atom).unwrap_or_default());
            }
            b"meta" => {
                if let Some(meta) = source.read_up_to(atom.at, atom.end, MAX_META) {
                    said.fill(keys(&meta));
                }
            }
            b"udta" => said.fill(user_data(source, &atom)),
            b"uuid" => said.fill(canon(source, &atom).unwrap_or_default()),
            _ => {}
        }
    }
    facts.fill(said);
    facts
}

/// Goes down into boxes that hold others.
fn inside<R: Read + Seek>(source: &mut Source<R>, atom: &Atom, path: &[&[u8; 4]]) -> Option<Atom> {
    let mut within = Atom { ..*atom };
    for kind in path {
        within = atoms(source, within.at, within.end)
            .into_iter()
            .find(|atom| atom.kind == **kind)?;
    }
    Some(within)
}

fn track<R: Read + Seek>(source: &mut Source<R>, trak: &Atom) -> Option<ClipFacts> {
    let media = inside(source, trak, &[b"mdia"])?;
    let mut kind = [0; 4];
    let mut scale = 0;
    let mut tables = None;
    for atom in atoms(source, media.at, media.end) {
        match &atom.kind {
            b"hdlr" => kind.copy_from_slice(&source.read(atom.at + 8, 4)?),
            b"mdhd" => {
                let head = source.read_up_to(atom.at, atom.end, 32)?;
                let at = if head.first() == Some(&1) { 20 } else { 12 };
                scale = number::<4>(&head, at)?;
            }
            b"minf" => tables = inside(source, &atom, &[b"stbl"]),
            _ => {}
        }
    }
    if &kind == b"soun" {
        return None;
    }
    let tables = tables?;
    let table = |source: &mut Source<R>, wanted: &[u8; 4], most| {
        let atom = inside(source, &tables, &[wanted])?;
        source.read_up_to(atom.at, atom.end, most)
    };
    let described = table(source, b"stsd", MAX_SMALL)?;
    let (codec, entry) = parts(described.get(8..)?).next()?;
    let sizes = table(source, b"stsz", 16)?;
    let sample = {
        let places = table(source, b"stco", 12).and_then(|t| number::<4>(&t, 8));
        let far = || number::<8>(&table(source, b"co64", 16)?, 8);
        let place = places.or_else(far);
        let size = number::<4>(&sizes, 4).filter(|n| *n > 0);
        let size = size.or_else(|| number::<4>(&sizes, 12)).unwrap_or(0) as usize;
        place.map(|place| (place, size))
    };
    if &kind == b"vide" {
        let durations = table(source, b"stts", MAX_SMALL)?;
        let mut facts = ClipFacts {
            width: u16_at(entry, 24).map(u32::from),
            height: u16_at(entry, 26).map(u32::from),
            codec: name_of(&codec).map(str::to_owned),
            frames: number::<4>(&sizes, 8),
            rate: usual(&durations).and_then(|one| Rate::new(scale, one)),
            ..ClipFacts::default()
        };
        if let Some((at, size)) = sample {
            facts.fill(image_of_blackmagic(source, at, size).unwrap_or_default());
        }
        return Some(facts);
    }
    let (at, size) = sample?;
    let mut facts = ClipFacts::default();
    if &codec == b"tmcd" {
        let first = u32_at(&source.read(at, 4)?, 0)?;
        let base = u32::from(*entry.get(24)?);
        let drops = u32_at(entry, 12)? & 1 == 1;
        facts.timecode = clip::timecode(u64::from(first), base, drops);
    } else {
        // The metadata of each image, of Sony: 28 bytes, then the sets.
        let data = source.read(at, size.min(MAX_SMALL))?;
        if data.starts_with(&[0, 0x1c]) {
            facts = rdd18::read(data.get(0x1c..)?);
        }
    }
    Some(facts)
}

/// How long most images last. The last one is often longer.
fn usual(table: &[u8]) -> Option<u64> {
    let mut lengths: BTreeMap<u64, u64> = BTreeMap::new();
    for entry in table.get(8..)?.as_chunks::<8>().0 {
        let (count, length) = (number::<4>(entry, 0)?, number::<4>(entry, 4)?);
        *lengths.entry(length).or_default() += count;
    }
    let most = lengths.into_iter().max_by_key(|(_, count)| *count);
    most.map(|(length, _)| length)
}

fn name_of(codec: &[u8; 4]) -> Option<&'static str> {
    Some(match codec {
        b"avc1" | b"avc3" => "H.264",
        b"hvc1" | b"hev1" => "H.265",
        b"av01" => "AV1",
        b"apco" => "ProRes 422 Proxy",
        b"apcs" => "ProRes 422 LT",
        b"apcn" => "ProRes 422",
        b"apch" => "ProRes 422 HQ",
        b"ap4h" => "ProRes 4444",
        b"ap4x" => "ProRes 4444 XQ",
        b"aprn" => "ProRes RAW",
        b"aprh" => "ProRes RAW HQ",
        b"AVdn" => "DNxHD",
        b"AVdh" => "DNxHR",
        b"CRAW" => "Cinema RAW Light",
        b"jpeg" | b"mjpa" | b"mjpb" => "Motion JPEG",
        _ => return None,
    })
}

// ------------------------------------------------------- what makers wrote

/// The keys of the movie, and their values.
fn keys(meta: &[u8]) -> ClipFacts {
    // MP4 puts four bytes before the boxes, QuickTime none.
    let boxes = match meta.get(4..8) {
        Some(b"hdlr") => meta,
        _ => meta.get(4..).unwrap_or_default(),
    };
    let (Some(names), Some(values)) = (part(boxes, b"keys"), part(boxes, b"ilst")) else {
        return ClipFacts::default();
    };
    let names: Vec<&[u8]> = parts(names.get(8..).unwrap_or_default())
        .map(|(_, name)| name)
        .take(MAX_BOXES)
        .collect();
    let mut facts = ClipFacts::default();
    let mut lut = None;
    let mut ratio = None;
    for (index, value) in parts(values).take(MAX_BOXES) {
        let index = u32::from_be_bytes(index) as usize;
        let name = index.checked_sub(1).and_then(|at| names.get(at));
        let (Some(name), Some(data)) = (name, part(value, b"data")) else {
            continue;
        };
        let Some(value) = data.get(8..) else { continue };
        let is_text = u32_at(data, 0) == Some(1);
        let text = || text_of(value).filter(|_| is_text);
        match *name {
            b"manufacturer" | b"com.apple.quicktime.make" | b"com.android.manufacturer" => {
                facts.make = text();
            }
            b"camera_type" | b"com.apple.quicktime.model" | b"com.android.model" => {
                facts.model = text();
            }
            b"reel_name" => facts.reel = text(),
            b"clip_number" => facts.clip = text(),
            b"scene" => facts.scene = text(),
            b"take" => facts.take = text(),
            b"good_take" => {
                facts.good_take = match text().as_deref() {
                    Some("true") => Some(true),
                    Some("false") => Some(false),
                    _ => None,
                };
            }
            b"date_recorded" => {
                facts.recorded = text().and_then(|day| xml::date(&day.replace(':', "-")));
            }
            b"com.apple.quicktime.creationdate" => {
                facts.recorded = text().and_then(|day| xml::date(&day));
            }
            b"lens_type" | b"com.apple.quicktime.camera.lens_model" => facts.lens = text(),
            b"viewing_gamma" => facts.gamma = text(),
            b"viewing_gamut" => facts.gamut = text(),
            b"braw_compression_ratio" => ratio = text(),
            b"post_3dlut_mode" => lut = Some((text(), lut.and_then(|(_, name)| name))),
            b"post_3dlut_embedded_name" => {
                lut = Some((lut.and_then(|(mode, _): (_, Option<String>)| mode), text()));
            }
            _ => {}
        }
    }
    if let Some(ratio) = ratio {
        facts.codec = Some(format!("Blackmagic RAW {ratio}"));
    }
    // The camera names a table even when it applies none.
    if let Some((Some(mode), name)) = lut {
        facts.lut = name.filter(|_| mode != "Disabled");
    }
    facts
}

/// The settings of the first image of a `.braw`, at the start of its sample.
fn image_of_blackmagic<R: Read + Seek>(
    source: &mut Source<R>,
    at: u64,
    size: usize,
) -> Option<ClipFacts> {
    let start = source.read(at, 8).filter(|start| &start[4..] == b"bmdf")?;
    let len = (u32_at(&start, 0)? as usize).min(size).min(MAX_SMALL);
    let data = source.read(at + 8, len.checked_sub(8)?)?;
    let mut facts = ClipFacts::default();
    for (kind, value) in parts(&data).take(MAX_BOXES) {
        let whole = || u32_at(value, 0).or_else(|| u16_at(value, 0).map(u32::from));
        let known = || whole().filter(|n| *n > 0);
        let text = || text_of(value);
        match &kind {
            b"srte" => {
                let rate = number::<4>(value, 0).zip(number::<4>(value, 4));
                facts.sensor_rate = rate.and_then(|(num, den)| Rate::new(num, den));
            }
            b"innd" => facts.nd = f32_at(value, 0),
            b"isoe" => facts.iso = known(),
            b"wkel" => facts.white_balance = known(),
            b"wtin" => facts.tint = u16_at(value, 0).map(|n| f64::from(n as i16)),
            b"shtv" => facts.shutter = text().and_then(|text| shutter(&text)),
            b"aptr" => {
                let text = text().unwrap_or_default();
                let stop = text.trim_start_matches(['f', 'F', 'T', 't', '/']);
                let stop = stop.trim().parse().ok();
                match text.starts_with(['T', 't']) {
                    true => facts.t_stop = stop,
                    false => facts.f_stop = stop,
                }
            }
            b"fcln" => {
                let text = text().unwrap_or_default();
                facts.focal_length = text.trim_end_matches("mm").trim().parse().ok();
            }
            _ => {}
        }
    }
    // Without a balance, the tint says nothing.
    facts.tint = facts.tint.filter(|_| facts.white_balance.is_some());
    Some(facts)
}

/// `180°`, or `1/50`.
fn shutter(text: &str) -> Option<Shutter> {
    if let Some(angle) = text.strip_suffix('°') {
        return angle.trim().parse().ok().map(Shutter::angle);
    }
    let (num, den) = text.trim_end_matches('s').split_once('/')?;
    let (num, den): (f64, f64) = (num.trim().parse().ok()?, den.trim().parse().ok()?);
    Some(Shutter::time(num / den))
}

fn user_data<R: Read + Seek>(source: &mut Source<R>, udta: &Atom) -> ClipFacts {
    let mut facts = ClipFacts::default();
    for atom in atoms(source, udta.at, udta.end) {
        let mut data = |most| {
            source
                .read_up_to(atom.at, atom.end, most)
                .unwrap_or_default()
        };
        match &atom.kind {
            // A version and a language, then the text.
            b"manu" => facts.make = data(256).get(6..).and_then(text_of),
            b"modl" => facts.model = data(256).get(6..).and_then(text_of),
            // A length and a language.
            b"\xa9mak" => facts.make = data(256).get(4..).and_then(text_of),
            b"\xa9mod" => facts.model = data(256).get(4..).and_then(text_of),
            b"NCDT" => {
                let data = data(MAX_SMALL);
                facts.fill(part(&data, b"NCTG").map(nikon).unwrap_or_default());
            }
            // Where other programs put the keys of the movie.
            b"meta" => facts.fill(keys(&data(MAX_META))),
            b"PANA" => facts.fill(panasonic(&data(MAX_SMALL))),
            b"GPMF" => facts.fill(gopro(&data(MAX_SMALL))),
            _ => {}
        }
    }
    facts
}

/// Numbered values, as ExifTool names them (`Nikon.pm`, NCTG).
fn nikon(mut data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    while let (Some(tag), Some(kind), Some(count)) =
        (u32_at(data, 0), u16_at(data, 4), u16_at(data, 6))
    {
        let size = match kind {
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        };
        let len = 8 + usize::from(count) * size;
        let Some(value) = data.get(8..len) else { break };
        data = &data[len..];
        let ratio = || {
            let (num, den) = (number::<4>(value, 0)?, number::<4>(value, 4)?);
            (num > 0 && den > 0).then(|| num as f64 / den as f64)
        };
        match tag {
            0x01 => facts.make = text_of(value),
            0x02 => facts.model = text_of(value),
            0x11 => {
                let date = text_of(value).unwrap_or_default();
                let date = date.replacen(':', "-", 2).replacen(' ', "T", 1);
                facts.recorded = xml::date(&date);
            }
            0x0110_829a => facts.shutter = ratio().map(Shutter::time),
            0x0110_829d => facts.f_stop = ratio(),
            0x0110_8827 if kind == 3 => facts.iso = u16_at(value, 0).map(u32::from),
            0x0110_8827 | 0x0110_8832 if kind == 4 => facts.iso = u32_at(value, 0),
            0x0110_920a => facts.focal_length = ratio(),
            0x0110_a434 => facts.lens = text_of(value),
            _ => {}
        }
    }
    facts
}

/// The model at one of two places, and Exif in what looks like a picture
/// (`Panasonic.pm`, PANA).
fn panasonic(data: &[u8]) -> ClipFacts {
    let named = |at: usize| {
        let name = data.get(at..at + 16)?;
        let letters = name.iter().take_while(|c| c.is_ascii_graphic()).count();
        (letters >= 4).then(|| text_of(name)).flatten()
    };
    let mut facts = ClipFacts::default();
    if data.get(0x10..0x14) == Some(b"\xff\xd8\xff\xe1") && find(data, b"Exif\0\0") == Some(0x16) {
        facts = tiff::read(&data[0x1c..]);
    }
    facts.fill(ClipFacts {
        make: Some("Panasonic".to_owned()),
        model: named(0x04).or_else(|| named(0x0c)),
        ..ClipFacts::default()
    });
    facts
}

/// The name of the camera among its keys of four letters (GPMF).
fn gopro(mut data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    while let (Some(key), Some(count)) = (data.get(..4), u16_at(data, 6)) {
        // A group: what it holds comes next.
        let len = match data[4] {
            0 => 0,
            _ => usize::from(data[5]) * usize::from(count),
        };
        let Some(value) = data.get(8..8 + len) else {
            break;
        };
        if key == b"MINF" {
            facts.make = Some("GoPro".to_owned());
            facts.model = text_of(value);
        }
        data = data.get(8 + len.next_multiple_of(4)..).unwrap_or_default();
    }
    facts
}

/// The boxes of Canon ("XF-AVC S / XF-HEVC S Content Specification", 6.3.1),
/// as telemetry-parser reads them (`src/canon/clip_boxes.rs`).
fn canon<R: Read + Seek>(source: &mut Source<R>, uuid: &Atom) -> Option<ClipFacts> {
    if source.read(uuid.at, 16)? != CANON {
        return None;
    }
    let mut facts = ClipFacts::default();
    for atom in atoms(source, uuid.at + 16, uuid.end) {
        // CMT1 is the camera, CMT2 its settings. CMT4 would be the position.
        match &atom.kind {
            b"CMT1" | b"CMT2" => {
                let data = source.read_up_to(atom.at, atom.end, MAX_SMALL)?;
                facts.fill(tiff::read(&data));
            }
            b"CNOP" => {
                let data = source.read_up_to(atom.at, atom.end, MAX_SMALL)?;
                facts.fill(canon_clip(&data));
            }
            _ => {}
        }
    }
    Some(facts)
}

fn canon_clip(data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    if let Some(log) = part(data, b"CNLG").filter(|log| u32_at(log, 0) == Some(1)) {
        facts.gamma = match u32_at(log, 4) {
            Some(0 | 1) => Some("Canon Log".to_owned()),
            Some(2) => Some("Canon Log 2".to_owned()),
            Some(3) => Some("Canon Log 3".to_owned()),
            _ => None,
        };
    }
    if let Some(slate) = part(data, b"CNCM").filter(|slate| slate.len() >= 43) {
        facts.scene = text_of(&slate[..16]);
        facts.take = text_of(&slate[16..24]);
        let reel = u16_at(slate, 40).filter(|reel| *reel > 0);
        facts.reel = reel.map(|reel| format!("{reel:03}"));
    }
    facts
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::Cursor;

    use super::*;

    pub fn atom(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let inside = parts.concat();
        let mut out = (inside.len() as u32 + 8).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(inside);
        out
    }

    fn numbers(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    /// One sample, at this place.
    fn track(kind: &[u8; 4], entry: &[u8], images: [u32; 4], at: usize, size: usize) -> Vec<u8> {
        let [scale, count, length, longer] = images;
        let table = atom(
            b"stbl",
            &[
                &atom(b"stsd", &[&numbers(&[0, 1]), entry]),
                &atom(b"stts", &[&numbers(&[0, 2, count, length, 1, longer])]),
                &atom(b"stsz", &[&numbers(&[0, 0, count + 1, size as u32])]),
                &atom(b"stco", &[&numbers(&[0, 1, at as u32])]),
            ],
        );
        atom(
            b"trak",
            &[&atom(
                b"mdia",
                &[
                    &atom(b"mdhd", &[&numbers(&[0, 0, 0, scale, 0, 0])]),
                    &atom(b"hdlr", &[&numbers(&[0, 0]), kind, &[0; 12]]),
                    &atom(b"minf", &[&table]),
                ],
            )],
        )
    }

    pub fn meta(pairs: &[(&str, &str)]) -> Vec<u8> {
        let mut names = numbers(&[0, pairs.len() as u32]);
        let mut values = Vec::new();
        for (index, (name, value)) in (1_u32..).zip(pairs) {
            names.extend(atom(b"mdta", &[name.as_bytes()]));
            let data = atom(b"data", &[&numbers(&[1, 0]), value.as_bytes()]);
            values.extend(atom(&index.to_be_bytes(), &[&data]));
        }
        atom(
            b"meta",
            &[
                &atom(b"hdlr", &[&[0; 8], b"mdta", &[0; 12]]),
                &atom(b"keys", &[&names]),
                &atom(b"ilst", &[&values]),
            ],
        )
    }

    /// A clip whose first image, timecode and settings are in its samples.
    pub fn file(codec: &[u8; 4], image: &[u8], settings: &[u8], more: &[u8]) -> Vec<u8> {
        let start = atom(b"ftyp", &[b"qt  \0\0\0\0"]);
        let code = 90_000_u32.to_be_bytes();
        let media = atom(b"mdat", &[image, settings, &code]);
        let first = start.len() + 8;
        let mut picture = vec![0; 78];
        picture[24..28].copy_from_slice(&[0x0f, 0, 0x08, 0x70]);
        let picture = atom(codec, &[&picture]);
        let clock = atom(b"tmcd", &[&numbers(&[0, 0, 0, 0, 25_000, 1000]), &[25, 0]]);
        let other = atom(b"rtmd", &[&[0; 8]]);
        let movie = atom(
            b"moov",
            &[
                &track(
                    b"vide",
                    &picture,
                    [25_000, 249, 1000, 1500],
                    first,
                    image.len(),
                ),
                &track(
                    b"meta",
                    &other,
                    [25, 1, 1, 1],
                    first + image.len(),
                    settings.len(),
                ),
                &track(
                    b"tmcd",
                    &clock,
                    [25, 1, 1, 1],
                    first + image.len() + settings.len(),
                    4,
                ),
                more,
            ],
        );
        [start, media, movie].concat()
    }

    pub fn braw() -> Vec<u8> {
        let image = atom(
            b"bmdf",
            &[
                &atom(b"srte", &[&numbers(&[50, 1])]),
                &atom(b"innd", &[&2_f32.to_be_bytes()]),
                &atom(b"isoe", &[&numbers(&[800])]),
                &atom(b"wkel", &[&numbers(&[5600])]),
                &atom(b"wtin", &[&(-10_i16).to_be_bytes()]),
                &atom(b"shtv", &["180°\0".as_bytes()]),
                &atom(b"aptr", &[b"T2.3"]),
                &atom(b"fcln", &[b"50mm\0\0"]),
            ],
        );
        let said = meta(&[
            ("manufacturer", "Blackmagic Design"),
            ("camera_id", "00000000-0000"),
            ("camera_type", "Blackmagic PYXIS 6K"),
            ("braw_compression_ratio", "8:1"),
            ("clip_number", "A001_08151012_C003"),
            ("reel_name", "1"),
            ("scene", "12"),
            ("take", "3"),
            ("good_take", "true"),
            ("lens_type", "Prime 50mm"),
            ("post_3dlut_mode", "Disabled"),
            ("post_3dlut_embedded_name", "Look.cube"),
            ("viewing_gamma", "Blackmagic Design Film"),
            ("date_recorded", "2026:08:15"),
            ("com.apple.quicktime.location.ISO6709", "+00.0000+000.0000/"),
        ]);
        file(b"brst", &image, b"", &said)
    }

    fn facts(file: Vec<u8>) -> ClipFacts {
        read(&mut Source::new(Cursor::new(file)).unwrap())
            .unwrap()
            .checked()
    }

    #[test]
    fn a_clip_of_blackmagic() {
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            facts(braw()),
            ClipFacts {
                make: some("Blackmagic Design"),
                model: some("Blackmagic PYXIS 6K"),
                reel: some("1"),
                clip: some("A001_08151012_C003"),
                scene: some("12"),
                take: some("3"),
                good_take: Some(true),
                recorded: some("2026-08-15"),
                timecode: some("01:00:00:00"),
                frames: Some(250),
                rate: Rate::new(25, 1),
                sensor_rate: Rate::new(50, 1),
                width: Some(3840),
                height: Some(2160),
                codec: some("Blackmagic RAW 8:1"),
                iso: Some(800),
                white_balance: Some(5600),
                tint: Some(-10.0),
                shutter: Some(Shutter::angle(180.0)),
                t_stop: Some(2.3),
                focal_length: Some(50.0),
                lens: some("Prime 50mm"),
                nd: Some(2.0),
                gamma: some("Blackmagic Design Film"),
                ..ClipFacts::default()
            }
        );
    }

    #[test]
    fn a_clip_of_sony_with_its_xml_inside() {
        let mut settings = vec![0; 0x1c];
        settings[1] = 0x1c;
        settings.extend(super::super::rdd18::tests::sample());
        let mut clip = file(b"avc1", b"image", &settings, b"");
        let xml = b"\0\0\0\0<NonRealTimeMeta><Device manufacturer=\"Sony\" modelName=\"ILCE-7SM3\"/></NonRealTimeMeta>";
        clip.extend(atom(b"meta", &[&[0; 4], &atom(b"xml ", &[xml])]));
        let facts = facts(clip);
        assert_eq!(facts.model.as_deref(), Some("ILCE-7SM3"));
        assert_eq!((facts.iso, facts.nd), (Some(800), Some(3.0)));
        assert_eq!(facts.codec.as_deref(), Some("H.264"));
    }

    #[test]
    fn a_clip_of_canon() {
        let mut slate = vec![0; 47];
        slate[..2].copy_from_slice(b"7A");
        slate[16] = b'2';
        slate[41] = 1;
        let public = atom(
            b"CNOP",
            &[
                &atom(b"CNLG", &[&numbers(&[1, 3])]),
                &atom(b"CNCM", &[&slate]),
            ],
        );
        let more = atom(b"uuid", &[&CANON, &public]);
        let facts = facts(file(b"hvc1", b"image", b"", &more));
        assert_eq!(facts.gamma.as_deref(), Some("Canon Log 3"));
        let slate = [facts.reel, facts.scene, facts.take].map(Option::unwrap);
        assert_eq!(slate, ["001", "7A", "2"]);
    }

    #[test]
    fn a_clip_of_nikon_and_one_of_gopro() {
        let mut tags = Vec::new();
        for (tag, kind, count, value) in [
            (0x02_u32, 2_u16, 12_u16, &b"NIKON Z 6_3\0"[..]),
            (0x11, 2, 20, b"2026:08:15 10:12:00\0"),
            (0x0110_829a, 5, 1, &[0, 0, 0, 1, 0, 0, 0, 50]),
            (0x0110_a431, 2, 4, b"000\0"),
        ] {
            tags.extend(tag.to_be_bytes());
            tags.extend(kind.to_be_bytes());
            tags.extend(count.to_be_bytes());
            tags.extend(value);
        }
        let said = atom(b"udta", &[&atom(b"NCDT", &[&atom(b"NCTG", &[&tags])])]);
        let nikon = facts(file(b"hvc1", b"image", b"", &said));
        assert_eq!(nikon.model.as_deref(), Some("NIKON Z 6_3"));
        assert_eq!(nikon.recorded.as_deref(), Some("2026-08-15T10:12:00"));
        assert_eq!(nikon.shutter, Some(Shutter::time(0.02)));

        let keys = b"DEVC\0\x01\0\x14MINFc\x05\0\x02HERO1 Blac\0\0";
        let said = atom(b"udta", &[&atom(b"GPMF", &[keys])]);
        let gopro = facts(file(b"hvc1", b"image", b"", &said));
        assert_eq!(gopro.model.as_deref(), Some("HERO1 Blac"));
    }
}
