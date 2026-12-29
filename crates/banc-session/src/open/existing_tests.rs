//! The project itself, on the workstation of the opening's tests.

use banc_resolve::fake;
use banc_session::existing::{folder_of, Memory, Stage};

use super::*;
use crate::open::existing::prepare;

impl Fake {
    /// Nobody has the project yet, and its `.drp` is on another disk.
    fn new_comer() -> Self {
        let mut here = at_work();
        here.unknown = true;
        here.write_drp("Montage.drp", "c1");
        // The project of the person, which nothing must touch.
        let local = here.world().open_new("local", "Mon film");
        local.root.add_clip("c1", "a.mov", Some("/disk/a.mov"));
        here.world().current_project = None;
        here
    }

    fn drp(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write_drp(&self, name: &str, clip: &str) {
        let mut project = fake::World::default();
        let project = project.open_new("first", "Mon film");
        project.root.add_clip(clip, "a.mov", Some("/disk/a.mov"));
        fs::write(self.drp(name), serde_json::to_vec(project).unwrap()).unwrap();
    }

    fn wishes(&self) -> PathBuf {
        self.dir.path().join("state/existing.json")
    }

    fn start(&mut self, file: &str) -> Result<String, State> {
        let (file, wishes) = (self.drp(file), self.wishes());
        let ready = prepare(self, "Film", Some(&file), &wishes, false, &mut |_| {});
        ready.map(|(_, project)| project)
    }

    fn go_on(&mut self) -> Result<String, State> {
        let wishes = self.wishes();
        let ready = prepare(self, "Film", None, &wishes, false, &mut |_| {});
        ready.map(|(_, project)| project)
    }

    fn memory(&self) -> Memory {
        Memory::load(&self.folder()).unwrap()
    }

    fn names(&mut self) -> Vec<String> {
        let projects = self.world().projects.iter();
        projects.map(|project| project.name.clone()).collect()
    }
}

#[test]
fn a_drp_becomes_a_project_of_the_team_beside_the_first_one() {
    let mut here = Fake::new_comer();
    let first = here.world().projects[0].clone();
    let id = here.start("Montage.drp").unwrap();
    assert_eq!(here.names(), ["Mon film", "Film"]);
    assert_eq!(here.world().projects[0], first);
    assert_eq!(here.world().projects[1].root.clips.len(), 1);
    assert_eq!(here.link.clone().unwrap().id, id);
    assert_eq!(here.world().current_project.as_ref(), Some(&id));
    let memory = here.memory();
    assert_eq!(
        (memory.stage, &*memory.file),
        (Stage::Choosing, "Montage.drp")
    );
    // The disk of the person may leave.
    fs::remove_file(here.drp("Montage.drp")).unwrap();
    assert_eq!(here.go_on(), Ok(id));
    assert_eq!(here.names().len(), 2);
}

/// What a cut leaves at each step, and the same command again.
#[test]
fn a_cut_never_makes_a_second_project() {
    // The server created the project, and nobody heard of it.
    let mut here = Fake::new_comer();
    here.creation = Creation::Unheard;
    let error = |code: &str| Err(blocked_by("error", code));
    assert_eq!(here.start("Montage.drp"), error("server_unreachable"));
    here.start("Montage.drp").unwrap();
    assert_eq!(here.names(), ["Mon film", "Film"]);

    // Created, and not synchronized.
    let mut here = Fake::new_comer();
    here.syncs = vec![Err("server_unreachable".to_owned())];
    assert_eq!(here.start("Montage.drp"), error("server_unreachable"));
    assert_eq!(here.names(), ["Mon film"]);
    here.start("Montage.drp").unwrap();
    assert_eq!(here.names(), ["Mon film", "Film"]);

    // Imported, and the team does not know it.
    let mut here = Fake::new_comer();
    here.deaf = true;
    assert!(here.start("Montage.drp").is_err());
    assert_eq!(here.names(), ["Mon film", PROVISIONAL]);
    here.deaf = false;
    // Without what this workstation remembers of Resolve, too.
    fs::remove_file(here.record()).unwrap();
    here.start("Montage.drp").unwrap();
    assert_eq!(here.names(), ["Mon film", "Film"]);
    assert_eq!(here.world().projects[1].root.clips.len(), 1);

    // Linked, and this workstation did not write that it is over.
    let mut memory = here.memory();
    memory.stage = Stage::Importing;
    memory.save(&here.folder()).unwrap();
    here.go_on().unwrap();
    assert_eq!(here.names(), ["Mon film", "Film"]);
    assert_eq!(here.memory().stage, Stage::Choosing);
}

#[test]
fn a_project_of_someone_else_is_left_alone() {
    // The name is taken, by a project that has files or not.
    for files in [0, 3] {
        let mut here = Fake::new_comer();
        (here.unknown, here.files) = (false, files);
        let taken = Err(blocked_by("existing_name_taken", "Film"));
        assert_eq!(here.start("Montage.drp"), taken);
        assert_eq!(here.names(), ["Mon film"]);
        assert!(!folder_of(&here.folder()).exists());
    }
    // Two people at the same moment: one creates it, the other learns it.
    let mut here = Fake::new_comer();
    here.creation = Creation::Taken;
    let taken = Err(blocked_by("existing_name_taken", "Film"));
    assert_eq!(here.start("Montage.drp"), taken);
    here.unknown = false;
    assert_eq!(here.start("Montage.drp"), taken);
    assert_eq!(here.names(), ["Mon film"]);

    // Someone opened the new project from Banc before the import.
    let mut here = Fake::new_comer();
    here.link = Some(resolve("theirs", "Film"));
    let taken = Err(blocked_by("existing_taken", "Film"));
    assert_eq!(here.start("Montage.drp"), taken);
    assert_eq!(here.names(), ["Mon film"]);
}

#[test]
fn nothing_is_created_for_a_library_that_is_not_joined() {
    let mut here = Fake::new_comer();
    here.world().database = Database {
        kind: DatabaseKind::Disk,
        name: "Local".to_owned(),
        address: None,
    };
    let blocked = here.start("Montage.drp");
    assert_eq!(blocked, Err(super::blocked("library_not_declared")));
    assert!(here.unknown);
    // Nor for a file that is not one.
    let mut here = Fake::new_comer();
    fs::write(here.drp("Montage.drp"), b"PK\x03\x04 cut").unwrap();
    let damaged = Err(blocked_by("existing_damaged", "Montage.drp"));
    assert_eq!(here.start("Montage.drp"), damaged);
    assert!(here.unknown);
}

#[test]
fn a_file_that_resolve_refuses_gives_its_place_to_another() {
    let mut here = Fake::new_comer();
    fs::write(here.drp("bad.drp"), b"not a project").unwrap();
    let refused = Err(blocked_by("existing_not_imported", "bad.drp"));
    assert_eq!(here.start("bad.drp"), refused);
    assert_eq!(here.names(), ["Mon film"]);
    here.start("Montage.drp").unwrap();
    assert_eq!(here.names(), ["Mon film", "Film"]);
}

#[test]
fn another_file_never_takes_the_place_of_a_project_that_is_there() {
    let mut here = Fake::new_comer();
    here.deaf = true;
    assert!(here.start("Montage.drp").is_err());
    here.write_drp("Autre.drp", "c2");
    here.deaf = false;
    let other = Err(blocked_by("existing_other_file", "Montage.drp"));
    assert_eq!(here.start("Autre.drp"), other);
    here.start("Montage.drp").unwrap();
    assert_eq!(here.names(), ["Mon film", "Film"]);
}

#[test]
fn a_project_that_did_not_come_this_way_is_not_one_to_go_on_with() {
    let mut here = at_work();
    here.opens("Film", true);
    assert_eq!(here.go_on(), Err(blocked("existing_unknown")));
}
