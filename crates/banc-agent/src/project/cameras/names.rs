//! The names that cameras give, written as patterns: literal text, and fields
//! such as `{reel:3}`. The case does not count.

use serde::Deserialize;

/// What the name of a clip says.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Named {
    /// `A`, in capitals.
    pub camera: Option<String>,
    pub reel: Option<u16>,
    pub clip: Option<u32>,
    pub date: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: Option<u16>,
    pub month: u16,
    pub day: u16,
    /// On the clock of the camera.
    pub hour: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    /// Letters. The last one of several may be `_`.
    Camera,
    Reel,
    Clip,
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
    /// Letters and digits that say nothing here.
    Any,
}

#[derive(Debug)]
enum Piece {
    Text(String),
    /// This many characters, or more of them.
    Field(Field, usize, bool),
    /// `*`: anything, but not the end of a number that started before.
    Rest,
    /// `{any:*}`: anything, as short as possible.
    Skip,
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct Pattern(Vec<Piece>);

impl TryFrom<String> for Pattern {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let wrong = || format!("not a pattern: {text}");
        let mut pieces = Vec::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('*') {
                if !after.is_empty() {
                    return Err(wrong());
                }
                pieces.push(Piece::Rest);
                break;
            }
            let Some(field) = rest.strip_prefix('{') else {
                let end = rest.find(['{', '*']).unwrap_or(rest.len());
                pieces.push(Piece::Text(rest[..end].to_uppercase()));
                rest = &rest[end..];
                continue;
            };
            let (field, after) = field.split_once('}').ok_or_else(wrong)?;
            let (name, size) = field.split_once(':').ok_or_else(wrong)?;
            rest = after;
            if (name, size) == ("any", "*") {
                pieces.push(Piece::Skip);
                continue;
            }
            let field = match name {
                "camera" => Field::Camera,
                "reel" => Field::Reel,
                "clip" => Field::Clip,
                "year" => Field::Year,
                "month" => Field::Month,
                "day" => Field::Day,
                "hour" => Field::Hour,
                "minute" => Field::Minute,
                "second" => Field::Second,
                "any" => Field::Any,
                _ => return Err(wrong()),
            };
            let (size, more) = size.strip_suffix('+').map_or((size, false), |s| (s, true));
            let size = size.parse().ok().filter(|size| (1..=9).contains(size));
            pieces.push(Piece::Field(field, size.ok_or_else(wrong)?, more));
        }
        Ok(Self(pieces))
    }
}

impl Pattern {
    /// `None` if the whole name is not of this form.
    pub fn read(&self, name: &str) -> Option<Named> {
        if !name.is_ascii() {
            return None;
        }
        let name = name.to_ascii_uppercase();
        let mut found = Found::default();
        found.read(&self.0, &name, false).then_some(())?;
        found.named()
    }
}

#[derive(Debug, Default, Clone)]
struct Found {
    camera: Option<String>,
    numbers: [Option<u32>; 8],
}

const NUMBERS: [Field; 8] = [
    Field::Reel,
    Field::Clip,
    Field::Year,
    Field::Month,
    Field::Day,
    Field::Hour,
    Field::Minute,
    Field::Second,
];

impl Found {
    /// `after_number`: the last field read was one.
    fn read(&mut self, pieces: &[Piece], name: &str, after_number: bool) -> bool {
        let Some((piece, next)) = pieces.split_first() else {
            return name.is_empty();
        };
        match piece {
            Piece::Rest => {
                !(after_number && name.bytes().next().is_some_and(|b| b.is_ascii_digit()))
            }
            Piece::Text(text) => name
                .strip_prefix(text.as_str())
                .is_some_and(|rest| self.read(next, rest, false)),
            Piece::Skip => (1..=name.len()).any(|end| {
                let mut found = self.clone();
                let reads = found.read(next, &name[end..], false);
                if reads {
                    *self = found;
                }
                reads
            }),
            Piece::Field(field, size, more) => {
                let fits = |byte: u8| match field {
                    Field::Camera => byte.is_ascii_alphabetic(),
                    Field::Any => byte.is_ascii_alphanumeric(),
                    _ => byte.is_ascii_digit(),
                };
                let mut end = name.bytes().take_while(|byte| fits(*byte)).count();
                // `A_`: one camera among more than 26.
                if *field == Field::Camera && end == 1 && name.as_bytes().get(1) == Some(&b'_') {
                    end += usize::from(*size == 2);
                }
                if end < *size {
                    return false;
                }
                if !more {
                    end = *size;
                }
                let (value, rest) = name.split_at(end);
                if *field == Field::Camera {
                    self.camera = Some(value.trim_end_matches('_').to_owned());
                } else if let Some(at) = NUMBERS.iter().position(|one| one == field) {
                    self.numbers[at] = value.parse().ok();
                }
                let is_number = !matches!(field, Field::Camera | Field::Any);
                self.read(next, rest, is_number)
            }
        }
    }

    /// `None` for a date that does not exist: the name means something else.
    fn named(self) -> Option<Named> {
        let [reel, clip, year, month, day, hour, minute, second] = self.numbers;
        let small = |number: Option<u32>| number.map(|number| number as u16);
        let date = match (month, day) {
            (Some(month), Some(day)) => {
                let fits = (1..=12).contains(&month)
                    && (1..=31).contains(&day)
                    && hour.is_none_or(|hour| hour < 24)
                    && minute.is_none_or(|minute| minute < 60)
                    && second.is_none_or(|second| second < 60);
                if !fits {
                    return None;
                }
                Some(Date {
                    year: small(year.map(|year| if year < 100 { 2000 + year } else { year })),
                    month: month as u16,
                    day: day as u16,
                    hour: small(hour),
                })
            }
            _ => None,
        };
        Some(Named {
            camera: self.camera,
            reel: small(reel),
            clip,
            date,
        })
    }
}
