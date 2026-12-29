//! MXF (SMPTE ST 377-1): the header of the file, then the first image, whose
//! metadata Sony, Canon and ARRI write beside it. The rest of the file is
//! never read.

use std::collections::HashMap;
use std::io::{Read, Seek};

use banc_proto::clip::{self, ClipFacts, Rate, Shutter};

use super::source::{number, u16_at, u32_at, Source, MAX_PIECE};
use super::{arri, rdd18};

type Key = [u8; 16];

const PARTITION: [u8; 13] = *b"\x06\x0e\x2b\x34\x02\x05\x01\x01\x0d\x01\x02\x01\x01";
const PRIMER: Key = *b"\x06\x0e\x2b\x34\x02\x05\x01\x01\x0d\x01\x02\x01\x01\x05\x01\x00";
/// Sony: an element of ancillary data (ST 436).
const ANCILLARY: Key = *b"\x06\x0e\x2b\x34\x01\x02\x01\x01\x0d\x01\x03\x01\x17\x01\x02\x01";
/// The metadata of an image in its system item: Canon, and ARRI.
const PACKAGE: Key = *b"\x06\x0e\x2b\x34\x02\x43\x01\x01\x0d\x01\x03\x01\x04\x01\x02\x03";
const PICTURE: Key = *b"\x06\x0e\x2b\x34\x02\x43\x01\x01\x0d\x01\x03\x01\x04\x01\x03\x01";
const CANON: Key = *b"\x06\x0e\x2b\x34\x01\x01\x01\x0d\x0e\x15\x00\x01\x00\x01\x00\x00";
/// ALEXA 35: a document, and the element of an image.
const DOCUMENT: Key = *b"\x06\x0e\x2b\x34\x01\x01\x01\x0e\x0e\x17\x01\x02\x10\x03\x00\x00";
const FRAME_35: Key = *b"\x06\x0e\x2b\x34\x01\x02\x01\x01\x0d\x01\x03\x01\x17\x01\x0f\x00";

/// Elements looked at after the header. The first image has fewer.
const MAX_ELEMENTS: usize = 64;
const MAX_ELEMENT: usize = 256 * 1024;
const MAX_SETS: usize = 4096;

/// Two labels, whatever the version of the registry.
fn same(a: &Key, b: &Key) -> bool {
    a[..7] == b[..7] && a[8..] == b[8..]
}

/// A length of ST 336, and the bytes that it takes.
fn length(data: &[u8]) -> Option<(u64, usize)> {
    let first = *data.first()?;
    if first & 0x80 == 0 {
        return Some((u64::from(first), 1));
    }
    let bytes = usize::from(first & 0x7f);
    if bytes > 8 {
        return None;
    }
    let len = data.get(1..1 + bytes)?;
    let len = len.iter().fold(0, |n, byte| n << 8 | u64::from(*byte));
    Some((len, 1 + bytes))
}

/// The values of a piece of memory, up to one that is not whole in it.
pub(super) fn klvs(mut data: &[u8]) -> impl Iterator<Item = (Key, &[u8])> {
    std::iter::from_fn(move || {
        let key: Key = data.get(..16)?.try_into().ok()?;
        let (len, taken) = length(&data[16..])?;
        let from = 16 + taken;
        let to = from.checked_add(usize::try_from(len).ok()?)?;
        let value = data.get(from..to)?;
        data = &data[to..];
        Some((key, value))
    })
}

/// The items of a set of the header.
fn items(mut data: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let (tag, len) = (u16_at(data, 0)?, usize::from(u16_at(data, 2)?));
        let value = data.get(4..4 + len)?;
        data = &data[4 + len..];
        Some((tag, value))
    })
}

fn item(set: &[u8], wanted: u16) -> Option<&[u8]> {
    items(set).find(|(tag, _)| *tag == wanted).map(|(_, v)| v)
}

/// The identifiers of a list of ST 377.
fn list(value: &[u8]) -> impl Iterator<Item = &[u8]> {
    let (ids, _) = value.get(8..).unwrap_or_default().as_chunks::<16>();
    ids.iter().map(|id| &id[..])
}

