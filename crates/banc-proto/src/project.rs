//! Shared projects: a list of files every machine of the team sees at the
//! same relative path.
//!
//! These are data, never commands. A path received from the server is checked
//! with [`valid_path`] before it touches the disk.

use serde::{Deserialize, Serialize};

use crate::hash::Hash;

/// Longest relative path, in bytes: a full page fits in a control frame.
pub const MAX_PATH: usize = 512;
/// Longest project name or path segment, in bytes.
pub const MAX_NAME: usize = 200;
/// The folders Banc creates in every project (section 4 of the plan).
pub const FOLDERS: [&str; 5] = ["Rushes", "Audio", "Graphics", "Media", "Exports"];
/// Local metadata of a project, never published.
pub const LOCAL_DIR: &str = ".banc";
/// In [`LOCAL_DIR`], how the last synchronization went, for the window.
pub const LAST_SYNC: &str = "last.json";
/// In [`LOCAL_DIR`], what the workstation knows of the project. A project
/// folder without it was never synchronized here.
pub const INDEX: &str = "index.json";
/// In [`LOCAL_DIR`], the reports of the cards copied here, and the files
/// being copied.
pub const INGESTS: &str = "ingest";
/// Longest comment of a version, in characters.
pub const MAX_COMMENT: usize = 500;
/// Versions per page: with the longest comments, a page still fits in a
/// control frame.
pub const VERSIONS_PAGE: usize = 16;

/// How a file is distributed and whether it may change (section 5 of the
/// plan). It follows from the path, so that nobody has to choose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Camera rushes: on demand, never modified.
    Original,
    /// Proxies: automatic, never modified.
    Proxy,
    /// Sound, graphics, added videos: automatic, with revisions.
    Media,
    /// Renders: on demand, never modified.
    Export,
}

impl Class {
    pub fn of(path: &str) -> Self {
        let mut folders = path.split('/');
        let file = folders.next_back();
        debug_assert!(file.is_some());
        let Some(first) = folders.next() else {
            return Self::Media;
        };
        if first.eq_ignore_ascii_case("Rushes") {
            if folders.any(|folder| folder.eq_ignore_ascii_case("Proxy")) {
                Self::Proxy
            } else {
                Self::Original
            }
        } else if first.eq_ignore_ascii_case("Exports") {
            Self::Export
        } else {
            Self::Media
        }
    }

    /// Fetched by every workstation, without anyone asking.
    pub fn is_automatic(self) -> bool {
        matches!(self, Self::Proxy | Self::Media)
    }

    /// A new content under the same path is a new revision. For the other
    /// classes it is damage.
    pub fn is_mutable(self) -> bool {
        self == Self::Media
    }
}

/// Whether a file or folder name exists as is on the three systems.
pub fn valid_name(name: &str) -> bool {
    const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let numbered = |prefix: &str| {
        stem.get(..3)
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
            && matches!(stem.as_bytes().get(3..), Some([b'1'..=b'9']))
    };
    (1..=MAX_NAME).contains(&name.len())
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !RESERVED.iter().any(|word| stem.eq_ignore_ascii_case(word))
        && !numbered("COM")
        && !numbered("LPT")
}

/// Whether this is a path inside a project, with `/` between names. Refuses
/// absolute paths, `..` and anything hidden, `.banc` included.
pub fn valid_path(path: &str) -> bool {
    path.len() <= MAX_PATH && path.split('/').all(valid_name)
}

/// Whether this can be the comment of a version. Empty is fine.
pub fn valid_comment(comment: &str) -> bool {
    comment.chars().count() <= MAX_COMMENT
        && !comment
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

/// A published `.drp`. It never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub number: u32,
    pub hash: Hash,
    pub size: u64,
    /// Who published it, and from which machine.
    pub user: String,
    pub machine: String,
    pub published_at: i64,
    pub comment: String,
    /// The version it started from, when there is one.
    #[serde(default)]
    pub base: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: i64,
    /// Tells apart two projects of the same number on two servers.
    pub uid: String,
    pub name: String,
    pub files: u64,
    pub bytes: u64,
    /// Files the depot holds.
    pub at_depot: u64,
    pub created_at: i64,
}

