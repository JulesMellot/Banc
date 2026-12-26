use banc_proto::project::{Request, MAX_COMMENT};

use super::*;
use crate::projects::tests::{Team, NOW};

const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;

impl Team {
    fn publish_version(
        &mut self,
        machine: u8,
        content: &[u8],
        base: Option<u32>,
        comment: &str,
    ) -> Reply {
        let hash = self.announce(machine, content);
        let request = Request::PublishVersion {
            project: self.project,
            hash,
            base,
            comment: comment.to_owned(),
        };
        self.ask(machine, request)
    }

    fn published(&mut self, machine: u8, content: &[u8], base: Option<u32>) -> Version {
        match self.publish_version(machine, content, base, " Montage \n") {
            Reply::Published { version } => version,
            other => panic!("{other:?}"),
        }
    }

    fn history(&mut self, before: Option<u32>) -> Vec<Version> {
        let project = self.project;
        // The depot reads them too.
        match self.ask(DEPOT, Request::Versions { project, before }) {
            Reply::Versions { versions } => versions,
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn versions_are_numbered_and_never_replaced() {
    let mut team = Team::new();
    assert_eq!(team.history(None), []);
    let one = team.published(PAUL, b"one", None);
    assert_eq!((one.number, one.base, one.size), (1, None, 3));
    assert_eq!((&*one.user, &*one.comment), ("Paul", "Montage"));
    assert_eq!(one.published_at, NOW);
    // Two people starting from the same version: both are kept.
    let two = team.published(PAUL, b"two", Some(1));
    let three = team.published(LEA, b"three", Some(1));
    assert_eq!((two.number, two.base), (2, Some(1)));
    assert_eq!((three.number, three.base), (3, Some(1)));
    // An old content brought back on purpose is a new version.
    let four = team.published(PAUL, b"one", Some(3));
    assert_eq!((four.number, four.hash), (4, one.hash));
    assert_eq!(team.history(None), [four, three, two, one]);
}

#[test]
fn numbers_belong_to_a_project() {
    let mut team = Team::new();
    team.published(PAUL, b"one", None);
    let name = "Autre".to_owned();
    let Reply::Created { project } = team.ask(
        PAUL,
        Request::Create {
            name,
            template: None,
            layout: Default::default(),
        },
    ) else {
        panic!("project expected");
    };
    team.project = project.id;
    // Version 1 is one of the other project: not a base here.
    let version = team.published(PAUL, b"one", Some(1));
    assert_eq!((version.number, version.base), (1, None));
}

#[test]
fn a_repeated_request_makes_no_duplicate() {
    let mut team = Team::new();
    let one = team.published(PAUL, b"one", None);
    let two = team.published(LEA, b"two", Some(1));
    assert_eq!(team.published(PAUL, b"one", None), one);
    assert_eq!(team.published(LEA, b"two", Some(1)), two);
    // An unknown base is not recorded, and its retry is still recognized.
    let three = team.published(PAUL, b"three", Some(9));
    assert_eq!((three.number, three.base), (3, None));
    assert_eq!(team.published(PAUL, b"three", Some(9)), three);
    assert_eq!(team.history(None).len(), 3);
    // Not the same request: another author, another comment.
    assert_eq!(team.published(LEA, b"one", None).number, 4);
    let reply = team.publish_version(PAUL, b"one", None, "Validé");
    assert!(matches!(reply, Reply::Published { version } if version.number == 5));
}

#[test]
fn history_is_read_by_pages() {
    let mut team = Team::new();
    let total = VERSIONS_PAGE as u32 + 3;
    for number in 0..total {
        team.published(PAUL, &number.to_be_bytes(), None);
    }
    let page = team.history(None);
    assert_eq!((page.len(), page[0].number), (VERSIONS_PAGE, total));
    let rest = team.history(page.last().map(|version| version.number));
    let rest: Vec<u32> = rest.iter().map(|version| version.number).collect();
    assert_eq!(rest, [3, 2, 1]);
    assert_eq!(team.history(Some(1)), []);
}

#[test]
fn refusals() {
    let mut team = Team::new();
    assert_eq!(
        team.publish_version(DEPOT, b"x", None, ""),
        refused(Refusal::NotAllowed)
    );
    for comment in ["x".repeat(MAX_COMMENT + 1), "a\0b".to_owned()] {
        assert_eq!(
            team.publish_version(PAUL, b"x", None, &comment),
            refused(Refusal::BadComment)
        );
    }
    // Announced by another machine only.
    let hash = team.announce(LEA, b"lea");
    let request = Request::PublishVersion {
        project: team.project,
        hash,
        base: None,
        comment: String::new(),
    };
    assert_eq!(team.ask(PAUL, request), refused(Refusal::NotAnnounced));
    assert_eq!(team.history(None), []);

    team.project = 99;
    assert_eq!(
        team.publish_version(PAUL, b"x", None, ""),
        refused(Refusal::UnknownProject)
    );
    let request = Request::Versions {
        project: 99,
        before: None,
    };
    assert_eq!(team.ask(PAUL, request), refused(Refusal::UnknownProject));
}