/// The kind of a set of the header (ST 377-1, annex): a structure of the
/// container, not a private one.
fn kind(key: &Key) -> Option<u8> {
    let structure = key[..5] == [0x06, 0x0e, 0x2b, 0x34, 0x02]
        && key[8..14] == [0x0d, 0x01, 0x01, 0x01, 0x01, 0x01];
    structure.then_some(key[14])
}

pub(super) fn read<R: Read + Seek>(source: &mut Source<R>) -> Option<ClipFacts> {
    let start = source.read(0, 25)?;
    if start[..13] != PARTITION {
        return None;
    }
    let (len, taken) = length(&start[16..])?;
    let from = 16 + taken as u64;
    let pack = source.read(from, usize::try_from(len).ok().filter(|len| *len < 4096)?)?;
    let header = from + len;
    // Room for what may fill the space before and after the header.
    let room = number::<8>(&pack, 32)?.saturating_add(64 * 1024);
    let most = usize::try_from(room).map_or(MAX_PIECE, |room| room.min(MAX_PIECE));
    let data = source.read_up_to(header, source.size, most)?;

    let mut facts = of_header(&data);
    let mut image = of_first_image(source, header).unwrap_or_default();
    // What was measured at the image counts before what the header repeats.
    image.fill(facts);
    facts = image;
    Some(facts)
}

fn of_header(data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    let mut sets: HashMap<&[u8], (u8, &[u8])> = HashMap::new();
    let mut document = None;
    for (key, value) in klvs(data).take(MAX_SETS) {
        if same(&key, &PRIMER) {
            document = value
                .get(8..)
                .unwrap_or_default()
                .as_chunks::<18>()
                .0
                .iter()
                .find(|entry| {
                    entry[2..]
                        .try_into()
                        .is_ok_and(|label| same(label, &DOCUMENT))
                })
                .and_then(|entry| u16_at(entry, 0));
        }
        if let Some(kind) = kind(&key) {
            if matches!(kind, 0x27 | 0x28 | 0x29 | 0x51) && facts.width.is_none() {
                picture(value, &mut facts);
            }
            if let Some(id) = item(value, 0x3c0a) {
                sets.insert(id, (kind, value));
            }
        } else if let Some(json) = document.and_then(|tag| item(value, tag)) {
            facts.fill(arri::document(json));
            facts.make = Some("ARRI".to_owned());
        }
    }
    if let Some(component) = shown(&sets) {
        let count = |tag| item(component, tag).and_then(|value| number::<8>(value, 0));
        facts.timecode = start(component);
        facts.frames = facts.frames.or_else(|| count(0x0202));
    }
    if let Some(header) = arri::header(data) {
        facts.make = Some("ARRI".to_owned());
        facts.fill(header);
    }
    facts
}

/// The picture, from its descriptor.
fn picture(set: &[u8], facts: &mut ClipFacts) {
    let number_of = |tag| item(set, tag).and_then(|value| u32_at(value, 0));
    let rate = item(set, 0x3001).and_then(|v| Some((number::<4>(v, 0)?, number::<4>(v, 4)?)));
    facts.rate = rate.and_then(|(num, den)| Rate::new(num, den));
    let frames = item(set, 0x3002).and_then(|value| number::<8>(value, 0));
    // An unknown length may be written as zero, or as -1.
    facts.frames = frames.filter(|n| (1..1 << 35).contains(n));
    // One field out of two in each.
    let fields = item(set, 0x320c).is_some_and(|layout| layout == [1]);
    let height = number_of(0x3208).or_else(|| number_of(0x3202));
    facts.width = number_of(0x3209).or_else(|| number_of(0x3203));
    facts.height = height.map(|n| if fields { n.saturating_mul(2) } else { n });
    facts.codec = item(set, 0x3201)
        .and_then(|label| codec(label.get(8..16)?))
        .map(str::to_owned);
}

