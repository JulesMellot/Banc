//! What an MP4 or a MOV says of itself: codec, size, frame rate, time code.
//!
//! Only the index of the file is read, wherever it is: Resolve writes it at
//! the end. Nothing here trusts the file, which comes from a workstation:
//! every length is checked, and a file that says something odd is refused.

use std::future::Future;
use std::ops::Range;

use serde::Serialize;

/// The index of ten hours at 60 frames per second stays far below.
const LARGEST_INDEX: u64 = 32 << 20;
/// Boxes at the top of a file. Resolve writes four or five.
const TOP_BOXES: usize = 64;

/// A file that can be read in parts.
pub trait ReadAt {
    type Error;
    fn size(&self) -> u64;
    fn read(&self, range: Range<u64>) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + Send;
}

/// Why browsers would not play a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsuitable {
    ProRes,
    Dnx,
    /// Neither H.264 nor HEVC.
    Codec,
    /// Neither an MP4 nor a MOV, or a damaged one.
    Unreadable,
    /// Without a fixed rate, a frame has no number.
    VariableRate,
}

#[derive(Debug)]
pub enum Failed<E> {
    Read(E),
    Unsuitable(Unsuitable),
}

impl<E> From<Unsuitable> for Failed<E> {
    fn from(why: Unsuitable) -> Self {
        Self::Unsuitable(why)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Movie {
    /// As browsers name it (RFC 6381): `avc1.640028`, `hvc1.1.6.L120.90`.
    pub video: String,
    /// Four letters of the file, such as `mp4a` or `sowt`.
    pub sound: Option<String>,
    pub width: u32,
    pub height: u32,
    /// Frames per second, as a fraction.
    pub rate: (u32, u32),
    pub frames: u32,
    /// Time code of the first frame, counted in frames.
    pub start_frame: Option<u32>,
    pub drop_frame: bool,
}

type Name = [u8; 4];

/// The boxes of one box, one after another. Stops at the first odd length.
struct Boxes<'a>(&'a [u8]);

impl<'a> Iterator for Boxes<'a> {
    type Item = (Name, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let size = u32_at(self.0, 0)? as usize;
        let name = array(self.0, 4)?;
        let (head, size) = match size {
            0 => (8, self.0.len()),
            1 => (16, usize::try_from(u64_at(self.0, 8)?).ok()?),
            size => (8, size),
        };
        let content = self.0.get(head..size)?;
        self.0 = &self.0[size..];
        Some((name, content))
    }
}

fn array<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    array(data, at).map(u16::from_be_bytes)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    array(data, at).map(u32::from_be_bytes)
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    array(data, at).map(u64::from_be_bytes)
}

fn find<'a>(data: &'a [u8], path: &[&Name]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, name| {
        Boxes(data)
            .find(|(found, _)| found == *name)
            .map(|(_, content)| content)
    })
}

/// Reads the index of a file, and the time code it points to.
pub async fn read<R: ReadAt>(file: &R) -> Result<Movie, Failed<R::Error>> {
    let index = index(file).await?;
    let mut movie = None;
    let mut sound = None;
    let mut time_code = None;
    for track in tracks(&index) {
        match &track.kind {
            b"vide" if movie.is_none() => movie = Some(picture(&track)?),
            b"soun" if sound.is_none() => {
                sound = track
                    .entry()
                    .map(|(name, _)| String::from_utf8_lossy(&name).trim().to_owned());
            }
            b"tmcd" if time_code.is_none() => time_code = clock(&track),
            _ => {}
        }
    }
    let mut movie = movie.ok_or(Unsuitable::Unreadable)?;
    movie.sound = sound;
    if let Some(clock) = time_code {
        let (num, den) = movie.rate;
        let end = clock.at.checked_add(4).filter(|end| *end <= file.size());
        // A clock at another rate says nothing of the frames.
        if let Some(end) = end.filter(|_| u32::from(clock.per_second) == num.div_ceil(den)) {
            let sample = file.read(clock.at..end).await.map_err(Failed::Read)?;
            movie.start_frame = u32_at(&sample, 0);
            movie.drop_frame = clock.drop && matches!(num.div_ceil(den), 30 | 60);
        }
    }
    Ok(movie)
}

