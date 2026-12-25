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
    #[serde(rename = "47.952")]
    F47952,
    #[serde(rename = "48")]
    F48,
    #[serde(rename = "50")]
    F50,
    #[serde(rename = "59.94")]
    F5994,
    #[serde(rename = "60")]
    F60,
    #[serde(rename = "100")]
    F100,
    #[serde(rename = "119.88")]
    F11988,
    #[serde(rename = "120")]
    F120,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorManagement {
    /// Resolve's own default.
    DavinciYrgb,
    DavinciYrgbColorManaged,
    AcesCct,
    AcesCc,
}

/// A color space with its gamma. Which ones a setting takes is said by
/// [`Color::is_valid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Space {
    #[serde(rename = "rec709_gamma24")]
    Rec709Gamma24,
    #[serde(rename = "rec709_gamma22")]
    Rec709Gamma22,
    /// What QuickTime shows on a Mac.
    #[serde(rename = "rec709_a")]
    Rec709A,
    #[serde(rename = "srgb")]
    Srgb,
    #[serde(rename = "p3_d65")]
    P3D65,
    #[serde(rename = "rec2100_pq")]
    Rec2100Pq,
    #[serde(rename = "rec2100_hlg")]
    Rec2100Hlg,
    /// DaVinci Wide Gamut Intermediate, to work in and never to deliver.
    DavinciWideGamut,
    #[serde(rename = "arri_logc3")]
    ArriLogC3,
    #[serde(rename = "arri_logc4")]
    ArriLogC4,
    #[serde(rename = "sony_slog3")]
    SonySlog3,
    #[serde(rename = "sony_slog3_cine")]
    SonySlog3Cine,
    #[serde(rename = "canon_log2")]
    CanonLog2,
    #[serde(rename = "canon_log3")]
    CanonLog3,
    PanasonicVlog,
    DjiDlog,
}

impl Space {
    fn is_of_a_camera(self) -> bool {
        use Space::{
            ArriLogC3, ArriLogC4, CanonLog2, CanonLog3, DjiDlog, PanasonicVlog, SonySlog3,
            SonySlog3Cine,
        };
        matches!(
            self,
            ArriLogC3
                | ArriLogC4
                | SonySlog3
                | SonySlog3Cine
                | CanonLog2
                | CanonLog3
                | PanasonicVlog
                | DjiDlog
        )
    }
}

/// How a picture with more light than the output is brought into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneMapping {
    None,
    Simple,
    Luminance,
    Davinci,
    Saturation,
}

/// What a project in ACES gives to the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcesOutput {
    #[serde(rename = "rec709")]
    Rec709,
    #[serde(rename = "p3_d65")]
    P3D65,
    #[serde(rename = "rec2100_pq")]
    Rec2100Pq,
}

/// The rest of the color management. What is `None` stays as Resolve has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    /// Of the clips that say nothing of their own space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Space>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<Space>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Space>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_mapping: Option<ToneMapping>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aces_output: Option<AcesOutput>,
}

impl Color {
    /// Whether these are settings that this color management has, with values
    /// that they take.
    fn is_valid(&self, management: ColorManagement) -> bool {
        let managed = management == ColorManagement::DavinciYrgbColorManaged;
        let aces = matches!(
            management,
            ColorManagement::AcesCct | ColorManagement::AcesCc
        );
        let no_camera = |space: Option<Space>| !space.is_some_and(Space::is_of_a_camera);
        (managed || (self.input.is_none() && self.tone_mapping.is_none()))
            && (!aces || (self.timeline.is_none() && self.output.is_none()))
            && (aces || self.aces_output.is_none())
            && no_camera(self.timeline)
            && no_camera(self.output)
            && self.output != Some(Space::DavinciWideGamut)
    }
}

/// What becomes of a clip that has not the shape of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scaling {
    /// The whole picture, with black bars.
    Fit,
    /// The whole timeline, with the sides of the picture cut.
    Fill,
    Stretch,
    /// Its own size, in the center.
    Center,
}

/// For the generation of proxies, always in `.mov`. Every system reads them.
/// Old versions of Resolve do not write ProRes on Windows and Linux.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyFormat {
    #[default]
    DnxhrLb,
    DnxhrSq,
    DnxhrHq,
    DnxhrHqx,
    ProresProxy,
    ProresLt,
    #[serde(rename = "prores_422")]
    Prores422,
    ProresHq,
    #[serde(rename = "h264")]
    H264,
    #[serde(rename = "h265")]
    H265,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub color: ColorManagement,
    #[serde(default)]
    pub proxy: ProxyFormat,
    #[serde(default)]
    pub details: Color,
    /// `None`: as Resolve has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scaling: Option<Scaling>,
}

impl Template {
    /// Resolve only takes even sizes.
    pub fn is_valid(&self) -> bool {
        let sides = [self.width, self.height];
        sides
            .iter()
            .all(|side| SIDES.contains(side) && side % 2 == 0)
            && self.details.is_valid(self.color)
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
    fn a_setting_goes_with_its_color_management() {
        let hd: Template = serde_json::from_str(HD).unwrap();
        assert_eq!(hd.details, Color::default(), "a template of before");
        for (management, details, valid) in [
            ("davinci_yrgb", r#"{"timeline":"rec709_gamma24"}"#, true),
            ("davinci_yrgb", r#"{"input":"sony_slog3"}"#, false),
            ("davinci_yrgb", r#"{"tone_mapping":"none"}"#, false),
            ("davinci_yrgb", r#"{"aces_output":"rec709"}"#, false),
            (
                "davinci_yrgb_color_managed",
                r#"{"input":"sony_slog3","timeline":"davinci_wide_gamut","output":"rec2100_pq","tone_mapping":"davinci"}"#,
                true,
            ),
            (
                "davinci_yrgb_color_managed",
                r#"{"output":"davinci_wide_gamut"}"#,
                false,
            ),
            (
                "davinci_yrgb_color_managed",
                r#"{"output":"arri_logc4"}"#,
                false,
            ),
            (
                "davinci_yrgb_color_managed",
                r#"{"timeline":"dji_dlog"}"#,
                false,
            ),
            ("aces_cct", r#"{"aces_output":"p3_d65"}"#, true),
            ("aces_cc", r#"{"output":"p3_d65"}"#, false),
        ] {
            let json = HD
                .replace("davinci_yrgb", management)
                .replace('}', &format!(r#","details":{details}}}"#));
            let template: Template = serde_json::from_str(&json).unwrap();
            assert_eq!(template.is_valid(), valid, "{json}");
            let again = serde_json::to_string(&template).unwrap();
            assert_eq!(serde_json::from_str::<Template>(&again).unwrap(), template);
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
