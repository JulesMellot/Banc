//! The header of a `.R3D`: the size and the rate, then a list of numbered
//! items. The numbers come from ExifTool (`Red.pm`) and telemetry-parser
//! (`src/red/mod.rs`), which read real clips.

use std::io::{Read, Seek};

use banc_proto::clip::{ClipFacts, Rate, Shutter};

use super::source::{f32_at, number, text_of, u16_at, u32_at, Source};

const MAX_HEADER: usize = 256 * 1024;
/// The last piece of a file says how many images it has.
const FOOTER: usize = 4096;

pub(super) fn read<R: Read + Seek>(source: &mut Source<R>) -> Option<ClipFacts> {
    let start = source.read(0, 8)?;
    let len = u32_at(&start, 0)? as usize;
    if !matches!(&start[4..], b"RED1" | b"RED2") || len > MAX_HEADER {
        return None;
    }
    let header = source.read(0, len)?;
    let mut facts = match &start[4..] {
        b"RED1" => one(&header),
        _ => two(&header),
    };
    facts.make = Some("RED".to_owned());
    facts.frames = images(source);
    Some(facts)
}

fn one(header: &[u8]) -> ClipFacts {
    let rate = number::<4>(header, 0x3e).zip(number::<4>(header, 0x42));
    ClipFacts {
        width: u16_at(header, 0x36).map(u32::from),
        height: u16_at(header, 0x3a).map(u32::from),
        rate: rate.and_then(|(num, den)| Rate::new(num, den)),
        codec: Some("REDCODE".to_owned()),
        ..ClipFacts::default()
    }
}

/// The streams are described first, then come the items.
fn two(header: &[u8]) -> ClipFacts {
    let mut at = 0x44;
    for (count, (name, len)) in (0x40..).zip([(b"rdi", 24), (b"rda", 20), (b"rdx", 16)]) {
        for _ in 0..header.get(count).copied().unwrap_or(0) {
            if header.get(at..at + 3) != Some(name) {
                return ClipFacts::default();
            }
            at += len;
        }
    }
    let mut facts = items(header.get(at + 2..).unwrap_or_default());
    if header.get(0x44..0x47) == Some(b"rdi") {
        facts.width = u32_at(header, 0x4c);
        facts.height = u32_at(header, 0x50);
        let rate = number::<4>(header, 0x58).zip(number::<2>(header, 0x56));
        facts.rate = rate.and_then(|(num, den)| Rate::new(num, den));
    }
    facts
}

fn items(mut data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    let (mut codec, mut brand, mut lens) = (None, None, None);
    let (mut day, mut time) = (None, None);
    let (mut aperture, mut in_t) = (None, false);
    while let Some(len) = u16_at(data, 0).map(usize::from) {
        let Some(entry) = data.get(2..len).filter(|entry| entry.len() >= 2) else {
            break;
        };
        data = &data[len..];
        // Those of the monitors have numbers of their own.
        if entry[0] & 0x04 != 0 {
            continue;
        }
        let value = &entry[2..];
        let text = || text_of(value);
        let positive = |at| f32_at(value, at).filter(|n| *n > 0.0);
        match u16::from(entry[0] & 0x07) << 8 | u16::from(entry[1]) {
            // By the clock of the day, rather than the one that runs only
            // while the camera films.
            0x01 | 0xae => facts.timecode = text().map(timecode),
            0x08 => facts.shutter = positive(0).map(|micros| Shutter::time(micros / 1e6)),
            0x0d => facts.white_balance = positive(0).map(|n| n.round() as u32),
            0x0e => facts.tint = f32_at(value, 0),
            0x1a => facts.reel = text(),
            0x1b => facts.clip = text(),
            0x23 => day = text().and_then(|t| digits(&t, 8)),
            0x24 => time = text().and_then(|t| digits(&t, 6)),
            0x3b => facts.iso = u16_at(value, 0).map(u32::from),
            0x69 => facts.nd = u16_at(value, 0).map(|n| f64::from(n) / 100.0),
            0x6a => aperture = u16_at(value, 0).filter(|n| (1..0xffff).contains(n)),
            0x6d => in_t = value.first().is_some_and(|units| units >> 1 & 1 == 1),
            0x6b => facts.focal_length = u16_at(value, 0).map(f64::from),
            0x6e => brand = text(),
            0x70 => lens = text(),
            0x73 => facts.gamma = value.first().and_then(|n| gamma(*n)).map(str::to_owned),
            0x72 => facts.gamut = value.first().and_then(|n| gamut(*n)).map(str::to_owned),
            0x7d => facts.scene = text(),
            0x7e => facts.take = text(),
            0xa0 => facts.model = text(),
            0xab | 0xc1 => facts.lut = text(),
            0xbe => codec = text(),
            0xbf => {
                facts.sensor_rate = number::<4>(value, 0).and_then(|n| Rate::new(n, 1001));
            }
            _ => {}
        }
    }
    let stop = aperture.map(|n| f64::from(n) / 10.0);
    match in_t {
        true => facts.t_stop = stop,
        false => facts.f_stop = stop,
    }
    facts.lens = match (brand, lens) {
        (Some(brand), Some(lens)) if !lens.starts_with(&brand) => Some(format!("{brand} {lens}")),
        (_, lens) => lens,
    };
    facts.codec = Some(codec.unwrap_or_else(|| "REDCODE".to_owned()));
    facts.recorded = day.map(|day| {
        let day = format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]);
        match time {
            Some(time) => format!("{day}T{}:{}:{}", &time[..2], &time[2..4], &time[4..]),
            None => day,
        }
    });
    facts
}