async fn index<R: ReadAt>(file: &R) -> Result<Vec<u8>, Failed<R::Error>> {
    let mut at = 0u64;
    for number in 0..TOP_BOXES {
        let end = at.saturating_add(16).min(file.size());
        if end.saturating_sub(at) < 8 {
            break;
        }
        let head = file.read(at..end).await.map_err(Failed::Read)?;
        let name: Name = array(&head, 4).ok_or(Unsuitable::Unreadable)?;
        if number == 0 && !matches!(&name, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free") {
            break;
        }
        let (skipped, size) = match u32_at(&head, 0) {
            Some(0) => (8, file.size() - at),
            Some(1) => (16, u64_at(&head, 8).ok_or(Unsuitable::Unreadable)?),
            Some(size) => (8, u64::from(size)),
            None => break,
        };
        let next = at.checked_add(size).filter(|next| *next <= file.size());
        let Some(next) = next.filter(|_| size >= skipped) else {
            break;
        };
        if &name == b"moov" {
            if size > LARGEST_INDEX || size == skipped {
                break;
            }
            return file.read(at + skipped..next).await.map_err(Failed::Read);
        }
        at = next;
    }
    Err(Unsuitable::Unreadable.into())
}

struct Track<'a> {
    kind: Name,
    media: &'a [u8],
    /// The tables of the samples.
    table: &'a [u8],
}

impl<'a> Track<'a> {
    /// How the samples are encoded.
    fn entry(&self) -> Option<(Name, &'a [u8])> {
        Boxes(find(self.table, &[b"stsd"])?.get(8..)?).next()
    }
}

fn tracks(index: &[u8]) -> impl Iterator<Item = Track<'_>> {
    Boxes(index)
        .filter(|(name, _)| name == b"trak")
        .filter_map(|(_, track)| {
            let media = find(track, &[b"mdia"])?;
            Some(Track {
                kind: array(find(media, &[b"hdlr"])?, 8)?,
                media,
                table: find(media, &[b"minf", b"stbl"])?,
            })
        })
}

fn picture(track: &Track<'_>) -> Result<Movie, Unsuitable> {
    let (name, entry) = track.entry().ok_or(Unsuitable::Unreadable)?;
    // After the fixed part of a video description.
    let more = entry.get(78..).unwrap_or_default();
    let video = match &name {
        b"avc1" | b"avc3" => find(more, &[b"avcC"]).and_then(|config| h264(name, config)),
        b"hvc1" | b"hev1" => find(more, &[b"hvcC"]).and_then(|config| hevc(name, config)),
        b"apch" | b"apcn" | b"apcs" | b"apco" | b"ap4h" | b"ap4x" => {
            return Err(Unsuitable::ProRes)
        }
        b"AVdn" | b"AVdh" => return Err(Unsuitable::Dnx),
        _ => return Err(Unsuitable::Codec),
    };
    let size = |at| u16_at(entry, at).map(u32::from).filter(|side| *side > 0);
    let (Some(video), Some(width), Some(height)) = (video, size(24), size(26)) else {
        return Err(Unsuitable::Unreadable);
    };
    let (rate, frames) = rate(track)?;
    Ok(Movie {
        video,
        sound: None,
        width,
        height,
        rate,
        frames,
        start_frame: None,
        drop_frame: false,
    })
}

fn h264(name: Name, config: &[u8]) -> Option<String> {
    let [profile, limits, level]: [u8; 3] = array(config, 1)?;
    let name = String::from_utf8_lossy(&name);
    Some(format!("{name}.{profile:02X}{limits:02X}{level:02X}"))
}

