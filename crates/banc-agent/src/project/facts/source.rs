//! Bounded reading of a file that nobody vouches for: a clip may be cut,
//! damaged, or made to break its reader. Nothing here is allocated from a
//! size that the file states before that size is checked.

use std::io::{Read, Seek, SeekFrom};

/// For one clip, whatever its size. A clip of an hour needs a few hundred
/// kilobytes.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_READS: u32 = 4096;
/// At once.
pub(super) const MAX_PIECE: usize = 1024 * 1024;

pub(super) struct Source<R> {
    file: R,
    pub size: u64,
    bytes: u64,
    reads: u32,
}

impl<R: Read + Seek> Source<R> {
    pub fn new(mut file: R) -> Option<Self> {
        let size = file.seek(SeekFrom::End(0)).ok()?;
        Some(Self {
            file,
            size,
            bytes: MAX_BYTES,
            reads: MAX_READS,
        })
    }

    /// Exactly these bytes. `None` past the end, or once enough was read.
    pub fn read(&mut self, at: u64, len: usize) -> Option<Vec<u8>> {
        let end = at.checked_add(len as u64)?;
        if len > MAX_PIECE || end > self.size {
            return None;
        }
        self.reads = self.reads.checked_sub(1)?;
        self.bytes = self.bytes.checked_sub(len as u64)?;
        self.file.seek(SeekFrom::Start(at)).ok()?;
        let mut read = vec![0; len];
        self.file.read_exact(&mut read).ok()?;
        Some(read)
    }

    /// The bytes of a range, or only the first ones of a long range.
    pub fn read_up_to(&mut self, at: u64, end: u64, most: usize) -> Option<Vec<u8>> {
        let len = end.min(self.size).checked_sub(at)?;
        self.read(at, usize::try_from(len).map_or(most, |len| len.min(most)))
    }
}

/// A big-endian number of `N` bytes, 8 at most.
pub(super) fn number<const N: usize>(data: &[u8], at: usize) -> Option<u64> {
    let bytes = data.get(at..at.checked_add(N)?)?;
    Some(bytes.iter().fold(0, |n, byte| n << 8 | u64::from(*byte)))
}

pub(super) fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    number::<2>(data, at).map(|n| n as u16)
}

pub(super) fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    number::<4>(data, at).map(|n| n as u32)
}

pub(super) fn f32_at(data: &[u8], at: usize) -> Option<f64> {
    let value = f32::from_bits(u32_at(data, at)?);
    value.is_finite().then(|| f64::from(value))
}

/// Up to the first zero.
pub(super) fn text_of(data: &[u8]) -> Option<String> {
    let end = data.iter().position(|c| *c == 0).unwrap_or(data.len());
    let text = String::from_utf8_lossy(&data[..end]);
    banc_proto::clip::text(&text)
}

pub(super) fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|part| part == what)
}
