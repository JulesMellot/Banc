//! Whether a project can be archived, without database or clock.

use serde::Serialize;

/// Names shown to the admin. The rest is counted.
const SHOWN: usize = 20;

/// A content of the project, and who says to hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    /// Its path, or the version it is.
    pub name: String,
    pub size: u64,
    /// What the project shows today, and not an old revision, a retired file
    /// or a version.
    pub current: bool,
    pub at_depot: bool,
    /// By a workstation.
    pub elsewhere: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Group {
    pub files: u64,
    pub bytes: u64,
    pub names: Vec<String>,
}

impl Group {
    fn add(&mut self, content: &Content) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(content.size);
        if self.names.len() < SHOWN {
            self.names.push(content.name.clone());
        }
    }
}

/// Whether the last version is the project as it is in Resolve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Final {
    /// The project was never opened in Resolve.
    NotNeeded,
    /// A workstation compared them, and nobody opened the project since.
    Matches { number: u32, published_at: i64 },
    /// Nobody knows. `None`: there is no version at all.
    Unsure { last: Option<Last> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Last {
    pub number: u32,
    pub published_at: i64,
}

/// What stands between a project and its archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Standing {
    /// A workstation has them, and the depot not yet: it has to wait.
    pub waiting: Group,
    /// The project shows them, and nobody has them. They must be retired
    /// first: whoever reopens the project would look for them.
    pub missing: Group,
    /// Old contents that nobody has any more. The archive goes without them,
    /// if the admin agrees.
    pub lost: Group,
    /// Renders in progress.
    pub rendering: u64,
    /// Who has the project open in Resolve.
    pub open: Vec<String>,
    pub version: Final,
    /// Clips that still use their proxies: the final version has them so.
    pub on_proxies: u64,
    /// Renders that wait: archiving cancels them.
    pub queued: u64,
    /// Workstations that hold files of the project and are off: they may
    /// have work that nobody has seen. It stays there, and they say it.
    pub away: Vec<String>,
}

/// What the admin read and agreed to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agreed {
    /// This many old contents are lost.
    pub lost: u64,
    /// The last version may not be the project as it is in Resolve.
    pub without_version: bool,
    /// This many clips stay on their proxies.
    pub on_proxies: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Something has to end first.
    Blocked,
    /// It is not what the admin read.
    NotAgreed,
}

pub fn sort(contents: &[Content]) -> (Group, Group, Group) {
    let (mut waiting, mut missing, mut lost) = Default::default();
    for content in contents.iter().filter(|content| !content.at_depot) {
        let group: &mut Group = match (content.elsewhere, content.current) {
            (true, _) => &mut waiting,
            (false, true) => &mut missing,
            (false, false) => &mut lost,
        };
        group.add(content);
    }
    (waiting, missing, lost)
}

pub fn may_archive(standing: &Standing, agreed: Agreed) -> Result<(), Refused> {
    let blocked = standing.waiting.files > 0
        || standing.missing.files > 0
        || standing.rendering > 0
        || !standing.open.is_empty();
    if blocked {
        return Err(Refused::Blocked);
    }
    let unsure = matches!(standing.version, Final::Unsure { .. });
    if standing.lost.files > agreed.lost
        || (unsure && !agreed.without_version)
        || standing.on_proxies > agreed.on_proxies
    {
        return Err(Refused::NotAgreed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(name: &str, current: bool, at_depot: bool, elsewhere: bool) -> Content {
        Content {
            name: name.to_owned(),
            size: 10,
            current,
            at_depot,
            elsewhere,
        }
    }

    fn ready() -> Standing {
        Standing {
            waiting: Group::default(),
            missing: Group::default(),
            lost: Group::default(),
            rendering: 0,
            open: Vec::new(),
            version: Final::NotNeeded,
            on_proxies: 0,
            queued: 3,
            away: vec!["Mac of Paul".to_owned()],
        }
    }

    #[test]
    fn what_the_depot_lacks_waits_blocks_or_is_lost() {
        let (waiting, missing, lost) = sort(&[
            content("safe", true, true, false),
            content("safe twice", true, true, true),
            content("on its way", true, false, true),
            content("old, on its way", false, false, true),
            content("gone", true, false, false),
            content("old and gone", false, false, false),
        ]);
        assert_eq!(waiting.names, ["on its way", "old, on its way"]);
        assert_eq!(waiting.bytes, 20);
        assert_eq!(missing.names, ["gone"]);
        assert_eq!(lost.names, ["old and gone"]);
        let many = vec![content("x", false, false, false); 50];
        let lost = sort(&many).2;
        assert_eq!((lost.files, lost.names.len()), (50, SHOWN));
    }

    #[test]
    fn nothing_is_archived_before_the_depot_has_everything() {
        assert_eq!(may_archive(&ready(), Agreed::default()), Ok(()));
        // Whatever the admin agrees to.
        let all = Agreed {
            lost: u64::MAX,
            without_version: true,
            on_proxies: u64::MAX,
        };
        let blocks: [fn(&mut Standing); 4] = [
            |s| s.waiting.files = 1,
            |s| s.missing.files = 1,
            |s| s.rendering = 1,
            |s| s.open.push("Paul".to_owned()),
        ];
        for block in blocks {
            let mut standing = ready();
            block(&mut standing);
            assert_eq!(may_archive(&standing, all), Err(Refused::Blocked));
        }
    }

    #[test]
    fn the_admin_agrees_to_what_they_read_and_nothing_more() {
        let mut standing = ready();
        standing.lost.files = 2;
        standing.version = Final::Unsure { last: None };
        let agreed = |lost, without_version| {
            may_archive(
                &standing,
                Agreed {
                    lost,
                    without_version,
                    on_proxies: 0,
                },
            )
        };
        assert_eq!(agreed(2, true), Ok(()));
        // One more clip on its proxy than what they read.
        let mut small = ready();
        small.on_proxies = 3;
        for (on_proxies, may) in [(3, Ok(())), (2, Err(Refused::NotAgreed))] {
            let agreed = Agreed {
                on_proxies,
                ..Agreed::default()
            };
            assert_eq!(may_archive(&small, agreed), may);
        }
        for (lost, without_version) in [(1, true), (2, false), (0, false)] {
            assert_eq!(agreed(lost, without_version), Err(Refused::NotAgreed));
        }
        standing.version = Final::Matches {
            number: 3,
            published_at: 0,
        };
        assert_eq!(
            may_archive(
                &standing,
                Agreed {
                    lost: 2,
                    ..Agreed::default()
                }
            ),
            Ok(())
        );
    }
}
