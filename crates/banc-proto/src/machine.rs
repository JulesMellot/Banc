//! What a machine is and what it reports.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Writes an enum whose variants have a fixed lowercase name, used in JSON
/// and in the server database.
macro_rules! named_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$on:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $(#[$on])* $variant),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = UnknownName;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(UnknownName(s.to_owned())),
                }
            }
        }
    };
}
pub(crate) use named_enum;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown value: {0}")]
pub struct UnknownName(pub String);

named_enum! {
    /// Operating system of a machine.
    Os {
        Macos => "macos",
        Windows => "windows",
        Linux => "linux",
    }
}

named_enum! {
    /// What a machine is for (section 1 of the plan).
    MachineRole {
        Workstation => "workstation",
        Depot => "depot",
        Render => "render",
    }
}

named_enum! {
    /// Role of the person using a workstation. It sets what they can do and
    /// what their workstation downloads.
    PersonRole {
        Admin => "admin",
        Editor => "editor",
        Colorist => "colorist",
        /// Brings the rushes of a shoot, without Resolve.
        Camera => "camera",
    }
}

/// How the role of a person travels to a program of another version, and stays
/// on the disk of a workstation: `#[serde(flatten, with = "person")]`.
///
/// An older Banc refuses a whole message, or its own `agent.json` after an
/// update that was put back, for one role it does not know. `person_role`
/// therefore only holds the first three, and `person_role_exact` the others.
/// Reading never fails on an unknown role either: it is an editor, and the
/// server alone says what this person may do.
pub mod person {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::PersonRole;

    #[derive(Serialize, Deserialize)]
    struct Travels {
        person_role: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        person_role_exact: Option<String>,
    }

    pub fn serialize<S: Serializer>(role: &PersonRole, serializer: S) -> Result<S::Ok, S::Error> {
        let (known, exact) = match role {
            PersonRole::Admin | PersonRole::Editor | PersonRole::Colorist => (*role, None),
            PersonRole::Camera => (PersonRole::Editor, Some(role.to_string())),
        };
        Travels {
            person_role: known.to_string(),
            person_role_exact: exact,
        }
        .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<PersonRole, D::Error> {
        let read = Travels::deserialize(from)?;
        let exact = read.person_role_exact.and_then(|role| role.parse().ok());
        Ok(exact.unwrap_or_else(|| read.person_role.parse().unwrap_or(PersonRole::Editor)))
    }
}

named_enum! {
    ResolveEdition {
        Studio => "studio",
        Free => "free",
    }
}

/// An installed DaVinci Resolve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveInstall {
    /// `None`: the installed files do not say. Studio and the free edition
    /// share the name "DaVinci Resolve" on macOS and Windows.
    #[serde(default)]
    pub edition: Option<ResolveEdition>,
    /// Without the build number, `21.1` or `21.1.2`.
    pub version: String,
}

/// The disk that holds the files of a machine: the one of the Banc volume, or
/// of the store of a depot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Storage {
    /// This workstation has a volume, and its disk is not plugged in.
    #[serde(default)]
    pub missing: bool,
    /// In bytes.
    pub available: u64,
    pub total: u64,
}

impl Storage {
    pub const MISSING: Self = Self {
        missing: true,
        available: 0,
        total: 0,
    };

    /// Under a tenth of the disk, or under 100 GiB on a large one: the rushes
    /// of a day may not fit.
    pub fn is_low(&self) -> bool {
        !self.missing && self.available < (self.total / 10).min(100 << 30)
    }

    /// Whether this is worth telling, after `told`: a disk moves all day long
    /// by a few megabytes.
    fn is_news(&self, told: &Self) -> bool {
        self.missing != told.missing
            || self.total != told.total
            || self.is_low() != told.is_low()
            || self.available.abs_diff(told.available) > told.available / 10
    }
}

/// State of a machine as its agent sees it. Sent at every connection and
/// whenever it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub hostname: String,
    pub os_version: String,
    /// `None`: Resolve is not installed, or not found.
    pub resolve: Option<ResolveInstall>,
    /// `None`: no volume yet, a disk that cannot be read, or an agent that
    /// does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<Storage>,
}