/// ISO/IEC 14496-15, annex E.
fn hevc(name: Name, config: &[u8]) -> Option<String> {
    let profile = *config.get(1)?;
    let space = ["", "A", "B", "C"][usize::from(profile >> 6)];
    let tier = if profile & 0x20 == 0 { 'L' } else { 'H' };
    let compatible = u32_at(config, 2)?.reverse_bits();
    let limits: [u8; 6] = array(config, 6)?;
    let level = *config.get(12)?;
    let name = String::from_utf8_lossy(&name);
    let mut text = format!(
        "{name}.{space}{}.{compatible:X}.{tier}{level}",
        profile & 0x1f
    );
    let used = limits.iter().rposition(|byte| *byte != 0);
    for byte in &limits[..used.map_or(0, |last| last + 1)] {
        text.push_str(&format!(".{byte:X}"));
    }
    Some(text)
}

/// Rates that a file often gives rounded to its own clock.
const RATES: [(u32, u32); 13] = [
    (24_000, 1001),
    (24, 1),
    (25, 1),
    (30_000, 1001),
    (30, 1),
    (48_000, 1001),
    (48, 1),
    (50, 1),
    (60_000, 1001),
    (60, 1),
    (100, 1),
    (120_000, 1001),
    (120, 1),
];

fn rate(track: &Track<'_>) -> Result<((u32, u32), u32), Unsuitable> {
    let unreadable = Unsuitable::Unreadable;
    let head = find(track.media, &[b"mdhd"]).ok_or(unreadable)?;
    let at = if head.first() == Some(&1) { 20 } else { 12 };
    let clock = u32_at(head, at).filter(|c| *c > 0).ok_or(unreadable)?;
    let times = find(track.table, &[b"stts"]).ok_or(unreadable)?;
    let entries = times.get(8..).ok_or(unreadable)?;
    let mut lengths: Vec<(u32, u32)> = entries
        .as_chunks::<8>()
        .0
        .iter()
        .filter_map(|entry| Some((u32_at(entry, 0)?, u32_at(entry, 4)?)))
        .filter(|(count, _)| *count > 0)
        .collect();
    let frames: u64 = lengths.iter().map(|(count, _)| u64::from(*count)).sum();
    let frames = u32::try_from(frames).map_err(|_| unreadable)?;
    if frames == 0 {
        return Err(unreadable);
    }
    // Some programs give any length to the last frame.
    if let [.., (_, usual), (1, last)] = lengths[..] {
        if usual.abs_diff(last) > 1 {
            lengths.pop();
        }
    }
    let shortest = lengths.iter().map(|(_, length)| *length).min();
    let longest = lengths.iter().map(|(_, length)| *length).max();
    let (Some(shortest), Some(longest)) = (shortest, longest) else {
        return Err(unreadable);
    };
    // One unit apart: a rate that the clock of the file cannot say exactly.
    if shortest == 0 || longest - shortest > 1 {
        return Err(Unsuitable::VariableRate);
    }
    let count: f64 = lengths.iter().map(|(count, _)| f64::from(*count)).sum();
    let ticks: f64 = lengths
        .iter()
        .map(|(count, length)| f64::from(*count) * f64::from(*length))
        .sum();
    let found = count * f64::from(clock) / ticks;
    let near = |(num, den): &(u32, u32)| {
        let known = f64::from(*num) / f64::from(*den);
        (found / known - 1.0).abs() < 0.0004
    };
    if let Some(known) = RATES.iter().find(|rate| near(rate)) {
        return Ok((*known, frames));
    }
    if longest != shortest || !(1.0..=240.0).contains(&found) {
        return Err(Unsuitable::VariableRate);
    }
    let shared = common_divisor(clock, shortest);
    Ok(((clock / shared, shortest / shared), frames))
}

fn common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        common_divisor(b, a % b)
    }
}

struct Clock {
    drop: bool,
    per_second: u8,
    /// Where the first time code is, in the file.
    at: u64,
}

