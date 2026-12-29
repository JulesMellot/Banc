//! The few Exif values of a clip, from the TIFF that Canon and Panasonic put
//! in it. The folder of the position (0x8825) is never opened, and the
//! serial numbers are never read.

use banc_proto::clip::{ClipFacts, Shutter};

use super::source::text_of;

struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

impl Tiff<'_> {
    fn number(&self, at: usize, len: usize) -> Option<u64> {
        let bytes = self.data.get(at..at.checked_add(len)?)?;
        let add = |n: u64, byte: &u8| n << 8 | u64::from(*byte);
        Some(match self.little {
            true => bytes.iter().rev().fold(0, add),
            false => bytes.iter().fold(0, add),
        })
    }

    fn u16(&self, at: usize) -> Option<u64> {
        self.number(at, 2)
    }

    fn at(&self, at: usize) -> Option<usize> {
        usize::try_from(self.number(at, 4)?).ok()
    }

    fn ratio(&self, at: usize) -> Option<f64> {
        let (num, den) = (self.number(at, 4)?, self.number(at.checked_add(4)?, 4)?);
        (den > 0).then(|| num as f64 / den as f64)
    }

    /// Reads a folder, and gives the place of the one of Exif.
    fn folder(&self, at: usize, facts: &mut ClipFacts) -> Option<usize> {
        let mut exif = None;
        for entry in 0..usize::try_from(self.u16(at)?).ok()?.min(512) {
            let entry = at.checked_add(2 + entry * 12)?;
            let count = self.at(entry.checked_add(4)?)?;
            let value = entry.checked_add(8)?;
            let text = || {
                let from = if count <= 4 { value } else { self.at(value)? };
                text_of(self.data.get(from..from.checked_add(count.min(256))?)?)
            };
            let ratio = || self.ratio(self.at(value)?).filter(|n| *n > 0.0);
            match self.u16(entry)? {
                0x010f => facts.make = text(),
                0x0110 => facts.model = text(),
                0x8769 => exif = self.at(value),
                0x829a => facts.shutter = ratio().map(Shutter::time),
                0x829d => facts.f_stop = ratio(),
                0x8827 => facts.iso = self.u16(value).map(|iso| iso as u32),
                0x920a => facts.focal_length = ratio(),
                0xa434 => facts.lens = text(),
                _ => {}
            }
        }
        exif
    }
}

pub(super) fn read(data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    let little = match data.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return facts,
    };
    let tiff = Tiff { data, little };
    if let Some(exif) = tiff.at(4).and_then(|first| tiff.folder(first, &mut facts)) {
        tiff.folder(exif, &mut facts);
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_points_at_itself_ends() {
        let mut data = b"II*\0\x08\0\0\0\x02\0".to_vec();
        for (tag, value) in [(0x8769_u16, 8_u32), (0x8825, 8)] {
            data.extend(tag.to_le_bytes());
            data.extend(4_u16.to_le_bytes());
            data.extend(1_u32.to_le_bytes());
            data.extend(value.to_le_bytes());
        }
        assert_eq!(read(&data), ClipFacts::default());
    }

    #[test]
    fn exif_values_are_read_in_both_orders() {
        let mut data = b"MM\0*\0\0\0\x08\0\x03".to_vec();
        for (tag, kind, count, value) in [
            (0x829a_u16, 5_u16, 1_u32, 50_u32),
            (0x8827, 3, 1, 800 << 16),
            (0xa434, 2, 8, 58),
        ] {
            data.extend(tag.to_be_bytes());
            data.extend(kind.to_be_bytes());
            data.extend(count.to_be_bytes());
            data.extend(value.to_be_bytes());
        }
        data.resize(50, 0);
        data.extend([0, 0, 0, 1, 0, 0, 0, 50]);
        data.extend(b"RF 50mm\0");
        let facts = read(&data);
        assert_eq!(facts.iso, Some(800));
        assert_eq!(facts.lens.as_deref(), Some("RF 50mm"));
        assert_eq!(facts.shutter, Some(Shutter::time(0.02)));
    }
}
