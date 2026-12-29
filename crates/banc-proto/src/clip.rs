//! What a camera wrote in a clip: read on the workstation that has the rush,
//! kept by the server for the whole team, shown, searched and given to
//! Resolve.
//!
//! Every fact may be missing, and a missing one is never guessed. The place
//! of the shoot and the serial numbers have no field here, on purpose.
//! Fields are only ever added: the type of one that exists never changes, so
//! that two versions of Banc can talk to each other.

use serde::{Deserialize, Serialize};

use crate::hash::Hash;

/// The version of the readers. One more each time they learn to read
/// something: the clips are then read again, where they are.
pub const READER: u32 = 1;
/// Longest text of a fact, in characters.
pub const MAX_TEXT: usize = 80;

/// A number of images per second, as a fraction: 24000/1001 has no exact
/// decimal form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub num: u32,
    pub den: u32,
}

impl Rate {
    /// The same fraction, as short as it gets. `None` for what no camera
    /// films at.
    pub fn new(num: u64, den: u64) -> Option<Self> {
        let (mut a, mut b) = (num, den);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        let rate = Self {
            num: u32::try_from(num.checked_div(a)?).ok()?,
            den: u32::try_from(den / a).ok()?,
        };
        rate.is_valid().then_some(rate)
    }

    /// From a decimal number: 23.976 is 24000/1001.
    pub fn of(fps: f64) -> Option<Self> {
        if !(0.1..=100_000.0).contains(&fps) {
            return None;
        }
        let whole = fps.round();
        if (fps - whole).abs() < 0.0005 {
            return Self::new(whole as u64, 1);
        }
        let ntsc = (fps * 1.001).round();
        if (fps - ntsc / 1.001).abs() < 0.005 {
            return Self::new(ntsc as u64 * 1000, 1001);
        }
        Self::new((fps * 1000.0).round() as u64, 1000)
    }

    pub fn fps(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// How the timecode counts: 30 for 29.97.
    pub fn base(self) -> u32 {
        self.num.div_ceil(self.den.max(1))
    }

    fn is_valid(self) -> bool {
        self.den > 0 && (0.1..=100_000.0).contains(&self.fps())
    }
}

/// How long an image was exposed: an angle or a time, as the camera said it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shutter {
    /// In degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    /// The `n` of 1/n second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
}

impl Shutter {
    pub fn angle(degrees: f64) -> Self {
        Self {
            angle: Some(degrees),
            speed: None,
        }
    }

    /// Of a time in seconds.
    pub fn time(seconds: f64) -> Self {
        Self {
            angle: None,
            speed: Some(1.0 / seconds),
        }
    }
}

/// The settings are those of the first image.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipFacts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub make: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reel: Option<String>,
    /// The name that the camera gave to the clip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take: Option<String>,
    /// Marked as good on the camera. Not marked is not bad.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub good_take: Option<bool>,
    /// By the clock of the camera: `2026-08-15` or `2026-08-15T10:12:00`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<String>,
    /// Of the first image: `10:00:00:00`, with `;` before the frames when it
    /// drops some.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timecode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<u64>,
    /// At which the clip plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate: Option<Rate>,
    /// At which it was filmed, for a slow motion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor_rate: Option<Rate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iso: Option<u32>,
    /// In kelvins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub white_balance: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shutter: Option<Shutter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub f_stop: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t_stop: Option<f64>,
    /// In millimeters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focal_length: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
    /// In stops. Zero is a clear filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gamma: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gamut: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lut: Option<String>,
}

/// Every field, for what is done to each of them.
macro_rules! each {
    ($what:ident) => {
        $what!(
            make,
            model,
            reel,
            clip,
            scene,
            take,
            good_take,
            recorded,
            timecode,
            frames,
            rate,
            sensor_rate,
            width,
            height,
            codec,
            iso,
            white_balance,
            tint,
            shutter,
            f_stop,
            t_stop,
            focal_length,
            lens,
            nd,
            gamma,
            gamut,
            lut
        )
    };
}

/// A text as it is shown: one line, trimmed, not longer than [`MAX_TEXT`].
/// `None` when nothing is left.
pub fn text(raw: &str) -> Option<String> {
    let line: String = raw
        .trim_matches(|c: char| c.is_whitespace() || c == '\0')
        .chars()
        .filter(|c| !hidden(*c))
        .take(MAX_TEXT)
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// What would hide or turn over the text around it.
pub(crate) fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fffd}')
}

/// Numbers of two digits between these separators.
fn is_pairs(text: &str, separators: &[&[u8]]) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == separators.len() * 3 + 2
        && bytes.iter().enumerate().all(|(at, byte)| match at % 3 {
            2 => separators[at / 3].contains(byte),
            _ => byte.is_ascii_digit(),
        })
}