fn codec(label: &[u8]) -> Option<&'static str> {
    Some(match label {
        [4, 1, 2, 2, 1, 0x31 | 0x32, ..] => "H.264",
        [4, 1, 2, 2, 1, 1..=4, ..] => "MPEG-2",
        [4, 1, 2, 2, 3, 1, ..] => "JPEG 2000",
        [4, 1, 2, 2, 3, 6, ..] => "ProRes",
        [4, 1, 2, 2, 0x71, ..] | [4, 1, 2, 2, 3, 2, ..] => "DNxHD",
        _ => return None,
    })
}

/// The timecode of the clip itself. The tracks may carry others, of a tape or
/// of the sound: it is found by going down from the package that a player
/// shows.
fn shown<'a>(sets: &HashMap<&[u8], (u8, &'a [u8])>) -> Option<&'a [u8]> {
    let of_kind = |id: &[u8], kind: u8| {
        let (found, set) = sets.get(id)?;
        (*found == kind).then_some(*set)
    };
    let (_, shown) = sets.values().find(|(kind, _)| *kind == 0x36)?;
    list(item(shown, 0x4403)?).take(64).find_map(|track| {
        let sequence = item(of_kind(track, 0x3b)?, 0x4803)?;
        if let Some(alone) = of_kind(sequence, 0x14) {
            return Some(alone);
        }
        list(item(of_kind(sequence, 0x0f)?, 0x1001)?)
            .take(1)
            .find_map(|part| of_kind(part, 0x14))
    })
}

fn start(component: &[u8]) -> Option<String> {
    clip::timecode(
        number::<8>(item(component, 0x1501)?, 0)?,
        u32::from(u16_at(item(component, 0x1502)?, 0)?),
        item(component, 0x1503).is_some_and(|drops| drops == [1]),
    )
}

fn of_first_image<R: Read + Seek>(source: &mut Source<R>, header: u64) -> Option<ClipFacts> {
    let mut at = header;
    let mut elements = 0;
    let mut sets = 0;
    while elements < MAX_ELEMENTS && sets < MAX_SETS / 4 {
        let start = source.read_up_to(at, source.size, 25)?;
        let key: Key = start.get(..16)?.try_into().ok()?;
        if key[..4] != [0x06, 0x0e, 0x2b, 0x34] {
            return None;
        }
        let (len, taken) = length(&start[16..])?;
        let value = at + 16 + taken as u64;
        at = value.checked_add(len)?;
        // Of the container (ST 379), after the sets of the header.
        if key[4] == 1 || key[8..13] == PICTURE[8..13] {
            elements += 1;
        } else {
            sets += 1;
            continue;
        }
        let mut frame = key;
        (frame[13], frame[15]) = (FRAME_35[13], FRAME_35[15]);
        let reader: fn(&[u8]) -> ClipFacts = if same(&key, &ANCILLARY) {
            |data| rdd18::read(&ancillary(data))
        } else if same(&key, &PACKAGE) || same(&key, &PICTURE) {
            system_item
        } else if same(&frame, &FRAME_35) {
            arri::image_of_35
        } else {
            continue;
        };
        let len = usize::try_from(len).ok().filter(|len| *len <= MAX_ELEMENT);
        let facts = reader(&source.read(value, len?)?);
        if !facts.is_empty() {
            return Some(facts);
        }
    }
    None
}

/// The packets of RDD 18 (ST 291, 43h 05h) of an element of ST 436.
fn ancillary(data: &[u8]) -> Vec<u8> {
    let mut together = Vec::new();
    let mut at = 2;
    for _ in 0..u16_at(data, 0).unwrap_or(0) {
        let (Some(samples), Some(count), Some(size)) = (
            u16_at(data, at + 4),
            u32_at(data, at + 6),
            u32_at(data, at + 10),
        ) else {
            break;
        };
        let from = at + 14;
        let Some(line) = data.get(from..from.saturating_add(count as usize)) else {
            break;
        };
        if count > 0 && size != 1 {
            break;
        }
        at = from + line.len();
        if let [0x43, 0x05, _, _, packet @ ..] = &line[..line.len().min(usize::from(samples))] {
            together.extend_from_slice(packet);
        }
    }
    together
}

