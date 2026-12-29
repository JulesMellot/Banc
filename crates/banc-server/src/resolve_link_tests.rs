use banc_proto::project::Request;
use banc_proto::template::{Color, ColorManagement, FrameRate, ProxyFormat};

use super::*;
use crate::projects::tests::{Team, NOW};

const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;

fn resolve(id: &str, name: &str) -> ResolveProject {
    ResolveProject {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

impl Team {
    fn open(&mut self, machine: u8, now: i64) -> ResolveLink {
        let project = self.project;
        match self.ask_at(machine, Request::OpenInResolve { project }, now) {
            Reply::Resolve { link, .. } => link,
            other => panic!("{other:?}"),
        }
    }

    fn link(&mut self, machine: u8, id: &str, name: &str) -> Reply {
        let project = self.project;
        let resolve = resolve(id, name);
        self.ask(machine, Request::LinkResolve { project, resolve })
    }

    fn linked(&mut self, machine: u8, id: &str, name: &str) -> ResolveProject {
        match self.link(machine, id, name) {
            Reply::Resolve {
                link: ResolveLink::Linked { project },
                ..
            } => project,
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn one_machine_at_a_time_creates_the_project() {
    let mut team = Team::new();
    assert_eq!(team.open(PAUL, NOW), ResolveLink::Create);
    let paul = "Paul".to_owned();
    assert_eq!(team.open(LEA, NOW), ResolveLink::Creating { by: paul });
    // Paul tries again: it is still his turn.
    assert_eq!(team.open(PAUL, NOW + 10), ResolveLink::Create);
    // His workstation went away: someone else may.
    assert!(matches!(
        team.open(LEA, NOW + 9 + CREATION),
        ResolveLink::Creating { .. }
    ));
    assert_eq!(team.open(LEA, NOW + 10 + CREATION), ResolveLink::Create);
    assert!(matches!(
        team.open(PAUL, NOW + 11 + CREATION),
        ResolveLink::Creating { .. }
    ));
}

#[test]
fn a_clock_that_goes_back_does_not_keep_the_turn_for_ever() {
    let mut team = Team::new();
    assert_eq!(team.open(PAUL, NOW), ResolveLink::Create);
    assert_eq!(team.open(LEA, NOW - 3600), ResolveLink::Create);
}

#[test]
fn the_first_project_recorded_stays() {
    let mut team = Team::new();
    team.open(PAUL, NOW);
    let first = resolve("r1", "Film (uid-1)");
    assert_eq!(team.linked(PAUL, "r1", "Film (uid-1)"), first);
    // A late one learns which project won, and changes nothing.
    assert_eq!(team.linked(LEA, "r2", "Film"), first);
    let project = first.clone();
    assert_eq!(team.open(LEA, NOW), ResolveLink::Linked { project });
    // Renamed in Resolve, or set up at last.
    assert_eq!(team.linked(LEA, "r1", "Film"), resolve("r1", "Film"));
    let project = resolve("r1", "Film");
    assert_eq!(team.open(PAUL, NOW), ResolveLink::Linked { project });
}

#[test]
fn what_cannot_be_recorded() {
    let mut team = Team::new();
    assert_eq!(team.link(PAUL, "../r1", "Film"), refused(Refusal::BadName));
    assert_eq!(team.link(PAUL, "r1", ""), refused(Refusal::BadName));
    assert_eq!(team.link(DEPOT, "r1", "Film"), refused(Refusal::NotAllowed));
    let project = team.project;
    let open = Request::OpenInResolve { project };
    assert_eq!(team.ask(DEPOT, open), refused(Refusal::NotAllowed));
    let unknown = Request::OpenInResolve { project: 99 };
    assert_eq!(team.ask(PAUL, unknown), refused(Refusal::UnknownProject));

    // One project of Resolve for two projects of Banc.
    team.linked(PAUL, "r1", "Film");
    let create = Request::Create {
        name: "Clip".to_owned(),
        template: None,
        layout: Default::default(),
    };
    let Reply::Created { project } = team.ask(PAUL, create) else {
        panic!("project expected");
    };
    let link = Request::LinkResolve {
        project: project.id,
        resolve: resolve("r1", "Film"),
    };
    assert_eq!(team.ask(PAUL, link), refused(Refusal::NameTaken));
}

#[test]
fn a_project_deleted_in_resolve_can_be_created_again() {
    let mut team = Team::new();
    team.linked(PAUL, "r1", "Film");
    let project = team.project;
    assert_eq!(names(&team.db).unwrap(), [(project, "Film".to_owned())]);
    assert!(forget(&mut team.db, 1, project, NOW).unwrap());
    assert!(!forget(&mut team.db, 1, project, NOW).unwrap());
    assert!(names(&team.db).unwrap().is_empty());
    assert_eq!(team.open(LEA, NOW), ResolveLink::Create);
}

#[test]
fn a_project_keeps_the_settings_it_was_created_with() {
    let mut team = Team::new();
    let hd = Template {
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::F25,
        color: ColorManagement::DavinciYrgb,
        proxy: ProxyFormat::DnxhrLb,
        details: Color::default(),
        scaling: None,
    };
    let save = |team: &mut Team, template: &Template| {
        crate::templates::save(&mut team.db, 1, "Pub", template, NOW)
            .unwrap()
            .unwrap();
    };
    save(&mut team, &hd);
    let Reply::Templates { templates } = team.ask(PAUL, Request::Templates) else {
        panic!("templates expected");
    };
    let mut create = |template| {
        let name = "Clip".to_owned();
        team.ask(
            PAUL,
            Request::Create {
                name,
                template,
                layout: Default::default(),
            },
        )
    };
    assert_eq!(create(Some(99)), refused(Refusal::UnknownTemplate));
    let Reply::Created { project } = create(Some(templates[0].id)) else {
        panic!("project expected");
    };
    save(&mut team, &Template { width: 3840, ..hd });
    let open = Request::OpenInResolve {
        project: project.id,
    };
    let Reply::Resolve { template, .. } = team.ask(PAUL, open) else {
        panic!("link expected");
    };
    assert_eq!(template, Some(hd));
}