pub fn valid_timecode(text: &str) -> bool {
    // Three digits of frames above 100 images per second.
    let short = match text.len() {
        12 if text.is_ascii() && text.as_bytes()[11].is_ascii_digit() => &text[..11],
        _ => text,
    };
    is_pairs(short, &[b":", b":", b":;"])
}

/// `2026-08-15` or `2026-08-15T10:12:00`.
pub fn valid_date(text: &str) -> bool {
    let (day, time) = match text.split_once('T') {
        Some((day, time)) => (day, Some(time)),
        None => (text, None),
    };
    let year = day.get(..2).is_some_and(|c| c == "19" || c == "20");
    year && is_pairs(&day[2..], &[b"-", b"-"])
        && &day[5..7] >= "01"
        && &day[5..7] <= "12"
        && &day[8..] >= "01"
        && &day[8..] <= "31"
        && time.is_none_or(|time| {
            is_pairs(time, &[b":", b":"]) && &time[..2] < "24" && &time[3..5] < "60"
        })
}

/// The timecode of an image. `None` for numbers that make none.
pub fn timecode(frame: u64, base: u32, drops: bool) -> Option<String> {
    let base = u64::from(base);
    if !(1..=1000).contains(&base) {
        return None;
    }
    let mut frame = frame;
    let drops = drops && base % 30 == 0;
    if drops {
        // Two numbers in 30 are skipped each minute, but every tenth.
        let skipped = base / 15;
        let minute = base * 60 - skipped;
        let ten = minute * 10 + skipped;
        let (tens, rest) = (frame / ten, frame % ten);
        frame = frame.checked_add(skipped * 9 * tens)?;
        if rest >= skipped {
            frame = frame.checked_add(skipped * ((rest - skipped) / minute))?;
        }
    }
    let seconds = frame / base;
    Some(format!(
        "{:02}:{:02}:{:02}{}{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        if drops { ';' } else { ':' },
        frame % base,
    ))
}

impl ClipFacts {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Takes what is missing here from another source.
    pub fn fill(&mut self, other: Self) {
        macro_rules! fill {
            ($($field:ident),*) => { $( if self.$field.is_none() { self.$field = other.$field; } )* };
        }
        each!(fill);
    }

    /// The facts that make sense, and those only. What reads a file, and what
    /// receives facts from a machine, both go through this.
    #[must_use]
    pub fn checked(mut self) -> Self {
        for one in [
            &mut self.make,
            &mut self.model,
            &mut self.reel,
            &mut self.clip,
            &mut self.scene,
            &mut self.take,
            &mut self.codec,
            &mut self.lens,
            &mut self.gamma,
            &mut self.gamut,
            &mut self.lut,
        ] {
            *one = one.as_deref().and_then(text);
        }
        self.recorded = self.recorded.filter(|date| valid_date(date));
        self.timecode = self.timecode.filter(|code| valid_timecode(code));
        self.rate = self.rate.filter(|rate| rate.is_valid());
        self.sensor_rate = self.sensor_rate.filter(|rate| rate.is_valid());
        // Longer than a year at 1000 images per second.
        self.frames = self.frames.filter(|n| (1..1 << 35).contains(n));
        let side = |n: &u32| (16..=65_536).contains(n);
        if !(self.width.as_ref().is_some_and(side) && self.height.as_ref().is_some_and(side)) {
            (self.width, self.height) = (None, None);
        }
        self.iso = self.iso.filter(|n| (1..=10_000_000).contains(n));
        self.white_balance = self.white_balance.filter(|n| (500..=50_000).contains(n));
        let number = |value: Option<f64>, from: f64, to: f64| {
            value
                .filter(|n| (from..=to).contains(n))
                .map(|n| (n * 100.0).round() / 100.0 + 0.0)
        };
        self.tint = number(self.tint, -1000.0, 1000.0);
        self.f_stop = number(self.f_stop, 0.5, 128.0);
        self.t_stop = number(self.t_stop, 0.5, 128.0);
        self.focal_length = number(self.focal_length, 0.5, 5000.0);
        self.nd = number(self.nd, 0.0, 20.0);
        self.shutter = self.shutter.and_then(|shutter| {
            let shutter = Shutter {
                angle: number(shutter.angle, 0.1, 360.0),
                speed: number(shutter.speed, 0.01, 1_000_000.0),
            };
            (shutter.angle.is_some() || shutter.speed.is_some()).then_some(shutter)
        });
        self
    }
}