/// The current state of a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub path: String,
    pub hash: Hash,
    pub size: u64,
    pub revision: u32,
    /// Position in the project's history, to ask only for what is new.
    pub change: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The projects after this identifier, one page.
    List {
        after: i64,
    },
    Create {
        name: String,
    },
    /// The files changed after this position, one page.
    Files {
        project: i64,
        after: i64,
    },
    /// Gives a path the content of a file this machine has announced.
    /// `base` is the revision the machine had, 0 for a path new to it.
    Commit {
        project: i64,
        path: String,
        hash: Hash,
        base: u32,
    },
    /// Keeps a `.drp` this machine has announced, under the next number.
    /// `base` is the version it started from, when there is one. The exact
    /// same request again answers with the version it already made.
    PublishVersion {
        project: i64,
        hash: Hash,
        #[serde(default)]
        base: Option<u32>,
        #[serde(default)]
        comment: String,
    },
    /// The versions before this number, newest first, one page. Without a
    /// number, from the newest.
    Versions {
        project: i64,
        #[serde(default)]
        before: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    UnknownProject,
    BadName,
    NameTaken,
    /// The machine has not announced this content.
    NotAnnounced,
    /// The path belongs to a class that never changes, and holds another
    /// content.
    Immutable,
    NotAllowed,
    BadComment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Projects {
        projects: Vec<Project>,
    },
    Created {
        project: Project,
    },
    /// `latest` is the last position of the project's history.
    Files {
        files: Vec<ProjectFile>,
        latest: i64,
    },
    /// Where the content went. Another path than the one asked means that
    /// someone else published first: both versions are kept.
    Committed {
        path: String,
        revision: u32,
    },
    Refused {
        reason: Refusal,
    },
    Published {
        version: Version,
    },
    Versions {
        versions: Vec<Version>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_follows_from_the_path() {
        for (path, class) in [
            ("Rushes/D03/CamA/A001.braw", Class::Original),
            ("Rushes/D03/CamA/Proxy/A001.mov", Class::Proxy),
            ("Rushes/D03/Proxy", Class::Original),
            ("rushes/D03/proxy/A001.mov", Class::Proxy),
            ("Audio/music.wav", Class::Media),
            ("Audio/Proxy/music.wav", Class::Media),
            ("notes.txt", Class::Media),
            ("Exports/v1.mov", Class::Export),
        ] {
            assert_eq!(Class::of(path), class, "{path}");
        }
        assert!(Class::Proxy.is_automatic() && !Class::Proxy.is_mutable());
        assert!(!Class::Original.is_automatic() && !Class::Export.is_automatic());
        assert!(Class::Media.is_automatic() && Class::Media.is_mutable());
    }

    #[test]
    fn paths_that_leave_the_project_or_a_system_are_refused() {
        for path in [
            "Audio/Été à Paris (Paul, 11-11).wav",
            "Rushes/D01/CamA/COM10.mov",
            "Media/console.mov",
        ] {
            assert!(valid_path(path), "{path}");
        }
        let long = "a".repeat(MAX_NAME + 1);
        let deep = "abcd/".repeat(MAX_PATH / 5) + "abcd";
        for path in [
            "",
            "/etc/passwd",
            "../secret",
            "Audio/../../secret",
            "Audio//a.wav",
            "Audio/",
            r"Audio\a.wav",
            "C:/a.wav",
            ".banc/index.json",
            "Audio/.DS_Store",
            "Audio/what?.wav",
            "Audio/a.wav ",
            "Audio/a.",
            "Audio/nul.wav",
            "Audio/com1.wav",
            "Audio/a\nb.wav",
            &long,
            &deep,
        ] {
            assert!(!valid_path(path), "{path}");
        }
    }

    #[test]
    fn a_full_page_of_the_longest_paths_fits_in_a_frame() {
        let file = ProjectFile {
            path: "é".repeat(MAX_PATH / 2),
            hash: Hash::of(b"x"),
            size: u64::MAX,
            revision: u32::MAX,
            change: i64::MAX,
        };
        let reply = Reply::Files {
            files: vec![file; crate::services::PAGE],
            latest: i64::MAX,
        };
        let project = Project {
            id: i64::MAX,
            uid: "f".repeat(32),
            name: "é".repeat(MAX_NAME / 2),
            files: u64::MAX,
            bytes: u64::MAX,
            at_depot: u64::MAX,
            created_at: i64::MAX,
        };
        let projects = Reply::Projects {
            projects: vec![project; crate::services::PAGE],
        };
        let name = "🎬".repeat(crate::enroll::MAX_NAME_LEN);
        let version = Version {
            number: u32::MAX,
            hash: Hash::of(b"x"),
            size: u64::MAX,
            user: name.clone(),
            machine: name,
            published_at: i64::MAX,
            comment: "🎬".repeat(MAX_COMMENT),
            base: Some(u32::MAX),
        };
        let versions = Reply::Versions {
            versions: vec![version; VERSIONS_PAGE],
        };
        for reply in [reply, projects, versions] {
            let json = serde_json::to_vec(&crate::services::Reply::Project { reply }).unwrap();
            assert!(json.len() < 60 * 1024, "{}", json.len());
        }
    }

    #[test]
    fn an_older_peer_refuses_the_version_requests() {
        #[derive(Debug, Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum OldRequest {
            Create { name: String },
        }
        let create = Request::Create {
            name: "Film".to_owned(),
        };
        let json = serde_json::to_string(&create).unwrap();
        let OldRequest::Create { name } = serde_json::from_str(&json).unwrap();
        assert_eq!(name, "Film");
        for request in [
            Request::Versions {
                project: 1,
                before: None,
            },
            Request::PublishVersion {
                project: 1,
                hash: Hash::of(b"x"),
                base: Some(2),
                comment: String::new(),
            },
        ] {
            let json = serde_json::to_string(&request).unwrap();
            assert!(serde_json::from_str::<OldRequest>(&json).is_err());
        }
    }

    #[test]
    fn comments() {
        assert!(valid_comment("") && valid_comment("Montage validé\n\tà étalonner"));
        assert!(valid_comment(&"é".repeat(MAX_COMMENT)));
        assert!(!valid_comment(&"é".repeat(MAX_COMMENT + 1)));
        assert!(!valid_comment("a\0b"));
    }
}
