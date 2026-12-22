//! Project templates: what the admin chooses for new projects.
//!
//! They come from the server without a signature, so they are data and
//! nothing else: a closed list of settings, each with a closed list of
//! values or a range. Both sides check [`Template::is_valid`]. No name of a
//! Resolve setting and no free text ever travels here.

use serde::{Deserialize, Serialize};

/// Longest name of a template, in characters.
pub const MAX_TEMPLATE_NAME: usize = 64;
/// Templates of a team: the whole list fits in one control frame.
pub const MAX_TEMPLATES: usize = 50;
/// Smallest and largest side of the picture, in pixels.
const SIDES: std::ops::RangeInclusive<u32> = 240..=16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameRate {
    #[serde(rename = "23.976")]
    F23976,
    #[serde(rename = "24")]
    F24,
    #[serde(rename = "25")]
    F25,
    #[serde(rename = "29.97")]
    F2997,
    #[serde(rename = "30")]
    F30,
    #[serde(rename = "50")]
    F50,
    #[serde(rename = "59.94")]
    F5994,
    #[serde(rename = "60")]
    F60,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorManagement {
    /// Resolve's own default.
    DavinciYrgb,
    DavinciYrgbColorManaged,
    AcesCct,
}

/// For the generation of proxies. Every system must read and write it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyFormat {
    #[default]
    DnxhrLb,
    DnxhrSq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub color: ColorManagement,
    #[serde(default)]
    pub proxy: ProxyFormat,
}

impl Template {
    /// Resolve only takes even sizes.
    pub fn is_valid(&self) -> bool {
        [self.width, self.height]
            .iter()
            .all(|side| SIDES.contains(side) && side % 2 == 0)
    }
}

/// A template of the team, as the admin named it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedTemplate {
    pub id: i64,
    pub name: String,
    #[serde(flatten)]
    pub template: Template,
}

/// Whether this can be the name of a template.
pub fn valid_template_name(name: &str) -> bool {
    (1..=MAX_TEMPLATE_NAME).contains(&name.chars().count())
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: &str = r#"{"width":1920,"height":1080,"frame_rate":"25","color":"davinci_yrgb"}"#;

    #[test]
    fn sizes() {
        let hd: Template = serde_json::from_str(HD).unwrap();
        assert!(hd.is_valid());
        assert_eq!(hd.proxy, ProxyFormat::DnxhrLb, "the plan's default");
        for (width, height) in [(0, 1080), (1920, 0), (1921, 1080), (1920, 100_000)] {
            let template = Template {
                width,
                height,
                ..hd
            };
            assert!(!template.is_valid(), "{template:?}");
        }
    }

    #[test]
    fn only_known_values_are_read() {
        for (from, to) in [
            ("\"25\"", "\"26\""),
            ("\"25\"", "25"),
            ("davinci_yrgb", "custom"),
            ("1920", "-1920"),
            ("1920", "\"$(reboot)\""),
        ] {
            let json = HD.replace(from, to);
            assert_ne!(json, HD);
            assert!(serde_json::from_str::<Template>(&json).is_err(), "{json}");
        }
    }

    #[test]
    fn names() {
        assert!(valid_template_name("Fiction 4K, 25 i/s"));
        let long = "é".repeat(MAX_TEMPLATE_NAME + 1);
        for name in ["", " a", "a\nb", &long] {
            assert!(!valid_template_name(name), "{name:?}");
        }
    }
}
