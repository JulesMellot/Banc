//! The settings Banc gives to a project of Resolve: a closed list, whatever
//! the server says. The names are Resolve's own. None of them is documented
//! by Blackmagic: each one is read back, and a refusal blocks nothing.

use std::path::Path;

use banc_proto::template::{ColorManagement, FrameRate, Template};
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
            Self::ColorScience => "color",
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

/// What the admin chose, for a new project. Color management comes first:
/// other settings may depend on it. Nothing for a template out of range.
pub fn of_template(template: &Template) -> Vec<Setting> {
    if !template.is_valid() {
        return Vec::new();
    }
    let color = match template.color {
        ColorManagement::DavinciYrgb => "davinciYRGB",
        ColorManagement::DavinciYrgbColorManaged => "davinciYRGBColorManagedv2",
        ColorManagement::AcesCct => "acescct",
    };
    let rate = match template.frame_rate {
        FrameRate::F23976 => "23.976",
        FrameRate::F24 => "24",
        FrameRate::F25 => "25",
        FrameRate::F2997 => "29.97",
        FrameRate::F30 => "30",
        FrameRate::F50 => "50",
        FrameRate::F5994 => "59.94",
        FrameRate::F60 => "60",
    };
    vec![
        Setting::new(Key::ColorScience, color),
        Setting::new(Key::FrameRate, rate),
        Setting::new(Key::Width, template.width.to_string()),
        Setting::new(Key::Height, template.height.to_string()),
    ]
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
    fn a_template_gives_four_settings() {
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
    fn keys_are_written_under_their_name() {
        for key in [
            Key::Width,
            Key::Height,
            Key::FrameRate,
            Key::ColorScience,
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
