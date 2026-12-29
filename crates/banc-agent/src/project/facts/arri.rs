//! What ARRI's cameras write in their MXF files: a frame header of SMPTE
//! RDD 30 and the values of each image (ALEXA Mini, Mini LF), or documents and
//! sets of SMPTE RDD 55 (ALEXA 35). The places come from telemetry-parser
//! (`src/arri`), checked there on real clips.

use banc_proto::clip::{ClipFacts, Rate, Shutter};
use serde_json::Value;

use super::mxf::klvs;
use super::source::{f32_at, find, number, text_of, u16_at, u32_at};

const HEADER: usize = 4096;
/// Where the parts of a header start, and their size. Each starts with the
/// length that is really filled.
const PARTS: [(usize, usize); 6] = [
    (0x010, 68),
    (0x054, 268),
    (0x160, 528),
    (0x370, 200),
    (0x4f0, 552),
    (0x718, 220),
];

struct Header<'a>(&'a [u8]);

impl Header<'_> {
    /// A field, if the camera filled this part so far.
    fn field(&self, at: usize, len: usize) -> Option<&[u8]> {
        let (start, size) = *PARTS
            .iter()
            .find(|(from, size)| (*from..from + size).contains(&at))?;
        let filled = self.little(start)? as usize;
        (filled <= size && at + len <= start + filled)
            .then(|| self.0.get(at..at + len))
            .flatten()
    }

    fn little(&self, at: usize) -> Option<u32> {
        let bytes = self.0.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    fn u32(&self, at: usize) -> Option<u32> {
        self.field(at, 4)?;
        self.little(at).filter(|n| *n != u32::MAX)
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let bytes = self.field(at, 2)?;
        Some(u16::from_le_bytes(bytes.try_into().ok()?)).filter(|n| *n != u16::MAX)
    }

    fn text(&self, at: usize, len: usize) -> Option<String> {
        let bytes = self.field(at, len)?;
        let end = bytes.iter().position(|c| *c == 0xff).unwrap_or(len);
        text_of(&bytes[..end])
    }
}

fn stops(density: f64) -> f64 {
    density / 2_f64.log10()
}

/// The frame header that a camera writes among the metadata of its file.
pub(super) fn header(data: &[u8]) -> Option<ClipFacts> {
    let at = find(data, b"ARRI\x12\x34\x56\x78")?;
    let header = Header(data.get(at..at + HEADER)?);
    let rate = |at| Rate::of(f64::from(header.u32(at)?) / 1000.0);
    let filter = header.u16(0x388).filter(|kind| *kind != 0);
    let tint = header.u32(0x60).map(|n| f64::from(f32::from_bits(n)));
    Some(ClipFacts {
        model: header.text(0x2f8, 20).or_else(|| header.text(0x29c, 8)),
        reel: header.text(0x4f8, 8),
        clip: header.text(0x698, 24),
        lens: header.text(0x398, 32),
        iso: header.u32(0x74),
        white_balance: header.u32(0x5c),
        tint,
        nd: filter
            .and(header.u16(0x38a))
            .map(|n| stops(f64::from(n) / 1000.0)),
        sensor_rate: rate(0x1a0),
        ..ClipFacts::default()
    })
}

/// A document of an ALEXA 35. Its names are said once in all of them.
pub(super) fn document(json: &[u8]) -> ClipFacts {
    let read: Value = serde_json::from_slice(json).unwrap_or_default();
    let text = |key: &str| read.get(key)?.as_str().map(str::to_owned);
    ClipFacts {
        model: text("cameraModel"),
        lens: text("lensModel"),
        reel: text("reelName"),
        clip: text("clipName"),
        ..ClipFacts::default()
    }
}

/// The values of an image of an ALEXA Mini, 256 bytes.
pub(super) fn image_of_mini(data: &[u8]) -> ClipFacts {
    if data.len() != 256 {
        return ClipFacts::default();
    }
    let field = |at| u32_at(data, at).filter(|n| (1..1 << 31).contains(n));
    let thousandths = |at| field(at).map(|n| f64::from(n) / 1000.0);
    let version = field(0xfc).map_or(0, |n| if n >= 0x10000 { n >> 16 } else { n });
    let angle = match version {
        0..=2 => f32_at(data, 0x54).map(|n| n / 1000.0),
        _ => thousandths(0x54),
    };
    ClipFacts {
        focal_length: thousandths(0xa8),
        t_stop: thousandths(0xac),
        shutter: angle.map(Shutter::angle),
        ..ClipFacts::default()
    }
}

/// The values of an image of an ALEXA 35: sets of items.
pub(super) fn image_of_35(element: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    for (key, value) in klvs(element).flat_map(|(_, set)| klvs(set)) {
        if key[8..12] != [0x0e, 0x17, 0x01, 0x02] {
            continue;
        }
        let whole = || u32_at(value, 0).filter(|n| (1..1 << 31).contains(n) && value.len() == 4);
        let any = || match value.len() {
            2 => u16_at(value, 0).map(u32::from),
            _ => whole(),
        };
        let ratio = || Some((number::<4>(value, 0)?, number::<4>(value, 4)?));
        match (key[12], key[13]) {
            // A thousandth of a stop, T1 at 1000.
            (0x0d, 0x03) => {
                facts.t_stop = whole().map(|n| 2_f64.powf((f64::from(n) - 1000.0) / 2000.0));
            }
            (0x0d, 0x05) => facts.focal_length = whole().map(|n| f64::from(n) / 1000.0),
            (0x0e, 0x01) => {
                let time = ratio().filter(|(num, den)| *num > 0 && *den > 0);
                facts.shutter = time.map(|(num, den)| Shutter::time(num as f64 / den as f64));
            }
            (0x0e, 0x03) => facts.iso = any(),
            (0x0e, 0x05) => facts.white_balance = any(),
            (0x0e, 0x06) => facts.tint = f32_at(value, 0),
            (0x0e, 0x07) => {
                facts.sensor_rate = ratio().and_then(|(num, den)| Rate::new(num, den));
            }
            // An early version of the camera wrote thousandths.
            (0x0e, 0x08) => {
                let density = f32_at(value, 0).map(|n| if n > 10.0 { n / 1000.0 } else { n });
                facts.nd = density.map(stops);
            }
            _ => {}
        }
    }
    facts
}
