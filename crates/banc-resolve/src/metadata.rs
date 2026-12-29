//! What a camera wrote in a clip, in the words of Resolve's metadata.
//!
//! Resolve documents `SetMetadata` but not its names: these are the ones that
//! public scripts read and write, and the check `clip_metadata` of the
//! self-test tells which ones a real Resolve takes. What a conform relies on
//! (reel, timecode, length, frame rate, size) is not here on purpose: Resolve
//! reads it in the file, and a wrong one would move a timeline. Nor is what
//! has a form that nobody published: the date and the good take.

use std::collections::BTreeMap;

use banc_proto::clip::{ClipFacts, Shutter};

/// The fields of a clip, by their name.
pub type Metadata = BTreeMap<String, String>;

/// As a person would type it: 2.8, 35, 23.976.
fn plain(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn shutter(shutter: Shutter) -> Option<String> {
    let angle = shutter.angle.map(|angle| format!("{}°", plain(angle)));
    angle.or_else(|| Some(format!("1/{}", plain(shutter.speed?))))
}

/// Empty when the camera said nothing that Resolve has a field for.
pub fn metadata_of(facts: &ClipFacts) -> Metadata {
    let number = |value: Option<u32>| value.map(|value| value.to_string());
    let aperture = facts.t_stop.map(|stop| format!("T{}", plain(stop)));
    let aperture = aperture.or_else(|| Some(format!("f{}", plain(facts.f_stop?))));
    let fields = [
        ("Camera Manufacturer", facts.make.clone()),
        ("Camera Type", facts.model.clone()),
        ("Scene", facts.scene.clone()),
        ("Take", facts.take.clone()),
        (
            "Camera FPS",
            facts.sensor_rate.map(|rate| plain(rate.fps())),
        ),
        ("ISO", number(facts.iso)),
        ("White Point (Kelvin)", number(facts.white_balance)),
        ("White Balance Tint", facts.tint.map(plain)),
        ("Shutter", facts.shutter.and_then(shutter)),
        ("Camera Aperture", aperture),
        ("Focal Point (mm)", facts.focal_length.map(plain)),
        ("Lens Type", facts.lens.clone()),
        (
            "ND Filter",
            facts.nd.map(|nd| format!("{} stops", plain(nd))),
        ),
        ("Gamma Notes", facts.gamma.clone()),
        ("Color Space Notes", facts.gamut.clone()),
        ("LUT Used", facts.lut.clone()),
    ];
    let known = fields.into_iter().filter_map(|(name, value)| {
        let value = value.filter(|value| !value.is_empty())?;
        Some((name.to_owned(), value))
    });
    known.collect()
}

#[cfg(test)]
mod tests {
    use banc_proto::clip::Rate;

    use super::*;

    fn full() -> ClipFacts {
        let text = |text: &str| Some(text.to_owned());
        ClipFacts {
            make: text("Maker"),
            model: text("Model"),
            scene: text("12A"),
            take: text("3"),
            sensor_rate: Rate::of(119.88),
            iso: Some(800),
            white_balance: Some(5600),
            tint: Some(-2.5),
            shutter: Some(Shutter::time(0.02)),
            f_stop: Some(2.8),
            focal_length: Some(35.0),
            lens: text("35mm"),
            nd: Some(2.0),
            gamma: text("Log"),
            gamut: text("Wide"),
            lut: text("Look"),
            ..ClipFacts::default()
        }
    }

    #[test]
    fn the_facts_are_in_the_words_of_a_person() {
        let found = metadata_of(&full());
        for (name, value) in [
            ("Camera FPS", "119.88"),
            ("ISO", "800"),
            ("White Balance Tint", "-2.5"),
            ("Shutter", "1/50"),
            ("Camera Aperture", "f2.8"),
            ("Focal Point (mm)", "35"),
            ("ND Filter", "2 stops"),
        ] {
            assert_eq!(found[name], value, "{name}");
        }
        let other = ClipFacts {
            shutter: Some(Shutter::angle(172.8)),
            t_stop: Some(2.0),
            ..full()
        };
        let found = metadata_of(&other);
        assert_eq!(found["Shutter"], "172.8°");
        assert_eq!(found["Camera Aperture"], "T2");
    }

    #[test]
    fn what_a_conform_relies_on_is_left_to_resolve() {
        let facts = ClipFacts {
            reel: Some("A001".to_owned()),
            timecode: Some("10:00:00:00".to_owned()),
            frames: Some(100),
            rate: Rate::of(25.0),
            width: Some(3840),
            recorded: Some("2026-08-15".to_owned()),
            good_take: Some(true),
            ..ClipFacts::default()
        };
        assert_eq!(metadata_of(&facts), Metadata::new());
    }

    #[test]
    fn the_self_test_tries_every_name() {
        let script = include_str!("../../../resolve-scripts/bridge_check.py");
        for name in metadata_of(&full()).keys() {
            assert!(script.contains(&format!("    \"{name}\": ")), "{name}");
        }
    }
}