/// The facts of a content. They may be empty: it was read, and says nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadClip {
    pub hash: Hash,
    /// [`READER`] of the Banc that read it, or of the server if it is older:
    /// what the server does not know is lost on the way.
    pub reader: u32,
    pub facts: ClipFacts,
    /// The cursor of the next page. Nothing when a workstation sends it.
    #[serde(default)]
    pub position: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_as_short_as_it_gets() {
        let rate = |num, den| Some(Rate { num, den });
        assert_eq!(Rate::new(600_600, 25_025), rate(24, 1));
        assert_eq!(Rate::of(23.976), rate(24_000, 1001));
        assert_eq!(Rate::of(59.94), rate(60_000, 1001));
        assert_eq!(Rate::of(25.0), rate(25, 1));
        assert_eq!(Rate::of(12.5), rate(25, 2));
        for (num, den) in [(0, 1), (1, 0), (0, 0), (u64::MAX, 1), (1, u64::MAX)] {
            assert_eq!(Rate::new(num, den), None);
        }
        assert_eq!(Rate::of(f64::NAN), None);
        assert_eq!(rate(30_000, 1001).map(Rate::base), Some(30));
        // From another machine.
        assert_eq!(Rate { num: 1, den: 0 }.base(), 1);
    }

    #[test]
    fn a_timecode_counts_like_the_camera() {
        let code = |frame, base, drops| timecode(frame, base, drops).unwrap();
        assert_eq!(code(900_000, 25, false), "10:00:00:00");
        assert_eq!(code(1799, 30, true), "00:00:59;29");
        assert_eq!(code(1800, 30, true), "00:01:00;02");
        assert_eq!(code(17_982, 30, true), "00:10:00;00");
        assert_eq!(code(3600, 60, true), "00:01:00;04");
        assert_eq!(code(119, 120, false), "00:00:00:119");
        assert_eq!(timecode(1, 0, false), None);
        assert_eq!(timecode(u64::MAX, 30, true), None);
        for frame in [0, 1799, 17_982, 119] {
            assert!(valid_timecode(&code(frame, 120, false)));
        }
        for wrong in ["", "10:00:00", "10:00:00:0a", "10;00:00:00", "é0:00:00:000"] {
            assert!(!valid_timecode(wrong), "{wrong}");
        }
    }

    #[test]
    fn dates_are_dates() {
        for good in ["2026-08-15", "2026-08-15T10:12:00"] {
            assert!(valid_date(good), "{good}");
        }
        for wrong in [
            "",
            "2",
            "2026",
            "2026-13-01",
            "2026-08-32",
            "2026-08-15T",
            "0000-01-01",
            "2026-08-15T25:00:00",
            "2026-08-15T10:12:00+02:00",
            "20é6-08-15",
        ] {
            assert!(!valid_date(wrong), "{wrong}");
        }
    }

    #[test]
    fn only_what_makes_sense_is_kept() {
        let facts = ClipFacts {
            model: Some("\0 Cam\u{202e}era\n ".to_owned()),
            lens: Some("x".repeat(500)),
            reel: Some("\u{200b}\0".to_owned()),
            recorded: Some("yesterday".to_owned()),
            timecode: Some("99".to_owned()),
            width: Some(3840),
            height: Some(0),
            iso: Some(0),
            rate: Some(Rate { num: 25, den: 0 }),
            tint: Some(f64::INFINITY),
            f_stop: Some(2.7999),
            shutter: Some(Shutter::time(0.0)),
            ..ClipFacts::default()
        }
        .checked();
        assert_eq!(
            facts,
            ClipFacts {
                model: Some("Camera".to_owned()),
                lens: Some("x".repeat(MAX_TEXT)),
                f_stop: Some(2.8),
                ..ClipFacts::default()
            }
        );
        assert_eq!(facts.clone().checked(), facts);
    }

    #[test]
    fn facts_of_a_newer_version_are_read() {
        let json =
            r#"{"iso":800,"phase_of_the_moon":{"full":true},"shutter":{"angle":180,"new":1}}"#;
        let facts: ClipFacts = serde_json::from_str(json).unwrap();
        assert_eq!(facts.iso, Some(800));
        assert_eq!(facts.shutter, Some(Shutter::angle(180.0)));
        let empty = serde_json::to_string(&ClipFacts::default()).unwrap();
        assert_eq!(empty, "{}");
    }

    #[test]
    fn a_second_source_only_fills_the_holes() {
        let mut facts = ClipFacts {
            iso: Some(800),
            ..ClipFacts::default()
        };
        facts.fill(ClipFacts {
            iso: Some(100),
            scene: Some("12".to_owned()),
            ..ClipFacts::default()
        });
        assert_eq!((facts.iso, facts.scene.as_deref()), (Some(800), Some("12")));
    }
}
