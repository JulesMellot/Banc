//! The settings Banc gives to a project of Resolve: a closed list, whatever
//! the server says. The names are Resolve's own. None of them is documented
//! by Blackmagic: each one is read back, and a refusal blocks nothing.

use std::path::Path;

use banc_proto::template::{
    AcesOutput, ColorManagement, FrameRate, Scaling, Space, Template, ToneMapping,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Key {
    #[serde(rename = "timelineResolutionWidth")]
    Width,
    #[serde(rename = "timelineResolutionHeight")]
    Height,
    #[serde(rename = "timelineFrameRate")]
    FrameRate,
    #[serde(rename = "colorScienceMode")]
    ColorScience,
    #[serde(rename = "isAutoColorManage")]
    AutoColor,
    #[serde(rename = "rcmPresetMode")]
    ColorPreset,
    #[serde(rename = "separateColorSpaceAndGamma")]
    SeparateGamma,
    #[serde(rename = "colorSpaceInput")]
    InputSpace,
    #[serde(rename = "colorSpaceTimeline")]
    TimelineSpace,
    #[serde(rename = "colorSpaceOutput")]
    OutputSpace,
    #[serde(rename = "colorSpaceOutputToneMapping")]
    ToneMapping,
    #[serde(rename = "colorAcesODT")]
    AcesOutput,
    #[serde(rename = "timelineInputResMismatchBehavior")]
    Scaling,
    #[serde(rename = "perfCacheClipsLocation")]
    CacheFolder,
    #[serde(rename = "colorGalleryStillsLocation")]
    StillsFolder,
    #[serde(rename = "videoCaptureLocation")]
    CaptureFolder,
    /// Not a project setting: the destination of the renders to come.
    #[serde(rename = "TargetDir")]
    RenderFolder,
}

impl Key {
    pub fn name(self) -> &'static str {
        match self {
            Self::Width => "timelineResolutionWidth",
            Self::Height => "timelineResolutionHeight",
            Self::FrameRate => "timelineFrameRate",
            Self::ColorScience => "colorScienceMode",
            Self::AutoColor => "isAutoColorManage",
            Self::ColorPreset => "rcmPresetMode",
            Self::SeparateGamma => "separateColorSpaceAndGamma",
            Self::InputSpace => "colorSpaceInput",
            Self::TimelineSpace => "colorSpaceTimeline",
            Self::OutputSpace => "colorSpaceOutput",
            Self::ToneMapping => "colorSpaceOutputToneMapping",
            Self::AcesOutput => "colorAcesODT",
            Self::Scaling => "timelineInputResMismatchBehavior",
            Self::CacheFolder => "perfCacheClipsLocation",
            Self::StillsFolder => "colorGalleryStillsLocation",
            Self::CaptureFolder => "videoCaptureLocation",
            Self::RenderFolder => "TargetDir",
        }
    }

    /// Stable name, for the interface text.
    pub fn code(self) -> &'static str {
        match self {
            Self::Width | Self::Height => "resolution",
            Self::FrameRate => "frame_rate",
            Self::ColorScience | Self::AutoColor | Self::ColorPreset | Self::SeparateGamma => {
                "color"
            }
            Self::InputSpace => "color_input",
            Self::TimelineSpace => "color_timeline",
            Self::OutputSpace | Self::AcesOutput => "color_output",
            Self::ToneMapping => "tone_mapping",
            Self::Scaling => "scaling",
            Self::CacheFolder => "cache",
            Self::StillsFolder => "stills",
            Self::CaptureFolder => "capture",
            Self::RenderFolder => "render",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Setting {
    pub key: Key,
    pub value: String,
}

impl Setting {
    fn new(key: Key, value: impl Into<String>) -> Self {
        let value = value.into();
        Self { key, value }
    }

    fn folder(key: Key, folder: &Path) -> Self {
        Self::new(key, folder.to_string_lossy())
    }
}

/// The name that Resolve gives to a space with its gamma, in one menu. Those
/// of the cameras are not confirmed: `color_settings` in the self-test tells.
fn space_name(space: Space) -> &'static str {
    match space {
        Space::Rec709Gamma24 => "Rec.709 Gamma 2.4",
        Space::Rec709Gamma22 => "Rec.709 Gamma 2.2",
        Space::Rec709A => "Rec.709-A",
        Space::Srgb => "sRGB",
        Space::P3D65 => "P3-D65",
        Space::Rec2100Pq => "Rec.2100 ST2084",
        Space::Rec2100Hlg => "Rec.2100 HLG",
        Space::DavinciWideGamut => "DaVinci WG/Intermediate",
        Space::ArriLogC3 => "ARRI LogC3",
        Space::ArriLogC4 => "ARRI LogC4",
        Space::SonySlog3 => "S-Gamut3/S-Log3",
        Space::SonySlog3Cine => "S-Gamut3.Cine/S-Log3",
        Space::CanonLog2 => "Canon Cinema Gamut/Canon Log 2",
        Space::CanonLog3 => "Canon Cinema Gamut/Canon Log 3",
        Space::PanasonicVlog => "Panasonic V-Gamut/V-Log",
        Space::DjiDlog => "DJI D-Gamut/D-Log",
    }
}

/// The color management, in the order that Resolve needs: a setting may only
/// exist once the one before has its value.
fn colors(template: &Template) -> Vec<Setting> {
    let science = match template.color {
        ColorManagement::DavinciYrgb => "davinciYRGB",
        ColorManagement::DavinciYrgbColorManaged => "davinciYRGBColorManagedv2",
        ColorManagement::AcesCct => "acescct",
        ColorManagement::AcesCc => "acescc",
    };
    let mut settings = vec![Setting::new(Key::ColorScience, science)];
    let details = &template.details;
    let spaces = [
        (Key::TimelineSpace, details.timeline),
        (Key::OutputSpace, details.output),
        (Key::InputSpace, details.input),
    ];
    let chosen = spaces.iter().any(|(_, space)| space.is_some());
    if chosen || details.tone_mapping.is_some() {
        if template.color == ColorManagement::DavinciYrgbColorManaged {
            // Resolve chooses the spaces itself otherwise.
            settings.push(Setting::new(Key::AutoColor, "0"));
            settings.push(Setting::new(Key::ColorPreset, "Custom"));
        }
        settings.push(Setting::new(Key::SeparateGamma, "0"));
    }
    for (key, space) in spaces {
        settings.extend(space.map(|space| Setting::new(key, space_name(space))));
    }
    settings.extend(details.tone_mapping.map(|mapping| {
        let name = match mapping {
            ToneMapping::None => "None",
            ToneMapping::Simple => "Simple",
            ToneMapping::Luminance => "Luminance Mapping",
            ToneMapping::Davinci => "DaVinci",
            ToneMapping::Saturation => "Saturation Preserving",
        };
        Setting::new(Key::ToneMapping, name)
    }));
    settings.extend(details.aces_output.map(|output| {
        let name = match output {
            AcesOutput::Rec709 => "Rec.709 BT.1886",
            AcesOutput::P3D65 => "P3-D65",
            AcesOutput::Rec2100Pq => "Rec.2100 ST2084 (1000 nit)",
        };
        Setting::new(Key::AcesOutput, name)
    }));
    settings
}

/// What the admin chose, for a new project. Color management comes first:
/// other settings may depend on it. Nothing for a template out of range.
pub fn of_template(template: &Template) -> Vec<Setting> {
    if !template.is_valid() {
        return Vec::new();
    }
    let rate = match template.frame_rate {
        FrameRate::F23976 => "23.976",
        FrameRate::F24 => "24",
        FrameRate::F25 => "25",
        FrameRate::F2997 => "29.97",
        FrameRate::F30 => "30",
        FrameRate::F47952 => "47.952",
        FrameRate::F48 => "48",
        FrameRate::F50 => "50",
        FrameRate::F5994 => "59.94",
        FrameRate::F60 => "60",
        FrameRate::F100 => "100",
        FrameRate::F11988 => "119.88",
        FrameRate::F120 => "120",
    };
    let mut settings = colors(template);
    settings.extend([
        Setting::new(Key::FrameRate, rate),
        Setting::new(Key::Width, template.width.to_string()),
        Setting::new(Key::Height, template.height.to_string()),
    ]);
    settings.extend(template.scaling.map(|scaling| {
        let name = match scaling {
            Scaling::Fit => "scaleToFit",
            Scaling::Fill => "scaleToCrop",
            Scaling::Stretch => "stretch",
            Scaling::Center => "centerCrop",
        };
        Setting::new(Key::Scaling, name)
    }));
    settings
}

/// The folders of section 4 of the plan, for any project. `local` is on this
/// workstation's own disk, `project` on the Banc volume.
pub fn folders(project: &Path, local: &LocalFolders) -> Vec<Setting> {
    vec![
        Setting::folder(Key::CacheFolder, &local.cache),
        Setting::folder(Key::StillsFolder, &local.stills),
        Setting::folder(Key::CaptureFolder, &project.join("Media")),
        Setting::folder(Key::RenderFolder, &project.join("Exports")),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFolders {
    pub cache: std::path::PathBuf,
    pub stills: std::path::PathBuf,
}

/// Whether Resolve gave the wanted value back, in its own way of writing it:
/// `24.0` for `24`, a folder with a separator at the end.
/// `bridge.same_setting` says the same.
pub(crate) fn same(found: &str, wanted: &str) -> bool {
    let folder = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_owned();
    if folder(found) == folder(wanted) {
        return true;
    }
    match (found.parse::<f64>(), wanted.parse::<f64>()) {
        (Ok(found), Ok(wanted)) => (found - wanted).abs() < 1e-6,
        _ => false,
    }
}

/// The system a folder belongs to, by the way it is written.
/// `bridge.system_of` says the same.
fn system_of(folder: &str) -> Option<&'static str> {
    let folder = folder.replace('\\', "/");
    let drive =
        matches!(folder.as_bytes(), [letter, b':', b'/', ..] if letter.is_ascii_alphabetic());
    if drive || folder.starts_with("//") {
        Some("windows")
    } else if folder.starts_with("/Users/") || folder.starts_with("/Volumes/") {
        Some("macos")
    } else if folder.starts_with('/') {
        Some("linux")
    } else {
        None
    }
}

/// Whether `found` is a folder of another system than `wanted`.
pub(crate) fn is_foreign(found: &str, wanted: &str) -> bool {
    match (system_of(found), system_of(wanted)) {
        (Some(found), Some(wanted)) => found != wanted,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simple_template_gives_four_settings() {
        let json = r#"{"width":3840,"height":2160,"frame_rate":"23.976","color":"aces_cct"}"#;
        let template: Template = serde_json::from_str(json).unwrap();
        let settings = of_template(&template);
        let values: Vec<_> = settings
            .iter()
            .map(|setting| (setting.key.name(), setting.value.as_str()))
            .collect();
        assert_eq!(
            values,
            [
                ("colorScienceMode", "acescct"),
                ("timelineFrameRate", "23.976"),
                ("timelineResolutionWidth", "3840"),
                ("timelineResolutionHeight", "2160"),
            ]
        );
        let odd = Template {
            width: 1,
            ..template
        };
        assert!(of_template(&odd).is_empty());
    }

    #[test]
    fn colors_come_in_the_order_that_resolve_needs() {
        let of = |color: &str, details: &str| {
            let json = format!(
                r#"{{"width":1080,"height":1920,"frame_rate":"25","color":"{color}","details":{details},"scaling":"fill"}}"#
            );
            let settings = of_template(&serde_json::from_str(&json).unwrap());
            let text = |one: &Setting| format!("{}={}", one.key.name(), one.value);
            settings.iter().map(text).collect::<Vec<_>>().join("\n")
        };
        let size = "timelineFrameRate=25\ntimelineResolutionWidth=1080\ntimelineResolutionHeight=1920\ntimelineInputResMismatchBehavior=scaleToCrop";
        let managed = r#"{"input":"sony_slog3_cine","timeline":"davinci_wide_gamut","output":"rec709_gamma24","tone_mapping":"davinci"}"#;
        assert_eq!(
            of("davinci_yrgb_color_managed", managed),
            format!("colorScienceMode=davinciYRGBColorManagedv2\nisAutoColorManage=0\nrcmPresetMode=Custom\nseparateColorSpaceAndGamma=0\ncolorSpaceTimeline=DaVinci WG/Intermediate\ncolorSpaceOutput=Rec.709 Gamma 2.4\ncolorSpaceInput=S-Gamut3.Cine/S-Log3\ncolorSpaceOutputToneMapping=DaVinci\n{size}")
        );
        assert_eq!(
            of("davinci_yrgb", r#"{"output":"rec709_a"}"#),
            format!("colorScienceMode=davinciYRGB\nseparateColorSpaceAndGamma=0\ncolorSpaceOutput=Rec.709-A\n{size}")
        );
        assert_eq!(
            of("aces_cc", r#"{"aces_output":"rec2100_pq"}"#),
            format!("colorScienceMode=acescc\ncolorAcesODT=Rec.2100 ST2084 (1000 nit)\n{size}")
        );
        assert_eq!(of("aces_cct", r#"{"output":"srgb"}"#), "", "out of range");
    }

    #[test]
    fn keys_are_written_under_their_name() {
        for key in [
            Key::Width,
            Key::Height,
            Key::FrameRate,
            Key::ColorScience,
            Key::AutoColor,
            Key::ColorPreset,
            Key::SeparateGamma,
            Key::InputSpace,
            Key::TimelineSpace,
            Key::OutputSpace,
            Key::ToneMapping,
            Key::AcesOutput,
            Key::Scaling,
            Key::CacheFolder,
            Key::StillsFolder,
            Key::CaptureFolder,
            Key::RenderFolder,
        ] {
            assert_eq!(serde_json::to_value(key).unwrap(), key.name());
        }
    }

    #[test]
    fn folders_of_another_system() {
        let (mac, pc, linux) = (
            "/Users/Shared/Banc/cache",
            r"C:\Users\Public\Banc\cache",
            "/var/lib/banc-resolve/cache",
        );
        for (found, wanted) in [
            (mac, pc),
            (pc, mac),
            (linux, mac),
            (mac, linux),
            ("D:/a", mac),
        ] {
            assert!(is_foreign(found, wanted), "{found} {wanted}");
        }
        for (found, wanted) in [
            ("", mac),
            ("Cache", pc),
            ("/Users/lea/Cache", mac),
            ("D:/a", pc),
        ] {
            assert!(!is_foreign(found, wanted), "{found} {wanted}");
        }
    }

    #[test]
    fn same_value_written_otherwise() {
        for (found, wanted) in [
            ("24.0", "24"),
            ("/a/b/", "/a/b"),
            (r"C:\a", "C:/a"),
            ("x", "x"),
        ] {
            assert!(same(found, wanted), "{found} {wanted}");
        }
        for (found, wanted) in [
            ("", "24"),
            ("29.97 DF", "29.97"),
            ("/a/B", "/a/b"),
            ("23", "24"),
        ] {
            assert!(!same(found, wanted), "{found} {wanted}");
        }
    }
}