/// Some versions write `01!02:03:04`.
fn timecode(text: String) -> String {
    match text.as_bytes().get(2) {
        Some(b'!') => text.replacen('!', ":", 1),
        _ => text,
    }
}

fn digits(text: &str, count: usize) -> Option<String> {
    (text.len() == count && text.bytes().all(|c| c.is_ascii_digit())).then(|| text.to_owned())
}

fn gamma(number: u8) -> Option<&'static str> {
    Some(match number {
        1 => "BT.709",
        3 => "REDlog",
        9 => "REDlogFilm",
        10 => "REDgamma2",
        11 => "REDgamma3",
        12 => "REDgamma4",
        14 => "ST 2084",
        15 => "BT.1886",
        16 => "Log3G12",
        18 => "Log3G10",
        19 => "HLG",
        _ => return None,
    })
}

fn gamut(number: u8) -> Option<&'static str> {
    Some(match number {
        1 => "BT.709",
        6 => "REDcolor2",
        8 => "REDcolor3",
        9 => "DRAGONcolor",
        11 => "REDcolor4",
        12 => "DRAGONcolor2",
        13 => "BT.2020",
        15 => "REDWideGamutRGB",
        16 => "DCI-P3",
        _ => return None,
    })
}

/// Of this file: a long clip is cut into several.
fn images<R: Read + Seek>(source: &mut Source<R>) -> Option<u64> {
    let footer = source.read(source.size.checked_sub(FOOTER as u64)?, FOOTER)?;
    let known = matches!(&footer[4..8], b"REOB" | b"REOF" | b"REOC");
    let whole = known && number::<8>(&footer, 0x40)? == source.size;
    let described = whole && footer[0x50..0x53] == *b"rdi";
    described.then(|| number::<4>(&footer, 0x5c)).flatten()
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::Cursor;

    use super::*;

    pub fn file() -> Vec<u8> {
        let mut items = Vec::new();
        let mut item = |kind: u16, value: &[u8]| {
            items.extend((value.len() as u16 + 4).to_be_bytes());
            items.extend(kind.to_be_bytes());
            items.extend(value);
        };
        item(0x1000, b"01:00:00:00\0");
        item(0x1001, b"10!11:12:13\0");
        item(0x1006, b"000-000-000\0");
        item(0x2008, &20_000_f32.to_be_bytes());
        item(0x200d, &5600_f32.to_be_bytes());
        item(0x101a, b"001\0");
        item(0x101b, b"004\0");
        item(0x1023, b"20260815\0");
        item(0x1024, b"101200\0");
        item(0x403b, &800_u16.to_be_bytes());
        item(0x406a, &28_u16.to_be_bytes());
        item(0x306d, &[2]);
        item(0x406b, &35_u16.to_be_bytes());
        item(0x106e, b"Sigma\0");
        item(0x1070, b"18-35mm\0");
        item(0x3073, &[18, 0]);
        item(0x107d, b"12B\0");
        item(0x10a0, b"KOMODO 6K\0");
        item(0x10e5, b"a place\0");
        let mut file = vec![0; 0x5c];
        file[0x40] = 1;
        file[0x44..0x47].copy_from_slice(b"rdi");
        file[0x4c..0x50].copy_from_slice(&6144_u32.to_be_bytes());
        file[0x50..0x54].copy_from_slice(&3240_u32.to_be_bytes());
        file[0x56..0x58].copy_from_slice(&1001_u16.to_be_bytes());
        file[0x58..0x5c].copy_from_slice(&24_000_u32.to_be_bytes());
        file.extend((items.len() as u16).to_be_bytes());
        file.extend(items);
        let len = file.len() as u32;
        file[..4].copy_from_slice(&len.to_be_bytes());
        file[4..8].copy_from_slice(b"RED2");
        file.resize(12_288, 0);
        let size = file.len() as u64;
        let footer = &mut file[8192..];
        footer[4..8].copy_from_slice(b"REOB");
        footer[0x40..0x48].copy_from_slice(&size.to_be_bytes());
        footer[0x50..0x53].copy_from_slice(b"rdi");
        footer[0x5c..0x60].copy_from_slice(&240_u32.to_be_bytes());
        file
    }

    #[test]
    fn a_clip_of_red() {
        let some = |text: &str| Some(text.to_owned());
        let facts = read(&mut Source::new(Cursor::new(file())).unwrap()).unwrap();
        assert_eq!(
            facts.checked(),
            ClipFacts {
                make: some("RED"),
                model: some("KOMODO 6K"),
                reel: some("001"),
                clip: some("004"),
                scene: some("12B"),
                recorded: some("2026-08-15T10:12:00"),
                timecode: some("10:11:12:13"),
                frames: Some(240),
                rate: Rate::new(24_000, 1001),
                width: Some(6144),
                height: Some(3240),
                codec: some("REDCODE"),
                iso: Some(800),
                white_balance: Some(5600),
                shutter: Some(Shutter::time(0.02)),
                t_stop: Some(2.8),
                focal_length: Some(35.0),
                lens: some("Sigma 18-35mm"),
                gamma: some("Log3G10"),
                ..ClipFacts::default()
            }
        );
    }
}
