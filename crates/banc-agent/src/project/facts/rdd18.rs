//! What the camera and the lens did at one image: the acquisition metadata of
//! SMPTE RDD 18, which Sony puts in its MP4 and its MXF.
//!
//! The numbers of the items come from the public document, as telemetry-parser
//! reads them on real clips (`src/sony/rtmd_tags.rs`).

use banc_proto::clip::{ClipFacts, Rate, Shutter};

use super::source::{number, u16_at, u32_at};

/// A decimal of 4 bits of exponent and 12 of value.
fn decimal(data: &[u8]) -> Option<f64> {
    let raw = u16_at(data, 0)?;
    let exponent = i32::from((raw as i16) >> 12);
    Some(f64::from(raw & 0xfff) * 10_f64.powi(exponent))
}

fn stop(data: &[u8]) -> Option<f64> {
    let raw = f64::from(u16_at(data, 0)?);
    Some(2_f64.powf(8.0 * (1.0 - raw / 65_536.0)))
}

fn ratio(data: &[u8]) -> Option<(u64, u64)> {
    let two = (number::<4>(data, 0)?, number::<4>(data, 4)?);
    (two.0 > 0 && two.1 > 0).then_some(two)
}

fn gamma(label: &[u8]) -> Option<&'static str> {
    Some(match u32_at(label, 12)? {
        0x0102_0000 => "BT.709",
        0x010b_0000 | 0x0101_0608 => "HLG",
        0x0101_0501 => "S-Log",
        0x0101_0508 => "S-Log2",
        0x0101_0604 | 0x0101_0605 => "S-Log3",
        0x0101_0705 => "S-Cinetone",
        _ => return None,
    })
}

fn gamut(label: &[u8]) -> Option<&'static str> {
    Some(match (u32_at(label, 8)?, u32_at(label, 12)?) {
        (0x0401_0101, 0x0303_0000) => "BT.709",
        (0x0401_0101, 0x0304_0000) => "BT.2020",
        (0x0e06_0401, 0x0103_0103) => "S-Gamut",
        (0x0e06_0401, 0x0103_0104) => "S-Gamut3",
        (0x0e06_0401, 0x0103_0105) => "S-Gamut3.Cine",
        _ => return None,
    })
}

pub(super) fn read(data: &[u8]) -> ClipFacts {
    let mut facts = ClipFacts::default();
    // Several items give the sensitivity: the first of this order counts.
    let mut iso = [None; 5];
    let (mut angle, mut speed) = (None, None);
    let (mut at, mut set) = (0, 0);
    while let Some(tag) = u16_at(data, at) {
        // The label of a set, then its length.
        if tag == 0x060e {
            at += 16;
            continue;
        }
        let Some(len) = u16_at(data, at + 2).map(usize::from) else {
            break;
        };
        at += 4;
        // A length on three bytes: the items of the set follow.
        if tag == 0x8300 {
            set = at + len;
            continue;
        }
        // What is left of a set is filled with zeros.
        if tag == 0 {
            if set < at {
                break;
            }
            (at, set) = (set, 0);
            continue;
        }
        let Some(value) = data.get(at..at + len) else {
            break;
        };
        at += len;
        match tag {
            0x8000 => facts.f_stop = stop(value),
            0x8008 => facts.t_stop = stop(value),
            0x8005 => facts.focal_length = decimal(value).map(|meters| meters * 1000.0),
            0x8103 => {
                // The filter lets 1/n of the light through.
                let part = u16_at(value, 0).filter(|n| *n > 0);
                facts.nd = part.map(|n| f64::from(n).log2());
            }
            0x8106 => facts.sensor_rate = ratio(value).and_then(|(num, den)| Rate::new(num, den)),
            0x8108 => angle = u32_at(value, 0).map(|n| f64::from(n) / 60.0),
            0x8109 => speed = ratio(value).map(|(num, den)| den as f64 / num as f64),
            0x810e => facts.white_balance = u16_at(value, 0).map(u32::from),
            0x810b => iso[0] = u16_at(value, 0).map(u32::from),
            0xe301 => iso[1] = u32_at(value, 0),
            0x8119 => iso[2] = u32_at(value, 0),
            0x811e => iso[3] = u32_at(value, 0),
            0x8115 => iso[4] = u16_at(value, 0).map(u32::from),
            0x3210 => facts.gamma = gamma(value).map(str::to_owned),
            0x3219 => facts.gamut = gamut(value).map(str::to_owned),
            _ => {}
        }
    }
    facts.iso = iso.into_iter().flatten().find(|iso| *iso > 0);
    if angle.is_some() || speed.is_some() {
        facts.shutter = Some(Shutter { angle, speed });
    }
    facts
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A set of the camera, as Sony writes it.
    pub fn sample() -> Vec<u8> {
        let mut items = Vec::new();
        let mut item = |tag: u16, value: &[u8]| {
            items.extend(tag.to_be_bytes());
            items.extend((value.len() as u16).to_be_bytes());
            items.extend(value);
        };
        item(0x8000, &0xd000_u16.to_be_bytes());
        item(0x8005, &0xd032_u16.to_be_bytes());
        item(0x8103, &8_u16.to_be_bytes());
        item(0x8109, &[0, 0, 0, 1, 0, 0, 0, 50]);
        item(0x810b, &800_u16.to_be_bytes());
        item(0x810e, &5600_u16.to_be_bytes());
        item(0x8115, &400_u16.to_be_bytes());
        item(
            0x3210,
            b"\x06\x0e\x2b\x34\x04\x01\x01\x0d\x0e\x06\x04\x01\x01\x01\x06\x04",
        );
        let mut set =
            b"\x06\x0e\x2b\x34\x02\x53\x01\x01\x0c\x02\x01\x01\x02\x01\0\0\x83\0".to_vec();
        set.extend((items.len() as u16).to_be_bytes());
        set.extend(items);
        set.extend([0; 40]);
        set
    }

    #[test]
    fn a_set_is_read() {
        let facts = read(&sample()).checked();
        assert_eq!(
            facts,
            ClipFacts {
                f_stop: Some(2.83),
                focal_length: Some(50.0),
                nd: Some(3.0),
                shutter: Some(Shutter::time(0.02)),
                iso: Some(800),
                white_balance: Some(5600),
                gamma: Some("S-Log3".to_owned()),
                ..ClipFacts::default()
            }
        );
    }
}
