//! Detection rules: how an agent recognizes a package that someone else
//! installed. They are signed with the manifest and only ever read: none of
//! them runs anything.
//!
//! An agent must keep applying a manifest whose rules it does not know. So a
//! rule it cannot read stays a [`DetectEntry::Unknown`], with all its fields,
//! and the package is then handled as if it had no rule at all. Signing is
//! strict: see [`check_rules`].

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::machine::Os;
use crate::manifest::{is_file_name, same_numbers};

/// Most rules on one build.
pub const MAX_RULES: usize = 8;
/// Longest path or registry key, in bytes.
const MAX_PATH: usize = 400;
/// Longest version text, asked for or found.
pub const MAX_VERSION: usize = 64;
const OFX_BUNDLE: &str = ".ofx.bundle";
const FONT_EXTENSIONS: [&str; 3] = [".ttf", ".otf", ".ttc"];
/// The only part of the registry a rule can look at: programs write their
/// version there, and Windows keeps its secrets elsewhere.
const REGISTRY_ROOT: &str = r"SOFTWARE\";

/// One thing to find on the workstation. A build is present when all of its
/// rules hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum DetectRule {
    /// A file or a folder. It says nothing of the version.
    FileExists { path: String },
    /// macOS: the version in the `Info.plist` of an application or a plugin.
    BundleVersion { path: String, version: String },
    /// Windows: a text value under `HKEY_LOCAL_MACHINE`.
    Registry {
        key: String,
        value: String,
        version: String,
    },
    /// A plugin in the OFX folder of the system, or in a folder inside it.
    OfxBundle {
        name: String,
        /// `None`: any version. Many plugins only carry one on macOS.
        #[serde(default)]
        version: Option<String>,
    },
    /// A font file in the folders shared by every user.
    Font { name: String },
}

impl DetectRule {
    /// The version this rule asks for.
    pub fn version(&self) -> Option<&str> {
        match self {
            Self::BundleVersion { version, .. } | Self::Registry { version, .. } => Some(version),
            Self::OfxBundle { version, .. } => version.as_deref(),
            Self::FileExists { .. } | Self::Font { .. } => None,
        }
    }

    /// Whether an agent on `os` can follow this rule.
    pub fn is_valid_on(&self, os: Os) -> bool {
        let named = match self {
            Self::FileExists { path } => split_path(os, path).is_some(),
            Self::BundleVersion { path, .. } => os == Os::Macos && split_path(os, path).is_some(),
            Self::Registry { key, value, .. } => {
                os == Os::Windows && is_registry_key(key) && is_text(value, MAX_VERSION)
            }
            Self::OfxBundle { name, .. } => is_file_name(name) && ends_with(name, OFX_BUNDLE),
            Self::Font { name } => {
                is_file_name(name) && FONT_EXTENSIONS.iter().any(|end| ends_with(name, end))
            }
        };
        named && self.version().is_none_or(|text| is_text(text, MAX_VERSION))
    }
}

/// A rule as it was signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DetectEntry {
    Rule(DetectRule),
    /// From a later version of Banc: another kind, or another field.
    Unknown(Value),
}

/// The rules an agent on `os` can follow. `None` when there is nothing to
/// look for, or when a single rule is not understood: half an answer could
/// call a package installed when it is not.
pub fn usable_rules(os: Os, entries: &[DetectEntry]) -> Option<Vec<&DetectRule>> {
    if entries.is_empty() || entries.len() > MAX_RULES {
        return None;
    }
    entries
        .iter()
        .map(|entry| match entry {
            DetectEntry::Rule(rule) if rule.is_valid_on(os) => Some(rule),
            _ => None,
        })
        .collect()
}

/// Whether these rules can be signed.
pub fn check_rules(os: Os, entries: &[DetectEntry]) -> bool {
    entries.is_empty() || usable_rules(os, entries).is_some()
}

/// Whether the version found is the one asked for. `2025.0` accepts every
/// `2025.0.x`, like the version of Resolve. Anything but numbers and dots
/// has to be the same text.
pub fn accepts_version(wanted: &str, found: &str) -> bool {
    let (wanted, found) = (wanted.trim(), found.trim());
    wanted == found || (is_numbered(found) && same_numbers(wanted, found))
}