/// Items of one byte of tag and two of length (ST 385). 88h holds values of
/// the maker.
fn system_item(mut data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    while let Some(len) = u16_at(data, 1).map(usize::from) {
        let Some(value) = data.get(3..3 + len) else {
            break;
        };
        if data[0] == 0x88 {
            for (key, value) in klvs(value) {
                if same(&key, &CANON) {
                    facts.fill(canon(value));
                } else if let Some(image) = item(value, 0x8200) {
                    facts.fill(arri::image_of_mini(image));
                }
            }
        }
        data = &data[3 + len..];
    }
    facts
}

/// The packs of a camera of Canon: a number, then four bytes ("Content
/// Specification for File Based Canon Video Camera", annex C, as
/// telemetry-parser reads it in `src/canon/mxf_packs.rs`).
fn canon(data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    let tenths = |n: u16| (n != 0 && n < 65_534).then(|| f64::from(n) / 10.0);
    let aperture = |a: u16, b: u16| {
        let known = |n: u16| n != 0 && n < 65_534;
        (known(a) && known(b)).then(|| f64::from(a) / f64::from(b))
    };
    let count = data.first().map_or(0, |n| usize::from(*n));
    let packs = data.get(1..).unwrap_or_default();
    for pack in packs.as_chunks::<5>().0.iter().take(count) {
        let (a, b) = (
            u16::from_be_bytes([pack[1], pack[2]]),
            u16::from_be_bytes([pack[3], pack[4]]),
        );
        let whole = u32::from(a) << 16 | u32::from(b);
        match pack[0] {
            1 => facts.focal_length = tenths(a),
            3 => facts.shutter = aperture(a, b).map(Shutter::time),
            5 => facts.f_stop = aperture(a, b),
            6 => {
                let kelvins = u16::from_be_bytes([pack[2] & 0x7f, pack[3]]);
                facts.white_balance = (kelvins != 0x7fff).then_some(u32::from(kelvins));
            }
            9 => facts.iso = (whole != u32::MAX).then_some(whole),
            10 => facts.t_stop = aperture(a, b),
            _ => {}
        }
    }
    facts
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::Cursor;

    use super::*;

    pub fn klv(key: Key, value: &[u8]) -> Vec<u8> {
        let mut out = key.to_vec();
        out.push(0x83);
        out.extend(&(value.len() as u32).to_be_bytes()[1..]);
        out.extend(value);
        out
    }

    fn set(kind: u8, id: u8, parts: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let mut value = Vec::new();
        let id = (0x3c0a, vec![id; 16]);
        for (tag, item) in std::iter::once(&id).chain(parts) {
            value.extend(tag.to_be_bytes());
            value.extend((item.len() as u16).to_be_bytes());
            value.extend(item);
        }
        let mut key = *b"\x06\x0e\x2b\x34\x02\x53\x01\x01\x0d\x01\x01\x01\x01\x01\x00\x00";
        key[14] = kind;
        klv(key, &value)
    }

    fn ids(ids: &[u8]) -> Vec<u8> {
        let mut list = (ids.len() as u32).to_be_bytes().to_vec();
        list.extend(16_u32.to_be_bytes());
        ids.iter().for_each(|id| list.extend([*id; 16]));
        list
    }

    /// A file with this element beside its first image.
    pub fn file(key: Key, element: &[u8]) -> Vec<u8> {
        let two = |a: u32, b: u32| [a.to_be_bytes(), b.to_be_bytes()].concat();
        let timecode = |id, start: u64| {
            set(
                0x14,
                id,
                &[
                    (0x1501, start.to_be_bytes().to_vec()),
                    (0x1502, 25_u16.to_be_bytes().to_vec()),
                    (0x1503, vec![0]),
                ],
            )
        };
        let header = [
            timecode(9, 1),
            set(0x36, 1, &[(0x4403, ids(&[7, 2]))]),
            set(0x3b, 2, &[(0x4803, vec![3; 16])]),
            set(0x0f, 3, &[(0x1001, ids(&[4]))]),
            timecode(4, 900_000),
            set(
                0x28,
                5,
                &[
                    (0x3001, two(25, 1)),
                    (0x3002, 250_u64.to_be_bytes().to_vec()),
                    (0x3203, 1920_u32.to_be_bytes().to_vec()),
                    (0x3202, 1088_u32.to_be_bytes().to_vec()),
                    (0x3208, 1080_u32.to_be_bytes().to_vec()),
                    (
                        0x3201,
                        b"\x06\x0e\x2b\x34\x04\x01\x01\x0a\x04\x01\x02\x02\x01\x32\x20\x01"
                            .to_vec(),
                    ),
                ],
            ),
        ]
        .concat();
        let mut pack = vec![0; 88];
        pack[32..40].copy_from_slice(&(header.len() as u64).to_be_bytes());
        let mut partition = [0; 16];
        partition[..13].copy_from_slice(&PARTITION);
        partition[13] = 2;
        let mut picture = ANCILLARY;
        picture[12] = 0x15;
        [
            klv(partition, &pack),
            header,
            klv(picture, &[0; 5000]),
            klv(key, element),
        ]
        .concat()
    }

    pub fn sony() -> Vec<u8> {
        let mut line = vec![0x43, 0x05, 0, 0];
        line.extend(super::super::rdd18::tests::sample());
        let mut element = vec![0, 1, 0, 9, 1, 4];
        element.extend((line.len() as u16).to_be_bytes());
        element.extend((line.len() as u32).to_be_bytes());
        element.extend(1_u32.to_be_bytes());
        element.extend(line);
        file(ANCILLARY, &element)
    }

    fn facts(file: Vec<u8>) -> ClipFacts {
        let mut source = Source::new(Cursor::new(file)).unwrap();
        read(&mut source).unwrap().checked()
    }

    #[test]
    fn the_header_and_the_first_image_of_sony() {
        let facts = facts(sony());
        assert_eq!(facts.timecode.as_deref(), Some("10:00:00:00"));
        assert_eq!((facts.width, facts.height), (Some(1920), Some(1080)));
        assert_eq!((facts.frames, facts.rate), (Some(250), Rate::new(25, 1)));
        assert_eq!(facts.codec.as_deref(), Some("H.264"));
        assert_eq!((facts.iso, facts.nd), (Some(800), Some(3.0)));
    }

    #[test]
    fn the_packs_of_canon() {
        let packs = [
            4, 1, 0x01, 0xf4, 0, 0, 6, 0, 0x95, 0xe0, 0, 9, 0, 0, 3, 0x20, 10, 0, 28, 0, 10,
        ];
        let value = klv(CANON, &packs);
        let mut element = vec![0x88];
        element.extend((value.len() as u16).to_be_bytes());
        element.extend(value);
        let facts = facts(file(PACKAGE, &element));
        assert_eq!((facts.focal_length, facts.t_stop), (Some(50.0), Some(2.8)));
        assert_eq!((facts.iso, facts.white_balance), (Some(800), Some(5600)));
    }

    #[test]
    fn an_image_of_an_alexa_35() {
        let mut key = *b"\x06\x0e\x2b\x34\x01\x01\x01\x0e\x0e\x17\x01\x02\x0e\x03\x00\x00";
        let mut set = klv(key, &800_u32.to_be_bytes());
        key[13] = 0x08;
        set.extend(klv(key, &1.8_f32.to_be_bytes()));
        (key[12], key[13]) = (0x0d, 0x03);
        set.extend(klv(key, &3000_u32.to_be_bytes()));
        let facts = facts(file(FRAME_35, &klv(PICTURE, &set)));
        assert_eq!((facts.iso, facts.t_stop), (Some(800), Some(2.0)));
        assert_eq!(facts.nd, Some(5.98));
    }
}