fn clock(track: &Track<'_>) -> Option<Clock> {
    let (_, entry) = track.entry().filter(|(name, _)| name == b"tmcd")?;
    let at = match find(track.table, &[b"stco"]) {
        Some(table) => u64::from(u32_at(table, 8)?),
        None => u64_at(find(track.table, &[b"co64"])?, 8)?,
    };
    Some(Clock {
        drop: u32_at(entry, 12)? & 1 == 1,
        per_second: *entry.get(24)?,
        at,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::review) struct Memory(pub Vec<u8>);

    impl ReadAt for Memory {
        type Error = ();
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
        async fn read(&self, range: Range<u64>) -> Result<Vec<u8>, ()> {
            assert!(range.start < range.end, "{range:?}");
            let range = range.start as usize..range.end as usize;
            self.0.get(range).map(<[u8]>::to_vec).ok_or(())
        }
    }

    fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let content = parts.concat();
        let mut all = (content.len() as u32 + 8).to_be_bytes().to_vec();
        all.extend(name);
        all.extend(content);
        all
    }

    fn numbers(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    fn track(kind: &[u8; 4], clock: u32, entry: Vec<u8>, times: &[u32], at: u32) -> Vec<u8> {
        let mut lengths = vec![0, times.len() as u32 / 2];
        lengths.extend(times);
        let table = boxed(
            b"stbl",
            &[
                &boxed(b"stsd", &[&numbers(&[0, 1]), &entry]),
                &boxed(b"stts", &[&numbers(&lengths)]),
                &boxed(b"stco", &[&numbers(&[0, 1, at])]),
            ],
        );
        let media = boxed(
            b"mdia",
            &[
                &boxed(b"mdhd", &[&numbers(&[0, 0, 0, clock, 0, 0])]),
                &boxed(b"hdlr", &[&numbers(&[0, 0]), kind, &[0; 12]]),
                &boxed(b"minf", &[&table]),
            ],
        );
        boxed(b"trak", &[&media])
    }

    fn video_entry(name: &[u8; 4], config: Vec<u8>) -> Vec<u8> {
        let mut fixed = [0; 78];
        fixed[24..26].copy_from_slice(&1920u16.to_be_bytes());
        fixed[26..28].copy_from_slice(&1080u16.to_be_bytes());
        // Four zeros at the end, as QuickTime writes.
        boxed(name, &[&fixed, &config, &[0; 4]])
    }

    fn avc() -> Vec<u8> {
        video_entry(b"avc1", boxed(b"avcC", &[&[1, 0x64, 0, 0x28, 0xff]]))
    }

    /// A file of `times` at `clock`, its time code at the first byte of the
    /// media, and the index after it.
    fn file(
        entry: Vec<u8>,
        clock: u32,
        times: &[u32],
        time_code: Option<(u32, u32, u8)>,
    ) -> Vec<u8> {
        let start = time_code.map_or(0, |(start, _, _)| start);
        let mut all = boxed(b"ftyp", &[b"qt  "]);
        all.extend(boxed(b"wide", &[]));
        let at = all.len() as u32 + 8;
        all.extend(boxed(b"mdat", &[&start.to_be_bytes(), &[7; 5000]]));
        let mut tracks = track(b"vide", clock, entry, times, 0);
        tracks.extend(track(
            b"soun",
            48_000,
            boxed(b"sowt", &[&[0; 28]]),
            &[9, 1],
            0,
        ));
        if let Some((_, flags, per_second)) = time_code {
            let mut entry = numbers(&[0, 0, 0, flags, clock, 1]);
            entry.extend([per_second, 0]);
            tracks.extend(track(
                b"tmcd",
                clock,
                boxed(b"tmcd", &[&entry]),
                &[1, 1],
                at,
            ));
        }
        all.extend(boxed(b"moov", &[&boxed(b"mvhd", &[&[0; 100]]), &tracks]));
        all
    }

    async fn refused(file: Vec<u8>) -> Unsuitable {
        match read(&Memory(file)).await {
            Err(Failed::Unsuitable(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_file_says_what_the_page_needs() {
        let file = file(avc(), 24_000, &[1440, 1001], Some((86_400, 0, 24)));
        let movie = read(&Memory(file)).await.unwrap();
        assert_eq!(
            movie,
            Movie {
                video: "avc1.640028".into(),
                sound: Some("sowt".into()),
                width: 1920,
                height: 1080,
                rate: (24_000, 1001),
                frames: 1440,
                start_frame: Some(86_400),
                drop_frame: false,
            }
        );
    }

    #[tokio::test]
    async fn a_time_code_can_drop_frames() {
        let dropping = file(avc(), 30_000, &[100, 1001], Some((107_892, 1, 30)));
        let movie = read(&Memory(dropping)).await.unwrap();
        assert_eq!((movie.start_frame, movie.drop_frame), (Some(107_892), true));
        // At another rate than the pictures: better none than a wrong one.
        let other = file(avc(), 50, &[100, 1], Some((90_000, 0, 25)));
        assert_eq!(read(&Memory(other)).await.unwrap().start_frame, None);
        let none = file(avc(), 25, &[100, 1], None);
        assert_eq!(read(&Memory(none)).await.unwrap().start_frame, None);
    }

    #[tokio::test]
    async fn rates_are_exact_even_when_the_clock_is_not() {
        for (clock, times, rate) in [
            (25, vec![100, 1], (25, 1)),
            (12_800, vec![100, 512], (25, 1)),
            (600, vec![49, 20, 1, 21, 49, 20, 1, 21], (30_000, 1001)),
            (1000, vec![17, 42, 7, 41], (24_000, 1001)),
            (90_000, vec![100, 7500], (12, 1)),
            (25, vec![100, 1, 1, 40], (25, 1)),
        ] {
            let movie = read(&Memory(file(avc(), clock, &times, None))).await;
            assert_eq!(movie.unwrap().rate, rate, "{clock} {times:?}");
        }
        for times in [vec![100, 1000, 50, 2000], vec![10, 0]] {
            let varying = file(avc(), 25_000, &times, None);
            assert_eq!(refused(varying).await, Unsuitable::VariableRate);
        }
    }

    #[test]
    fn hevc_is_named_as_browsers_expect() {
        let mut config = vec![1, 0x01, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 93];
        assert_eq!(hevc(*b"hvc1", &config).unwrap(), "hvc1.1.6.L93.90");
        config[1] = 0x22;
        config[2..6].copy_from_slice(&[0x20, 0, 0, 0]);
        assert_eq!(hevc(*b"hev1", &config).unwrap(), "hev1.2.4.H93.90");
        assert_eq!(hevc(*b"hvc1", &config[..9]), None);
    }

    #[tokio::test]
    async fn what_browsers_cannot_play_is_named() {
        for (name, why) in [
            (b"apcn", Unsuitable::ProRes),
            (b"ap4h", Unsuitable::ProRes),
            (b"AVdh", Unsuitable::Dnx),
            (b"mjpa", Unsuitable::Codec),
            // Without the description that every H.264 has.
            (b"avc1", Unsuitable::Unreadable),
        ] {
            let entry = video_entry(name, Vec::new());
            assert_eq!(refused(file(entry, 25, &[9, 1], None)).await, why);
        }
    }

    #[tokio::test]
    async fn a_damaged_file_is_refused() {
        let whole = file(avc(), 25, &[100, 1], Some((0, 0, 25)));
        // Cut anywhere: an error, never a panic nor a read past the end.
        for end in (0..whole.len()).step_by(7) {
            assert_eq!(refused(whole[..end].to_vec()).await, Unsuitable::Unreadable);
        }
        for other in [
            b"\x06\x0e\x2b\x34\x02\x05\x01\x01 an MXF file".to_vec(),
            [
                &boxed(b"ftyp", &[]),
                &numbers(&[1, 0x6d6f_6f76, u32::MAX, u32::MAX])[..],
            ]
            .concat(),
            [&boxed(b"ftyp", &[]), &numbers(&[3, 0x6d6f_6f76])[..]].concat(),
            boxed(b"moov", &[]),
        ] {
            assert_eq!(refused(other).await, Unsuitable::Unreadable);
        }
        // Any byte of the index changed: whatever is said, nothing breaks.
        let index = whole.len() - 1200.min(whole.len());
        for at in index..whole.len() {
            let mut changed = whole.clone();
            changed[at] ^= 0xff;
            let _ = read(&Memory(changed)).await;
        }
    }
}