fn is_numbered(version: &str) -> bool {
    version
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// An absolute path of `os`, as the root it starts from and the names below
/// it, separated by `/`. `None` for anything that is not the plain full path
/// of a file: relative, `..`, a network share, a device, a wildcard. Nothing
/// is ever expanded: `~` and `%APPDATA%` do not start a full path.
pub fn split_path(os: Os, path: &str) -> Option<(&str, String)> {
    if path.len() > MAX_PATH {
        return None;
    }
    let (root, inside) = if os == Os::Windows {
        let (root, inside) = path.split_at_checked(3)?;
        let drive = root.strip_suffix(r":\")?;
        if !drive.bytes().all(|b| b.is_ascii_alphabetic()) || inside.contains('/') {
            return None;
        }
        (root, inside.replace('\\', "/"))
    } else {
        let (root, inside) = path.split_at_checked(1)?;
        if root != "/" {
            return None;
        }
        (root, inside.to_owned())
    };
    let valid = inside.split('/').all(|name| {
        !matches!(name, "" | "." | "..")
            && !name.chars().any(char::is_control)
            && (os != Os::Windows || is_windows_name(name))
    });
    valid.then_some((root, inside))
}

fn is_windows_name(name: &str) -> bool {
    !name.ends_with(['.', ' ']) && !name.contains([':', '*', '?', '"', '<', '>', '|'])
}

fn is_registry_key(key: &str) -> bool {
    key.len() <= MAX_PATH
        && key
            .split_at_checked(REGISTRY_ROOT.len())
            .is_some_and(|(root, inside)| {
                root.eq_ignore_ascii_case(REGISTRY_ROOT)
                    && inside
                        .split('\\')
                        .all(|name| !name.is_empty() && !name.chars().any(char::is_control))
            })
}

/// A short text on one line.
pub fn is_text(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

fn ends_with(name: &str, end: &str) -> bool {
    name.len()
        .checked_sub(end.len())
        .and_then(|at| name.split_at_checked(at))
        .is_some_and(|(stem, found)| !stem.is_empty() && found.eq_ignore_ascii_case(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(json: &str) -> DetectEntry {
        serde_json::from_str(json).unwrap()
    }

    fn file(path: &str) -> DetectRule {
        DetectRule::FileExists {
            path: path.to_owned(),
        }
    }

    #[test]
    fn a_rule_of_a_later_version_is_kept_whole() {
        for json in [
            r#"{"run":["x"],"type":"command"}"#,
            r#"{"path":"/a","sha":"b","type":"file_exists"}"#,
            r#"{"type":"font"}"#,
            r#""later""#,
        ] {
            let entry = rule(json);
            assert!(matches!(entry, DetectEntry::Unknown(_)), "{json}");
            assert_eq!(serde_json::to_string(&entry).unwrap(), json);
            assert!(!check_rules(Os::Macos, std::slice::from_ref(&entry)));
            // Next to a rule that is understood, it still decides.
            let both = [DetectEntry::Rule(file("/a")), entry];
            assert_eq!(usable_rules(Os::Macos, &both), None);
        }
    }

    #[test]
    fn every_kind_has_its_json() {
        for (json, os) in [
            (r#"{"type":"file_exists","path":"/opt/x"}"#, Os::Linux),
            (
                r#"{"type":"bundle_version","path":"/Applications/X.app","version":"2.0"}"#,
                Os::Macos,
            ),
            (
                r#"{"type":"registry","key":"SOFTWARE\\X","value":"Version","version":"2"}"#,
                Os::Windows,
            ),
            (
                r#"{"type":"ofx_bundle","name":"X.ofx.bundle","version":null}"#,
                Os::Linux,
            ),
            (r#"{"type":"font","name":"Inter.ttf"}"#, Os::Windows),
        ] {
            let entry = rule(json);
            assert_eq!(serde_json::to_string(&entry).unwrap(), json);
            assert!(check_rules(os, &[entry]), "{json}");
        }
        assert!(check_rules(Os::Linux, &[]));
        assert_eq!(usable_rules(Os::Linux, &[]), None);
        let many = vec![rule(r#"{"type":"font","name":"a.ttf"}"#); MAX_RULES + 1];
        assert!(!check_rules(Os::Linux, &many));
    }

    #[test]
    fn some_rules_belong_to_one_system() {
        let bundle = DetectRule::BundleVersion {
            path: "/Applications/X.app".to_owned(),
            version: "1".to_owned(),
        };
        let registry = |key: &str| DetectRule::Registry {
            key: key.to_owned(),
            value: "DisplayVersion".to_owned(),
            version: "1".to_owned(),
        };
        assert!(bundle.is_valid_on(Os::Macos) && !bundle.is_valid_on(Os::Linux));
        assert!(registry(r"software\Vendor\X").is_valid_on(Os::Windows));
        assert!(!registry(r"SOFTWARE\Vendor").is_valid_on(Os::Macos));
        for key in [
            "",
            r"SOFTWARE\",
            r"SAM\SAM",
            r"SECURITY\Policy",
            r"HKEY_CURRENT_USER\SOFTWARE\X",
            r"SOFTWARE\\X",
            r"SOFTWARE\X\",
        ] {
            assert!(!registry(key).is_valid_on(Os::Windows), "{key}");
        }
    }

    #[test]
    fn versions_and_names_are_checked() {
        let ofx = |name: &str, version: Option<&str>| {
            DetectRule::OfxBundle {
                name: name.to_owned(),
                version: version.map(str::to_owned),
            }
            .is_valid_on(Os::Linux)
        };
        assert!(ofx("Glow.OFX.bundle", Some("2025.0")));
        assert!(!ofx("Glow.ofx.bundle", Some(" ")));
        assert!(!ofx("Glow.ofx.bundle", Some(&"1".repeat(65))));
        assert!(!ofx("Glow.ofx.bundle", Some("1\n2")));
        for name in [".ofx.bundle", "Glow", "a/Glow.ofx.bundle", "é"] {
            assert!(!ofx(name, None), "{name}");
        }
        let font = |name: &str| {
            DetectRule::Font {
                name: name.to_owned(),
            }
            .is_valid_on(Os::Macos)
        };
        assert!(font("Inter.TTF"));
        assert!(!font("Inter") && !font("../Inter.ttf") && !font("Inter.exe"));
    }

    #[test]
    fn unix_paths() {
        assert_eq!(
            split_path(Os::Macos, "/Library/OFX/Plugins/A b.ofx.bundle"),
            Some(("/", "Library/OFX/Plugins/A b.ofx.bundle".to_owned()))
        );
        for path in [
            "",
            "/",
            "relative/file",
            "~/Library/Fonts/a.ttf",
            "$HOME/a",
            "/a/../etc/shadow",
            "/a/./b",
            "/a//b",
            "/a/",
            "/a\0b",
            r"C:\Windows",
            &format!("/{}", "a".repeat(MAX_PATH)),
        ] {
            assert_eq!(split_path(Os::Linux, path), None, "{path}");
        }
    }

    #[test]
    fn windows_paths() {
        assert_eq!(
            split_path(Os::Windows, r"C:\Program Files\Glow\glow.dll"),
            Some((r"C:\", "Program Files/Glow/glow.dll".to_owned()))
        );
        for path in [
            r"C:\",
            r"C:glow.dll",
            r"\Windows\win.ini",
            r"\\server\share\glow.dll",
            r"\\?\C:\glow.dll",
            r"\\.\pipe\glow",
            r"C:\a\..\b",
            r"C:\a\\b",
            r"C:\a\",
            r"C:\a:stream",
            r"C:\a*",
            r"C:\a. \b",
            "C:/a/b",
            r"C:\a/b",
            r"%APPDATA%\glow.dll",
            r"é:\a",
            "/usr/bin",
        ] {
            assert_eq!(split_path(Os::Windows, path), None, "{path}");
        }
    }

    #[test]
    fn versions_compare_like_those_of_resolve() {
        for (wanted, found) in [
            ("2025.0", "2025.0"),
            ("2025.0", "2025.0.3"),
            ("2025.0.0", "2025"),
            ("2.0", " 2.0 "),
            ("2.0b4", "2.0b4"),
            ("1.05", "1.5"),
        ] {
            assert!(accepts_version(wanted, found), "{wanted} {found}");
        }
        for (wanted, found) in [
            ("2025.0", "2025.1"),
            ("2025.0.3", "2025.0"),
            ("2.0", "2.0 beta"),
            ("2", "2.0b4"),
            ("2.1", "2.10"),
            ("2", ""),
        ] {
            assert!(!accepts_version(wanted, found), "{wanted} {found}");
        }
    }
}
