//! The picture of a drawing: a PNG as large as the timeline, transparent but
//! for the strokes, with the look of the page (`ui/src/review/Paint.svelte`,
//! `ui/src/lib/drawing.ts`).
//!
//! The same strokes give the same bytes on every machine, so that two
//! workstations that add the same drawing publish the same file. This is why
//! there is neither trigonometry, whose last digit depends on the system, nor
//! a compression library, whose choices depend on the processor.

use std::io::{self, Write};

use banc_proto::review::{Drawing, Ink, Stroke, Tool, SIDE, THICKNESS};

/// The dark edge is this much larger than the stroke, both sides together.
const EDGE: f32 = 1.9;
/// How much the edge hides.
const EDGE_ALPHA: f32 = 0.55;
/// The cosine and the sine of half the angle of a head: 0.5 radian.
const HEAD: (f32, f32) = (0.877_582_6, 0.479_425_55);
/// Larger than any timeline of Resolve.
pub const MOST_SIDE: u32 = 32_768;

type Point = (f32, f32);
/// Straight alpha, from 0 to 1.
type Color = [f32; 4];

fn ink(ink: Ink) -> Color {
    let (r, g, b) = match ink {
        Ink::Red => (255.0, 59.0, 48.0),
        Ink::Yellow => (255.0, 214.0, 10.0),
        Ink::Green => (48.0, 219.0, 91.0),
        Ink::White => (255.0, 255.0, 255.0),
    };
    [r / 255.0, g / 255.0, b / 255.0, 1.0]
}

/// The lines of a stroke, in pixels.
fn lines(stroke: &Stroke, width: f32, height: f32) -> Vec<(Point, Point)> {
    let side = f32::from(SIDE);
    let at = |[x, y]: &[u16; 2]| (f32::from(*x) / side * width, f32::from(*y) / side * height);
    let points: Vec<Point> = stroke.points.iter().map(at).collect();
    match (stroke.tool, points.as_slice()) {
        (_, []) => Vec::new(),
        (_, [dot]) => vec![(*dot, *dot)],
        (Tool::Pen, points) => points.windows(2).map(|two| (two[0], two[1])).collect(),
        (Tool::Rect, [a, c, ..]) => {
            let (b, d) = ((c.0, a.1), (a.0, c.1));
            vec![(*a, b), (b, *c), (*c, d), (d, *a)]
        }
        (Tool::Arrow, [from, to, ..]) => {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let length = (dx * dx + dy * dy).sqrt();
            if length == 0.0 {
                return vec![(*from, *to)];
            }
            let head = (width * f32::from(THICKNESS) * 6.0 / side).min(length / 2.0);
            let (x, y) = (dx / length * head, dy / length * head);
            let (cos, sin) = HEAD;
            let left = (to.0 - (x * cos - y * sin), to.1 - (y * cos + x * sin));
            let right = (to.0 - (x * cos + y * sin), to.1 - (y * cos - x * sin));
            vec![(*from, *to), (left, *to), (*to, right)]
        }
    }
}