impl Inventory {
    /// This one, without what is not worth telling after `told`.
    pub fn settled(mut self, told: &Self) -> Self {
        if let (Some(storage), Some(before)) = (&self.storage, &told.storage) {
            if !storage.is_news(before) {
                self.storage = told.storage;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for os in Os::ALL {
            assert_eq!(os.as_str().parse::<Os>(), Ok(*os));
            let json = serde_json::to_string(os).unwrap();
            assert_eq!(json, format!("\"{os}\""));
        }
        for role in MachineRole::ALL {
            assert_eq!(role.as_str().parse::<MachineRole>(), Ok(*role));
        }
        for role in PersonRole::ALL {
            assert_eq!(role.as_str().parse::<PersonRole>(), Ok(*role));
        }
        assert_eq!("Macos".parse::<Os>(), Err(UnknownName("Macos".to_owned())));
    }

    #[test]
    fn a_role_that_an_older_banc_does_not_know() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Now {
            name: String,
            #[serde(flatten, with = "person")]
            person_role: PersonRole,
        }
        /// The role as the versions before the camera assistants read it.
        #[derive(Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Then {
            Admin,
            Editor,
            Colorist,
        }
        #[derive(Deserialize)]
        struct Before {
            person_role: Then,
        }
        let read = |json: &str| serde_json::from_str::<Now>(json).map(|now| now.person_role);
        for role in PersonRole::ALL {
            let now = Now {
                name: "Station 3".to_owned(),
                person_role: *role,
            };
            let json = serde_json::to_string(&now).unwrap();
            assert_eq!(serde_json::from_str::<Now>(&json).unwrap(), now);
            let before = serde_json::from_str::<Before>(&json).unwrap().person_role;
            let same = matches!(
                (role, before),
                (PersonRole::Admin, Then::Admin)
                    | (PersonRole::Colorist, Then::Colorist)
                    | (PersonRole::Editor | PersonRole::Camera, Then::Editor)
            );
            assert!(same, "{json}");
            // Nothing new on the wire for the roles that everybody knows.
            assert_eq!(json.contains("exact"), *role == PersonRole::Camera);
        }
        // From an older Banc, then from a later one.
        let older = r#"{"name":"a","person_role":"colorist"}"#;
        assert_eq!(read(older).unwrap(), PersonRole::Colorist);
        let later = r#"{"name":"a","person_role":"editor","person_role_exact":"pilot"}"#;
        assert_eq!(read(later).unwrap(), PersonRole::Editor);
        let later = r#"{"name":"a","person_role":"pilot"}"#;
        assert_eq!(read(later).unwrap(), PersonRole::Editor);
        assert!(read(r#"{"name":"a"}"#).is_err());
    }

    #[test]
    fn inventory_json() {
        let inventory = Inventory {
            hostname: "station-3".to_owned(),
            os_version: "macOS 26.1".to_owned(),
            resolve: Some(ResolveInstall {
                edition: Some(ResolveEdition::Studio),
                version: "21.1".to_owned(),
            }),
            storage: None,
        };
        let json = serde_json::to_value(&inventory).unwrap();
        assert_eq!(json["resolve"]["edition"], "studio");
        // Exactly what older versions send and expect.
        assert!(json.get("storage").is_none());
        assert_eq!(
            serde_json::from_value::<Inventory>(json).unwrap(),
            inventory
        );
    }

    #[test]
    fn resolve_edition_may_be_unknown() {
        let install: ResolveInstall = serde_json::from_str(r#"{"version":"21.1.0"}"#).unwrap();
        assert_eq!(install.edition, None);
        let install: ResolveInstall =
            serde_json::from_str(r#"{"edition":"free","version":"21.1.0"}"#).unwrap();
        assert_eq!(install.edition, Some(ResolveEdition::Free));
    }

    fn with(available: u64, total: u64) -> Inventory {
        Inventory {
            storage: Some(Storage {
                missing: false,
                available,
                total,
            }),
            ..Inventory::default()
        }
    }

    #[test]
    fn only_a_real_change_of_the_disk_is_told() {
        const GB: u64 = 1 << 30;
        let told = with(1000 * GB, 4000 * GB);
        for (available, news) in [(1000, false), (901, false), (1099, false), (899, true)] {
            let settled = with(available * GB, 4000 * GB).settled(&told);
            assert_eq!(settled != told, news, "{available}");
        }
        // Low from here on, however small the step.
        let told = with(100 * GB, 4000 * GB);
        assert_ne!(with(100 * GB - 1, 4000 * GB).settled(&told), told);
        // Another disk, an unplugged one, and the first word of an agent.
        assert_ne!(with(100 * GB, 2000 * GB).settled(&told), told);
        let missing = Inventory {
            storage: Some(Storage::MISSING),
            ..Inventory::default()
        };
        assert_eq!(missing.clone().settled(&told), missing);
        assert_eq!(told.clone().settled(&missing), told);
        assert_eq!(told.clone().settled(&Inventory::default()), told);
        assert_eq!(Inventory::default().settled(&told).storage, None);
        // A full disk that stays full says nothing more.
        assert_eq!(with(0, GB).settled(&with(0, GB)), with(0, GB));
    }

    #[test]
    fn a_disk_is_low_in_proportion_and_never_over_100_gib() {
        let low = |available, total| with(available, total).storage.unwrap().is_low();
        assert!(low(9, 100));
        assert!(!low(10, 100));
        assert!(!low(100 << 30, u64::MAX));
        assert!(low((100 << 30) - 1, u64::MAX));
        assert!(!Storage::MISSING.is_low());
    }
}