/// The square of the distance from a point to a line with two ends.
fn distance((x, y): Point, (a, b): (Point, Point)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let along = if length == 0.0 {
        0.0
    } else {
        (((x - a.0) * dx + (y - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    let (ex, ey) = (x - a.0 - along * dx, y - a.1 - along * dy);
    ex * ex + ey * ey
}

/// The pixels of the row at `y` that may be this close to a line.
fn reach((a, b): (Point, Point), y: f32, radius: f32, width: usize) -> std::ops::Range<usize> {
    let (low, high) = (y - radius, y + radius);
    let dy = b.1 - a.1;
    // The part of the line that is in the band of the row.
    let (from, to) = if dy == 0.0 {
        if a.1 < low || a.1 > high {
            return 0..0;
        }
        (0.0, 1.0)
    } else {
        let (one, two) = ((low - a.1) / dy, (high - a.1) / dy);
        (one.min(two).max(0.0), one.max(two).min(1.0))
    };
    if from > to {
        return 0..0;
    }
    let (one, two) = (a.0 + from * (b.0 - a.0), a.0 + to * (b.0 - a.0));
    let first = (one.min(two) - radius - 1.0).max(0.0) as usize;
    let last = (one.max(two) + radius + 1.0).max(0.0) as usize;
    first.min(width)..last.saturating_add(1).min(width)
}

/// Paints a color over what is there.
fn over(under: &mut Color, color: Color, coverage: f32) {
    let alpha = color[3] * coverage;
    let kept = under[3] * (1.0 - alpha);
    let all = alpha + kept;
    if all <= 0.0 {
        return;
    }
    for (under_one, one) in under.iter_mut().zip(color).take(3) {
        *under_one = (one * alpha + *under_one * kept) / all;
    }
    under[3] = all;
}

/// Writes the picture. One row at a time: a large one takes no memory.
pub fn write(drawing: &Drawing, width: u32, height: u32, output: impl Write) -> io::Result<()> {
    let valid = 1..=MOST_SIDE;
    if !drawing.is_valid() || !valid.contains(&width) || !valid.contains(&height) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut png = Png::new(output, width, height)?;
    let (across, down) = (width as f32, height as f32);
    let thin = across * f32::from(THICKNESS) / f32::from(SIDE) / 2.0;
    let thick = thin * EDGE;
    let strokes = drawing.strokes.iter();
    let strokes: Vec<_> = strokes
        .map(|stroke| (ink(stroke.color), lines(stroke, across, down)))
        .collect();
    let columns = width as usize;
    let mut row = vec![[0.0; 4]; columns];
    let mut near = vec![f32::INFINITY; columns];
    let mut bytes = vec![0; columns * 4];
    for number in 0..height {
        row.fill([0.0; 4]);
        let y = number as f32 + 0.5;
        for (color, lines) in &strokes {
            let mut touched = columns..0;
            for line in lines {
                let range = reach(*line, y, thick + 1.0, columns);
                if range.is_empty() {
                    continue;
                }
                touched = touched.start.min(range.start)..touched.end.max(range.end);
                for x in range {
                    near[x] = near[x].min(distance((x as f32 + 0.5, y), *line));
                }
            }
            // As the page does: the whole edge, then the whole stroke on it.
            for x in touched {
                let away = std::mem::replace(&mut near[x], f32::INFINITY);
                if away.is_finite() {
                    let away = away.sqrt();
                    let within = |radius: f32| (radius + 0.5 - away).clamp(0.0, 1.0);
                    over(&mut row[x], [0.0, 0.0, 0.0, EDGE_ALPHA], within(thick));
                    over(&mut row[x], *color, within(thin));
                }
            }
        }
        for (pixel, color) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&row) {
            for (byte, part) in pixel.iter_mut().zip(color) {
                *byte = (part * 255.0 + 0.5) as u8;
            }
        }
        png.row(&bytes)?;
    }
    png.end()
}

/// Bytes of compressed data in one chunk of the file.
const CHUNK: usize = 64 * 1024;
const LONGEST: usize = 258;
const SHORTEST: usize = 3;

/// Writes a PNG of 8 bits per color with transparency.
struct Png<W> {
    output: W,
    crcs: [u32; 256],
    /// The row before, for the difference with it.
    before: Vec<u8>,
    data: Vec<u8>,
    /// Bits not in `data` yet, the first one lowest.
    bits: u64,
    count: u32,
    adler: (u32, u32),
}

impl<W: Write> Png<W> {
    fn new(output: W, width: u32, height: u32) -> io::Result<Self> {
        let crc = |number: usize| {
            (0..8).fold(number as u32, |crc, _| {
                (crc >> 1) ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 }
            })
        };
        let mut png = Self {
            output,
            crcs: std::array::from_fn(crc),
            before: vec![0; width as usize * 4],
            // How the zlib data starts.
            data: vec![0x78, 0x01],
            bits: 0,
            count: 0,
            adler: (1, 0),
        };
        png.output.write_all(b"\x89PNG\r\n\x1a\n")?;
        let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
        // 8 bits, colors with transparency, nothing special.
        header.extend([8, 6, 0, 0, 0]);
        png.chunk(b"IHDR", &header)?;
        // One block, the last one, with the codes that everyone knows.
        png.push(0b011, 3);
        Ok(png)
    }

    fn chunk(&mut self, kind: &[u8; 4], data: &[u8]) -> io::Result<()> {
        let crc = kind.iter().chain(data).fold(u32::MAX, |crc, byte| {
            self.crcs[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8)
        });
        self.output.write_all(&(data.len() as u32).to_be_bytes())?;
        self.output.write_all(kind)?;
        self.output.write_all(data)?;
        self.output.write_all(&(!crc).to_be_bytes())
    }

    fn push(&mut self, bits: u32, count: u32) {
        self.bits |= u64::from(bits) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.data.push(self.bits as u8);
            self.bits >>= 8;
            self.count -= 8;
        }
    }

    /// The codes are written from their highest bit.
    fn code(&mut self, code: u32, count: u32) {
        self.push(code.reverse_bits() >> (32 - count), count);
    }

    fn symbol(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.code(0x30 + symbol, 8),
            144..=255 => self.code(0x190 + symbol - 144, 9),
            256..=279 => self.code(symbol - 256, 7),
            _ => self.code(0xc0 + symbol - 280, 8),
        }
    }

    /// The same bytes as those just before, `length` of them.
    fn repeat(&mut self, length: usize, distance: usize) {
        let length = length as u32;
        let (symbol, extra, bits) = match length {
            258 => (285, 0, 0),
            3..=10 => (254 + length, 0, 0),
            _ => {
                let bits = (length - 3).ilog2() - 2;
                let step = (length - 3) >> bits;
                (
                    257 + 4 * bits + step,
                    (length - 3) & ((1 << bits) - 1),
                    bits,
                )
            }
        };
        self.symbol(symbol);
        self.push(extra, bits);
        // Only 1 and 4 are used, which need nothing more.
        self.code(distance as u32 - 1, 5);
    }

    fn row(&mut self, row: &[u8]) -> io::Result<()> {
        // The difference with the row above: mostly zeros.
        let mut line = Vec::with_capacity(row.len() + 1);
        line.push(2);
        line.extend(
            row.iter()
                .zip(&self.before)
                .map(|(a, b)| a.wrapping_sub(*b)),
        );
        self.before.copy_from_slice(row);
        for byte in &line {
            self.adler.0 = (self.adler.0 + u32::from(*byte)) % 65_521;
            self.adler.1 = (self.adler.1 + self.adler.0) % 65_521;
        }
        let mut at = 0;
        while at < line.len() {
            let run = |distance: usize| {
                let Some(from) = at.checked_sub(distance) else {
                    return 0;
                };
                let same = line[at..].iter().zip(&line[from..]);
                same.take(LONGEST).take_while(|(a, b)| a == b).count()
            };
            let (one, four) = (run(1), run(4));
            let (length, distance) = if four > one { (four, 4) } else { (one, 1) };
            if length >= SHORTEST {
                self.repeat(length, distance);
                at += length;
            } else {
                self.symbol(line[at].into());
                at += 1;
            }
        }
        if self.data.len() >= CHUNK {
            let data = std::mem::take(&mut self.data);
            self.chunk(b"IDAT", &data)?;
        }
        Ok(())
    }

    fn end(mut self) -> io::Result<()> {
        self.symbol(256);
        self.push(0, (8 - self.count % 8) % 8);
        let sum = (self.adler.1 << 16) | self.adler.0;
        self.data.extend(sum.to_be_bytes());
        let data = std::mem::take(&mut self.data);
        self.chunk(b"IDAT", &data)?;
        self.chunk(b"IEND", &[])?;
        self.output.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use banc_proto::hash::Hash;

    use super::*;

    fn stroke(tool: Tool, color: Ink, points: &[[u16; 2]]) -> Stroke {
        Stroke {
            tool,
            color,
            points: points.to_vec(),
        }
    }

    fn png(strokes: &[Stroke], width: u32, height: u32) -> Vec<u8> {
        let drawing = Drawing {
            strokes: strokes.to_vec(),
        };
        let mut bytes = Vec::new();
        write(&drawing, width, height, &mut bytes).unwrap();
        bytes
    }

    /// The pixels, read by the code of someone else.
    fn read(png: &[u8], width: usize) -> Vec<[u8; 4]> {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let (mut at, mut data) = (8, Vec::new());
        while at < png.len() {
            let size = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            let body = &png[at + 4..at + 8 + size];
            let mut crc = flate2::Crc::new();
            crc.update(body);
            assert_eq!(crc.sum().to_be_bytes(), png[at + 8 + size..at + 12 + size]);
            if &body[..4] == b"IDAT" {
                data.extend(&body[4..]);
            }
            at += size + 12;
        }
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(&data[..])
            .read_to_end(&mut raw)
            .unwrap();
        let mut before = vec![0u8; width * 4];
        let mut pixels = Vec::new();
        for line in raw.chunks(width * 4 + 1) {
            assert_eq!((line[0], line.len()), (2, width * 4 + 1));
            for (above, byte) in before.iter_mut().zip(&line[1..]) {
                *above = above.wrapping_add(*byte);
            }
            pixels.extend(
                before
                    .chunks(4)
                    .map(|one| <[u8; 4]>::try_from(one).unwrap()),
            );
        }
        pixels
    }

    #[test]
    fn a_line_has_its_color_an_edge_and_nothing_around() {
        // 8 pixels thick, along the middle.
        let line = stroke(Tool::Pen, Ink::Red, &[[2_000, 5_000], [8_000, 5_000]]);
        let pixels = read(&png(&[line], 2_000, 200), 2_000);
        let at = |x: usize, y: usize| pixels[y * 2_000 + x];
        assert_eq!(pixels.len(), 2_000 * 200);
        assert_eq!(at(1_000, 100), [255, 59, 48, 255]);
        assert_eq!(at(1_000, 97), [255, 59, 48, 255]);
        let edge = at(1_000, 94);
        assert_eq!((edge[0], edge[3]), (0, 140));
        assert_eq!(at(1_000, 90), [0; 4]);
        // Round ends, and nothing beyond.
        assert_eq!(at(397, 100), [255, 59, 48, 255]);
        assert_eq!(at(390, 100), [0; 4]);
        assert_eq!(at(0, 0), [0; 4]);
    }

    #[test]
    fn each_tool_has_its_shape() {
        let drawn = |tool, points: &[[u16; 2]]| {
            let png = png(&[stroke(tool, Ink::Green, points)], 1_000, 1_000);
            let pixels = read(&png, 1_000);
            move |x: usize, y: usize| pixels[y * 1_000 + x] == [48, 219, 91, 255]
        };
        let rect = drawn(Tool::Rect, &[[2_000, 2_000], [8_000, 6_000]]);
        for (x, y) in [(200, 200), (800, 200), (800, 600), (200, 600), (500, 200)] {
            assert!(rect(x, y), "{x} {y}");
        }
        assert!(!rect(500, 400));
        // To the right: the head opens to the left, up and down.
        let arrow = drawn(Tool::Arrow, &[[1_000, 5_000], [9_000, 5_000]]);
        for (x, y) in [(500, 500), (880, 489), (880, 511)] {
            assert!(arrow(x, y), "{x} {y}");
        }
        assert!(!arrow(850, 489));
        // A point alone is a dot.
        let dot = drawn(Tool::Pen, &[[5_000, 5_000]]);
        assert!(dot(500, 500));
        assert!(!dot(510, 500));
    }

    #[test]
    fn the_last_stroke_is_above() {
        let across = stroke(Tool::Pen, Ink::Red, &[[0, 5_000], [10_000, 5_000]]);
        let down = stroke(Tool::Pen, Ink::White, &[[5_000, 0], [5_000, 10_000]]);
        let pixels = read(&png(&[across, down], 1_000, 1_000), 1_000);
        assert_eq!(pixels[500 * 1_000 + 500], [255; 4]);
        assert_eq!(pixels[500 * 1_000 + 100], [255, 59, 48, 255]);
    }

    #[test]
    fn a_full_page_of_strokes_is_read_back() {
        // Every length of a repetition, and bytes of all kinds.
        let zigzag = (0..200).map(|n| [n * 50, if n % 2 == 0 { n * 7 } else { 10_000 - n * 11 }]);
        let pen = stroke(Tool::Pen, Ink::Yellow, &zigzag.collect::<Vec<_>>());
        let rect = stroke(Tool::Rect, Ink::White, &[[9_999, 0], [3, 10_000]]);
        for (width, height) in [(1, 1), (7, 300), (641, 359), (1_920, 1_080)] {
            let png = png(&[pen.clone(), rect.clone()], width, height);
            let pixels = read(&png, width as usize);
            assert_eq!(pixels.len(), (width * height) as usize);
            // Thinner than a pixel, a stroke is never opaque.
            let opaque = pixels.iter().any(|pixel| pixel[3] == 255);
            assert!(opaque || width < 300, "{width}");
        }
    }

    #[test]
    fn the_same_strokes_give_the_same_file_everywhere() {
        let strokes = [
            stroke(Tool::Arrow, Ink::Red, &[[1_234, 8_765], [7_001, 3_333]]),
            stroke(Tool::Pen, Ink::White, &[[1, 2], [333, 4_444], [9_000, 77]]),
        ];
        let png = png(&strokes, 1_920, 1_080);
        assert!(png.len() < 200_000, "{}", png.len());
        // Another value here breaks the promise: two versions of Banc would
        // publish two files for one drawing.
        assert_eq!(
            Hash::of(&png).to_string(),
            "6fbbb2b6dd1d9880769d293f23b65ca134ee911fa9f5045d62afb30c3427e8ce"
        );
    }

    #[test]
    fn what_is_not_a_drawing_is_refused() {
        let empty = Drawing {
            strokes: Vec::new(),
        };
        assert!(write(&empty, 10, 10, Vec::new()).is_err());
        let one = Drawing {
            strokes: vec![stroke(Tool::Pen, Ink::Red, &[[1, 1]])],
        };
        assert!(write(&one, 0, 10, Vec::new()).is_err());
        assert!(write(&one, 10, MOST_SIDE + 1, Vec::new()).is_err());
    }
}
