use banc_proto::keys::{Fingerprint, SecretKey};
use banc_proto::local::{Connection, Enrollment};
use banc_proto::machine::{Inventory, MachineRole, PersonRole, ResolveInstall};
use banc_proto::packages::{PackageReport, PackageState, WorkstationReport};
use banc_proto::project::Presence;
use banc_proto::switchover::Standing;
use banc_proto::template::{Color, ColorManagement, FrameRate, ProxyFormat};
use banc_resolve::bridge::{Database, DatabaseKind};
use banc_resolve::fake::{FakeBridge, Fault, World};

use super::*;

const PROVISIONAL: &str = "Film (3f2a9c1b)";

/// A workstation where everything is right, Resolve closed. Time only goes
/// by in the pauses.
struct Fake {
    status: AgentStatus,
    /// What the synchronizations answer, then all is well.
    syncs: Vec<Result<Synced, String>>,
    /// Files freed here, until someone asks for them.
    freed: usize,
    /// Nothing of the project is kept here. `Some(n)`: chosen after `n`
    /// synchronizations.
    offloaded: Option<usize>,
    synced: usize,
    answer: Missing,
    running: bool,
    starts: usize,
    start_fails: bool,
    /// Resolve appears this long after its start, and answers that long
    /// after.
    appears: Duration,
    ready: Duration,
    started_at: Option<Duration>,
    /// Fault of the bridge until Resolve is ready.
    until_ready: Fault,
    settings_pending: bool,
    library_answers: bool,
    bridge: FakeBridge,
    link: Option<ResolveProject>,
    /// Someone else creates the project until then.
    creating_until: Duration,
    /// What someone else records just before this machine does.
    linked_first: Option<ResolveProject>,
    /// The server does not answer the next records.
    deaf: bool,
    template: Option<Template>,
    /// The project was archived, and this is its last version: the server
    /// gives this hash, and the team this file.
    version: Option<(Hash, Vec<u8>)>,
    /// Whether the team has the project, and what happens to someone who
    /// creates it.
    unknown: bool,
    creation: Creation,
    /// Files of the project.
    files: u64,
    /// Who else has the project open. `None`: an older server.
    others: Option<Vec<(i64, &'static str)>>,
    told: Vec<Option<String>>,
    clock: Duration,
    said: Vec<State>,
    dir: tempfile::TempDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Creation {
    Done,
    /// It is, and nobody hears of it.
    Unheard,
    /// Someone was faster.
    Taken,
}

fn resolve(id: &str, name: &str) -> ResolveProject {
    ResolveProject {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

fn version(hash: Hash) -> Version {
    Version {
        number: 12,
        hash,
        size: 1,
        user: "Paul".to_owned(),
        machine: "Station".to_owned(),
        published_at: 0,
        comment: String::new(),
        base: Some(11),
    }
}

fn workstation() -> Fake {
    Fake {
        status: AgentStatus {
            version: "0".to_owned(),
            enrollment: Some(Enrollment {
                server: "https://banc.example.com".to_owned(),
                machine_id: 1,
                name: "Station".to_owned(),
                machine_role: MachineRole::Workstation,
                person_role: PersonRole::Editor,
                admin_fingerprint: Fingerprint::of(&SecretKey::from_bytes(&[1; 32]).public()),
                connection: Connection::Connected,
            }),
            inventory: Inventory {
                resolve: Some(ResolveInstall {
                    edition: None,
                    version: "21.1".to_owned(),
                }),
                ..Inventory::default()
            },
            packages: None,
            update: None,
            tunnel: TunnelState::Open,
            latency_ms: None,
            ways: None,
            to_depot: None,
            volume: banc_proto::local::VolumeStatus::default(),
        },
        syncs: Vec::new(),
        freed: 0,
        offloaded: None,
        synced: 0,
        answer: Missing::Ask,
        running: false,
        starts: 0,
        start_fails: false,
        appears: Duration::from_secs(5),
        ready: Duration::from_secs(30),
        started_at: None,
        until_ready: Fault::ScriptingDisabled,
        settings_pending: false,
        library_answers: true,
        bridge: FakeBridge::default(),
        link: None,
        creating_until: Duration::ZERO,
        linked_first: None,
        deaf: false,
        template: Some(Template {
            width: 3840,
            height: 2160,
            frame_rate: FrameRate::F25,
            color: ColorManagement::DavinciYrgb,
            proxy: ProxyFormat::DnxhrLb,
            details: Color::default(),
            scaling: None,
        }),
        version: None,
        unknown: false,
        creation: Creation::Done,
        files: 0,
        others: Some(Vec::new()),
        told: Vec::new(),
        clock: Duration::ZERO,
        said: Vec::new(),
        dir: tempfile::tempdir().unwrap(),
    }
}

/// The same, with Resolve open and ready.
fn at_work() -> Fake {
    let mut here = workstation();
    here.running = true;
    here
}

impl Fake {
    fn folder(&self) -> PathBuf {
        self.dir.path().join("Film")
    }

    fn project(&self) -> Project {
        Project {
            id: 7,
            uid: "3f2a9c1b0d4e5f60".to_owned(),
            name: "Film".to_owned(),
            title: None,
            files: self.files,
            bytes: 0,
            at_depot: 0,
            created_at: 0,
            archived_at: None,
            erased: false,
            layout: Default::default(),
            on_proxies: 0,
        }
    }

    fn record(&self) -> PathBuf {
        self.folder().join(LOCAL_DIR).join(RESOLVE_PROJECT)
    }

    fn world(&mut self) -> &mut World {
        &mut self.bridge.world
    }

    fn open(&mut self) -> State {
        self.open_with(false)
    }

    fn open_with(&mut self, agreed: bool) -> State {
        let mut said = Vec::new();
        let answer = self.answer;
        let state = open(self, "Film", agreed, answer, &mut |state| said.push(state));
        self.said = said;
        state
    }

    /// Opened without a remark, under this name.
    fn opens(&mut self, name: &str, created: bool) {
        let expected = State::Opened {
            name: name.to_owned(),
            created,
            refused: Vec::new(),
            unchecked: false,
            duplicate: None,
            kept: Vec::new(),
            restored: None,
        };
        assert_eq!(self.open(), expected);
    }

    fn age(&self) -> Duration {
        self.started_at
            .map_or(Duration::MAX, |started| self.clock - started)
    }
}

impl Station for Fake {
    fn status(&mut self) -> Option<AgentStatus> {
        Some(self.status.clone())
    }

    fn find(&mut self, name: &str) -> Result<Project, String> {
        if name != "Film" || self.unknown {
            return Err("project_unknown".to_owned());
        }
        Ok(self.project())
    }

    fn server(&mut self, request: project::Request) -> Result<Reply, String> {
        if let project::Request::Present { resolve, .. } = &request {
            self.told.push(resolve.clone());
        }
        let link = match request {
            project::Request::Create { .. } => {
                assert!(self.unknown, "created twice");
                self.unknown = self.creation == Creation::Taken;
                return match self.creation {
                    Creation::Done => Ok(Reply::Created {
                        project: self.project(),
                    }),
                    Creation::Unheard => Err("server_unreachable".to_owned()),
                    Creation::Taken => Err("project_name_taken".to_owned()),
                };
            }
            project::Request::Present { .. } | project::Request::Presence => {
                let others = self.others.clone();
                let others = others.ok_or_else(|| "server_unreachable".to_owned())?;
                // This workstation too, and someone in another project.
                let all = [(7, 1, "Paul"), (8, 9, "Zoé")]
                    .into_iter()
                    .chain(others.into_iter().map(|(machine, user)| (7, machine, user)));
                let present = all.map(|(project, machine_id, user)| Presence {
                    project,
                    machine_id,
                    user: user.to_owned(),
                    machine: "Station".to_owned(),
                    apart: None,
                });
                return Ok(Reply::Presence {
                    present: present.collect(),
                    older: Vec::new(),
                });
            }
            project::Request::OpenInResolve { project: 7 } => match &self.link {
                Some(project) => ResolveLink::Linked {
                    project: project.clone(),
                },
                None if self.clock < self.creating_until => ResolveLink::Creating {
                    by: "Léa".to_owned(),
                },
                None => match &self.version {
                    Some((hash, _)) => ResolveLink::Restore {
                        version: version(*hash),
                    },
                    None => ResolveLink::Create,
                },
            },
            project::Request::LinkResolve {
                project: 7,
                resolve,
            } => {
                if self.deaf {
                    return Err("server_unreachable".to_owned());
                }
                if let Some(first) = self.linked_first.take() {
                    self.link = Some(first);
                }
                if self.link.as_ref().is_none_or(|link| link.id == resolve.id) {
                    self.link = Some(resolve);
                }
                ResolveLink::Linked {
                    project: self.link.clone().unwrap(),
                }
            }
            other => panic!("{other:?}"),
        };
        let template = self.template;
        Ok(Reply::Resolve { link, template })
    }

    fn sync(
        &mut self,
        name: &str,
        freed: bool,
        _say: &mut dyn FnMut(State),
    ) -> Result<Synced, String> {
        assert_eq!(name, "Film");
        self.synced += 1;
        if freed {
            self.freed = 0;
        }
        if self.syncs.is_empty() {
            return Ok(Synced {
                folder: self.folder(),
                missing: Vec::new(),
                freed: self.freed,
            });
        }
        self.syncs.remove(0)
    }

    fn is_offloaded(&self, _name: &str) -> bool {
        self.offloaded.is_some_and(|after| self.synced >= after)
    }

    fn resolve_running(&mut self) -> Option<bool> {
        self.running |= self.started_at.is_some() && self.age() >= self.appears;
        Some(self.running)
    }

    fn start_resolve(&mut self) -> io::Result<()> {
        assert!(!self.running, "never a second one");
        self.starts += 1;
        self.started_at = Some(self.clock);
        if self.start_fails {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(())
    }

    fn settings_pending(&mut self) -> bool {
        self.settings_pending
    }

    fn library_answers(&mut self) -> bool {
        self.library_answers
    }

    fn local_folders(&mut self) -> io::Result<LocalFolders> {
        Ok(LocalFolders {
            cache: "/local/cache".into(),
            stills: "/local/stills".into(),
        })
    }

    fn bridge(&mut self) -> &mut dyn Bridge {
        if self.started_at.is_some() {
            let ready = self.age() >= self.ready;
            self.bridge.world.fault = (!ready).then_some(self.until_ready);
        }
        &mut self.bridge
    }

    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String> {
        assert!(!to.exists());
        let (known, content) = self.version.as_ref().unwrap();
        assert_eq!(*known, hash);
        if content.is_empty() {
            return Err("server_unreachable".to_owned());
        }
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(to, content).unwrap();
        Ok(())
    }

    fn pause(&mut self, time: Duration) {
        self.clock += time;
        assert!(self.clock < Duration::from_secs(3600), "an endless wait");
    }

    fn now(&mut self) -> Duration {
        self.clock
    }
}

#[test]
fn from_a_closed_resolve_to_a_project_that_is_set_up() {
    let mut here = workstation();
    here.opens("Film", true);
    assert_eq!(here.starts, 1);
    assert_eq!(
        here.said,
        [
            State::Synchronizing { done: 0, total: 0 },
            State::StartingResolve,
            State::Connecting,
            State::Opening,
        ]
    );
    let exports = here.folder().join("Exports");
    let project = &here.world().projects[0];
    assert_eq!(project.name, "Film");
    for (key, value) in [
        ("timelineFrameRate", "25"),
        ("timelineResolutionWidth", "3840"),
        ("colorScienceMode", "davinciYRGB"),
        ("perfCacheClipsLocation", "/local/cache"),
        ("colorGalleryStillsLocation", "/local/stills"),
        ("TargetDir", exports.to_str().unwrap()),
    ] {
        assert_eq!(project.settings[key], value);
    }
    // The team knows it under its final name, and so does this workstation.
    let link = here.link.clone().unwrap();
    assert_eq!(link.name, "Film");
    let record = Record::load(&here.record()).unwrap();
    assert_eq!((record.project, record.shared), (link, true));

    // Later, on the same project.
    here.opens("Film", false);
    assert_eq!((here.starts, here.world().projects.len()), (1, 1));
}

/// A project that was archived, reopened, and that the library no longer has.
fn reopened() -> Fake {
    let mut here = at_work();
    let mut world = World::default();
    let project = world.open_new("old", "Film");
    project
        .root
        .add_clip("c1", "a.mov", Some("/B/Film/Rushes/a.mov"));
    let rate = ("timelineFrameRate".to_owned(), "24".to_owned());
    project.settings.extend([rate]);
    let content = serde_json::to_vec(project).unwrap();
    here.version = Some((Hash::of(&content), content));
    here
}

#[test]
fn an_archived_project_comes_back_from_its_last_version() {
    let mut here = reopened();
    let state = here.open();
    let State::Opened {
        name,
        created,
        restored,
        ..
    } = &state
    else {
        panic!("{state:?}");
    };
    assert_eq!((&**name, *created, *restored), ("Film", false, Some(12)));
    let project = here.world().projects[0].clone();
    assert_eq!(project.name, "Film");
    assert_eq!(project.root.clips.len(), 1, "its content");
    // The template is for a new project.
    assert_eq!(project.settings["timelineFrameRate"], "24");
    assert_eq!(here.link.clone().unwrap(), resolve(&project.id, "Film"));
    let record = Record::load(&here.record()).unwrap();
    assert!(record.shared);
    assert!(!here.folder().join(LOCAL_DIR).join("reopen.drp").exists());
    // From now on, like any other.
    here.opens("Film", false);
    assert_eq!(here.world().projects.len(), 1);
}

#[test]
fn a_reopening_that_was_cut_makes_no_second_copy() {
    // Another project keeps Resolve busy: the person has to agree.
    let mut here = reopened();
    here.world().open_new("other", "Other");
    assert_eq!(here.open(), blocked("project_open"));
    assert_eq!(here.world().projects.len(), 2, "already in the library");
    let state = here.open_with(true);
    assert!(matches!(state, State::Opened { .. }), "{state:?}");
    assert_eq!(here.world().projects.len(), 2);
    assert_eq!(here.world().projects[1].name, "Film");
}

#[test]
fn a_version_that_cannot_be_used_leaves_the_library_alone() {
    let mut here = reopened();
    here.version.as_mut().unwrap().1.clear();
    assert_eq!(here.open(), blocked("version_not_received"));
    let mut here = reopened();
    here.version.as_mut().unwrap().1.push(b' ');
    assert_eq!(here.open(), blocked("version_damaged"));
    let mut here = reopened();
    here.world().no_import = true;
    assert_eq!(here.open(), blocked("not_imported"));
    assert!(here.world().projects.is_empty());
    assert_eq!(here.link, None);
}

#[test]
fn a_project_renamed_in_resolve_is_found() {
    let mut here = at_work();
    here.opens("Film", true);
    let id = here.link.clone().unwrap().id;
    here.world().projects[0].name = "Film v2".to_owned();
    here.world().open_new("other", "Film");
    here.world().current_project = None;
    here.opens("Film v2", false);
    assert_eq!(here.link, Some(resolve(&id, "Film v2")), "the team knows");
    assert_eq!(here.world().current_project, Some(id));
}

#[test]
fn a_project_with_the_same_name_is_left_alone() {
    let mut here = at_work();
    here.world().open_new("other", "Film");
    here.world().current_project = None;
    let before = here.world().projects[0].clone();
    here.opens(PROVISIONAL, true);
    assert_eq!(here.world().projects[0], before);
}

#[test]
fn two_people_at_the_same_time() {
    // The second one waits, then opens the project of the first.
    let mut here = at_work();
    here.creating_until = Duration::from_secs(10);
    here.world().open_new("theirs", PROVISIONAL);
    here.world().current_project = None;
    here.opens("Film", false);
    let by = "Léa".to_owned();
    assert!(here.said.contains(&State::Waiting { by: by.clone() }));
    assert_eq!(here.world().projects.len(), 1);

    // The first one takes too long.
    let mut here = at_work();
    here.creating_until = Duration::MAX;
    assert_eq!(here.open(), blocked_by("being_created", by));
    assert_eq!(here.bridge.calls, 1, "only the library was looked at");
}

#[test]
fn a_project_created_twice_loses_nothing() {
    let mut here = at_work();
    // Theirs appears in the library once ours is created.
    here.linked_first = Some(resolve("theirs", "Film"));
    here.world().open_new("theirs", "Film");
    here.world().current_project = None;
    let state = here.open();
    let expected = State::Opened {
        name: "Film".to_owned(),
        created: false,
        refused: Vec::new(),
        unchecked: false,
        duplicate: Some(PROVISIONAL.to_owned()),
        kept: Vec::new(),
        restored: None,
    };
    assert_eq!(state, expected);
    let world = here.world();
    assert_eq!(world.current_project.as_deref(), Some("theirs"));
    assert_eq!(world.projects.len(), 2, "both are kept");
    let record = Record::load(&here.record()).unwrap();
    assert_eq!(record.project.id, "theirs");
}

#[test]
fn a_creation_the_server_did_not_hear_of_is_not_done_twice() {
    let mut here = at_work();
    here.deaf = true;
    assert_eq!(here.open(), blocked_by("not_shared", "server_unreachable"));
    let id = here.world().projects[0].id.clone();
    let record = Record::load(&here.record()).unwrap();
    assert!(!record.shared);

    // Even if someone renamed it meanwhile.
    here.deaf = false;
    here.world().projects[0].name = "Autre".to_owned();
    here.world().current_project = None;
    here.opens("Autre", false);
    assert_eq!(here.world().projects.len(), 1);
    assert_eq!(here.link, Some(resolve(&id, "Autre")));

    // Lost with the disk of this workstation: the name is enough.
    let mut here = at_work();
    here.deaf = true;
    here.open();
    here.deaf = false;
    fs::remove_file(here.record()).unwrap();
    here.opens("Film", false);
    assert_eq!(here.world().projects.len(), 1);
}

#[test]
fn a_project_deleted_in_resolve() {
    let mut here = at_work();
    here.opens("Film", true);
    here.world().projects.clear();
    here.world().current_project = None;
    assert_eq!(here.open(), blocked_by("not_found", "Film"));
    assert!(
        here.world().projects.is_empty(),
        "not created again unasked"
    );
    // The admin says so: the local record does not bring it back.
    here.link = None;
    here.opens("Film", true);

    // Deleted before the server heard of it.
    let mut here = at_work();
    here.deaf = true;
    here.open();
    here.deaf = false;
    here.world().projects.clear();
    here.world().current_project = None;
    here.opens("Film", true);
}

#[test]
fn another_open_project_waits_for_the_person() {
    let mut here = at_work();
    here.world().open_new("p1", "Pub");
    assert_eq!(here.open(), blocked("project_open"));
    here.world().unsaved = true;
    assert_eq!(here.open_with(true), blocked("project_not_saved"));
    let world = here.world();
    assert_eq!(world.current_project.as_deref(), Some("p1"));
    world.unsaved = false;
    assert!(matches!(here.open_with(true), State::Opened { .. }));
}

#[test]
fn nothing_happens_outside_the_library() {
    let local = Database {
        kind: DatabaseKind::Disk,
        name: "Local Database".to_owned(),
        address: None,
    };
    let unsure = Database {
        address: None,
        ..library::wanted()
    };
    for (others, unreachable, reason) in [
        (vec![], false, "library_not_declared"),
        (vec![unsure], false, "library_unrecognized"),
        (vec![library::wanted()], true, "library_not_selected"),
    ] {
        let mut here = at_work();
        here.world().database = local.clone();
        here.world().other_databases = others;
        here.world().library_unreachable = unreachable;
        assert_eq!(here.open(), blocked(reason));
        assert!(here.world().projects.is_empty());
        assert_eq!(here.world().database, local);
    }
    // Declared: opening a project of the team is a reason to go there.
    let mut here = at_work();
    here.world().database = local;
    here.world().other_databases = vec![library::wanted()];
    here.opens("Film", true);
    assert_eq!(here.world().database, library::wanted());
}

#[test]
fn what_the_workstation_lacks_is_said_first() {
    let report = |change: &dyn Fn(&mut WorkstationReport)| {
        let mut report = WorkstationReport::default();
        change(&mut report);
        Some(Box::new(report))
    };
    let mut here = workstation();
    here.status.packages = report(&|report| {
        report.resolve_mismatch = true;
        report.resolve_required = Some("22.0".to_owned());
    });
    assert_eq!(here.open(), blocked_by("resolve_version", "22.0"));

    let mut here = workstation();
    here.status.packages = report(&|report| {
        report.packages.push(PackageReport {
            id: "team-lut".to_owned(),
            version: None,
            state: PackageState::Pending,
            error: None,
            instructions: None,
            required: true,
            found: None,
        });
    });
    assert_eq!(here.open(), blocked_by("packages", "team-lut"));
    assert!(here.said.is_empty());

    let mut here = workstation();
    here.status.inventory.resolve = None;
    assert_eq!(here.open(), blocked("resolve_missing"));
    let mut here = workstation();
    here.status.enrollment.as_mut().unwrap().machine_role = MachineRole::Depot;
    assert_eq!(here.open(), blocked_by("error", "not_enrolled"));
    let mut here = workstation();
    here.status.tunnel = TunnelState::Off;
    assert_eq!(here.open(), blocked("no_library"));
    let mut here = workstation();
    here.status.tunnel = TunnelState::PortTaken;
    assert_eq!(here.open(), blocked_by("library", "port_taken"));
    assert_eq!(here.starts, 0, "Resolve is not started for nothing");
}

#[test]
fn files_come_before_resolve() {
    let mut here = workstation();
    here.syncs = vec![Err("volume_missing".to_owned())];
    assert_eq!(here.open(), blocked_by("error", "volume_missing"));
    here.syncs = vec![Ok(Synced {
        folder: here.folder(),
        missing: vec!["Audio/a.wav".to_owned()],
        freed: 0,
    })];
    assert_eq!(here.open(), blocked_by("files_missing", "Audio/a.wav"));
    assert_eq!(here.starts, 0);

    // The session helper is synchronizing it: this one waits its turn, for a
    // time.
    let syncing = || Err("project_syncing".to_owned());
    here.syncs = vec![syncing(), syncing()];
    here.opens("Film", true);
    here.syncs = (0..1000).map(|_| syncing()).collect();
    assert_eq!(here.open(), blocked_by("error", "project_syncing"));
}

#[test]
fn freed_files_are_announced_before_anything_opens() {
    let mut here = workstation();
    here.freed = 3;
    assert_eq!(here.open(), blocked_by("files_freed", "3"));
    assert_eq!(here.starts, 0);
    here.answer = Missing::Leave;
    here.opens("Film", true);
    assert_eq!(here.freed, 3);

    let mut here = workstation();
    (here.freed, here.answer) = (3, Missing::Fetch);
    here.opens("Film", true);
    assert_eq!(here.freed, 0);
}

#[test]
fn an_offloaded_project_waits_for_a_person_to_come_back() {
    let mut here = workstation();
    here.offloaded = Some(0);
    assert_eq!(here.open(), blocked("project_offloaded"));
    assert_eq!((here.synced, here.starts), (0, 0), "nothing is fetched");

    // The choice changed while the files were coming.
    here.offloaded = Some(1);
    assert_eq!(here.open(), blocked("project_offloaded"));
    assert_eq!((here.synced, here.starts), (1, 0));

    let volume = tempfile::tempdir().unwrap();
    let private = volume.path().join("Film").join(LOCAL_DIR);
    fs::create_dir_all(&private).unwrap();
    assert!(!keeps_nothing(volume.path(), "Film"), "never chosen");
    for (json, nothing) in [
        (r#"{"keep":"nothing","number":3}"#, true),
        (r#"{"keep":"proxies","number":4}"#, false),
        ("{", false),
    ] {
        fs::write(private.join(project::KEEP), json).unwrap();
        assert_eq!(keeps_nothing(volume.path(), "Film"), nothing, "{json}");
    }
}

#[test]
fn a_resolve_that_does_not_come() {
    let mut here = workstation();
    here.start_fails = true;
    assert_eq!(here.open(), blocked("resolve_not_started"));

    let mut here = workstation();
    here.appears = Duration::MAX;
    assert_eq!(here.open(), blocked("resolve_not_started"));
    assert_eq!(here.starts, 1);

    // It is there, and never says a word.
    for (fault, pending, reason) in [
        (Fault::ScriptingDisabled, false, "scripting_disabled"),
        (Fault::ScriptingDisabled, true, "settings_pending"),
        (Fault::Refuses, false, "resolve_busy"),
        (Fault::Hangs, false, "resolve_busy"),
    ] {
        let mut here = workstation();
        here.ready = Duration::MAX;
        here.until_ready = fault;
        here.settings_pending = pending;
        assert_eq!(here.open(), blocked(reason));
        assert_eq!(here.starts, 1);
        assert!(here.clock <= STARTS + POLL);
    }
}

#[test]
fn nothing_is_opened_during_a_render() {
    let mut here = at_work();
    here.world().open_new("p9", "Pub");
    here.world().rendering = Some("theirs".to_owned());
    let before = here.world().clone();
    assert_eq!(here.open(), blocked("resolve_rendering"));
    assert_eq!(here.starts, 0);
    assert_eq!(*here.world(), before);
}

#[test]
fn a_resolve_already_open_that_does_not_answer() {
    for (fault, reason, at_once) in [
        (Fault::Refuses, "resolve_busy", false),
        (Fault::ScriptingDisabled, "scripting_disabled", false),
        // A dialog is open: the call already waited a minute.
        (Fault::Hangs, "resolve_busy", true),
        (Fault::PythonMissing, "python_missing", true),
        (Fault::Closed, "resolve_closed", true),
    ] {
        let mut here = at_work();
        here.world().fault = Some(fault);
        assert_eq!(here.open(), blocked(reason), "{fault:?}");
        assert_eq!(here.clock.is_zero(), at_once, "{fault:?}");
        assert!(here.clock <= ANSWERS + POLL);
        assert_eq!(here.starts, 0);
    }
}

#[test]
fn a_library_that_does_not_answer() {
    let mut here = workstation();
    here.library_answers = false;
    here.status.tunnel = TunnelState::ServerUnreachable;
    assert_eq!(here.open(), blocked_by("library", "server_unreachable"));
    assert_eq!(here.bridge.calls, 0, "Resolve would freeze");
}

#[test]
fn refused_settings_are_listed_and_block_nothing() {
    let mut here = at_work();
    let keys = ["timelineResolutionWidth", "timelineResolutionHeight"];
    here.world().fixed_settings = keys.map(str::to_owned).to_vec();
    let State::Opened { refused, name, .. } = here.open() else {
        panic!("opened expected");
    };
    assert_eq!((refused, name.as_str()), (vec!["resolution"], "Film"));
}

#[test]
fn folders_of_a_colleague_on_another_system() {
    let (cache, stills) = ("perfCacheClipsLocation", "colorGalleryStillsLocation");
    let theirs = r"C:\Users\Public\Banc\";
    for (others, moved) in [
        (Some(vec![]), true),
        (Some(vec![(2, "Léa")]), false),
        // An older server cannot tell: nothing is taken from anyone.
        (None, false),
    ] {
        let mut here = at_work();
        here.link = Some(resolve("p1", "Film"));
        let project = here.world().open_new("p1", "Film");
        for key in [cache, stills] {
            project.settings.insert(key.to_owned(), theirs.to_owned());
        }
        here.others = others.clone();
        let State::Opened { kept, refused, .. } = here.open() else {
            panic!("opened expected");
        };
        assert!(refused.is_empty());
        assert_eq!(kept.contains(&"cache"), !moved, "{others:?}");
        assert!(kept.contains(&"stills"));
        assert_eq!(here.told, [Some("p1".to_owned())]);
        let settings = &here.world().projects[0].settings;
        assert_eq!(settings[stills], theirs);
        assert_eq!(settings[cache] == "/local/cache", moved);
    }
}

#[test]
fn a_project_resolve_does_not_share_says_who_has_it() {
    let mut here = at_work();
    here.link = Some(resolve("p1", "Film"));
    here.world().open_new("p1", "Film").locked = true;
    here.world().current_project = None;
    assert_eq!(here.open(), blocked_by("not_loaded", "Film"));
    here.others = Some(vec![(2, "Léa"), (3, "Léa"), (4, "Anne")]);
    let detail = vec!["Anne".to_owned(), "Léa".to_owned()];
    let reason = "in_use";
    assert_eq!(here.open(), State::Blocked { reason, detail });
    here.others = None;
    assert_eq!(here.open(), blocked_by("not_loaded", "Film"));
    assert!(here.told.is_empty(), "it is not open here");
}

/// The collaboration is off: Resolve shows a dialog, and never answers.
#[test]
fn a_project_open_elsewhere_says_who_has_it() {
    let at_work = || {
        let mut here = at_work();
        here.link = Some(resolve("p1", "Film"));
        here.world().open_new("p1", "Film").in_use = true;
        here.world().current_project = None;
        here
    };
    let mut here = at_work();
    here.others = Some(vec![(2, "Léa")]);
    assert_eq!(here.open(), blocked_by("in_use", "Léa"));
    assert!(here.told.is_empty(), "it is not open here");
    // Nobody is known to have it.
    let mut here = at_work();
    assert_eq!(here.open(), blocked("resolve_busy"));
    // The dialog is still there at the next try.
    assert_eq!(here.open(), blocked("resolve_dialog"));
    here.world().dialog = false;
    here.world().projects[0].in_use = false;
    assert!(matches!(here.open(), State::Opened { .. }));
}

#[test]
fn the_lines_of_a_synchronization() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("here.wav"), b"x").unwrap();
    let issue =
        |path: &str, kind: &str| serde_json::json!({ "path": path, "kind": kind, "detail": "" });
    let done = serde_json::json!({ "type": "done", "report": {
        "folder": dir.path(),
        "published": 0,
        "issues": [
            issue("Audio/a.wav", "failed"),
            // An older version is here, or it could not be published.
            issue("here.wav", "failed"),
            issue("Rushes/b.mov", "damaged"),
            issue("../outside", "failed"),
        ],
    }});
    let progress = r#"{"type":"progress","progress":{"done":1,"total":2,"path":"a"}}"#;
    let output = format!("{progress}\n{done}\n");
    let mut said = Vec::new();
    let synced = read_sync(output.as_bytes(), &mut |state| said.push(state)).unwrap();
    assert_eq!(synced.missing, ["Audio/a.wav"]);
    assert_eq!(synced.folder, dir.path());
    assert_eq!(said, [State::Synchronizing { done: 1, total: 2 }]);

    let error = r#"{"type":"error","code":"volume_missing","message":"x"}"#;
    let mut say = |_| {};
    let failed = read_sync(error.as_bytes(), &mut say);
    assert_eq!(failed, Err("volume_missing".to_owned()));
    assert!(read_sync(&b""[..], &mut say).is_err());
}

#[test]
fn json_for_the_window() {
    let line = |state: &State| serde_json::to_string(state).unwrap();
    assert_eq!(
        line(&blocked_by("packages", "team-lut")),
        r#"{"state":"blocked","reason":"packages","detail":["team-lut"]}"#
    );
    assert_eq!(line(&State::Opening), r#"{"state":"opening"}"#);
    let opened = State::Opened {
        name: "Film".to_owned(),
        created: true,
        refused: vec!["color"],
        unchecked: false,
        duplicate: None,
        kept: vec!["stills"],
        restored: None,
    };
    assert_eq!(
        line(&opened),
        r#"{"state":"opened","name":"Film","created":true,"refused":["color"],"unchecked":false,"duplicate":null,"kept":["stills"],"restored":null}"#
    );
}

#[test]
fn a_change_of_version_holds_people_and_renders() {
    let here = |step, waits_for: Option<&str>| {
        let mut here = workstation();
        here.status.packages = Some(Box::new(WorkstationReport {
            switchover: Some(Standing {
                version: "22.0".to_owned(),
                starts_at: 0,
                step,
                ready: true,
                waits_for: waits_for.map(str::to_owned),
                clock_off: false,
            }),
            ..WorkstationReport::default()
        }));
        here
    };
    for (step, turn, person, alone) in [
        (Step::Planned, None, None, None),
        (
            Step::Closing,
            None,
            Some("switchover_closing"),
            Some("switchover_closing"),
        ),
        (
            Step::BackingUp,
            None,
            Some("switchover_saving"),
            Some("switchover_saving"),
        ),
        // Resolve upgrades the library, and may have a question.
        (Step::Open, None, None, Some("switchover_closing")),
        (Step::Upgrading, None, None, Some("switchover_closing")),
        (
            Step::Upgrading,
            Some("Mac"),
            Some("switchover_turn"),
            Some("switchover_turn"),
        ),
        (Step::Done, None, None, None),
    ] {
        let reason = |gate: Result<(), State>| match gate {
            Err(State::Blocked { reason, .. }) => Some(reason),
            _ => None,
        };
        let mut here = here(step, turn);
        assert_eq!(reason(gate(&mut here).map(|_| ())), person, "{step:?}");
        assert_eq!(reason(gate_alone(&mut here)), alone, "{step:?}, a render");
    }
}

/// The window has nothing to say for a reason without a text.
#[test]
fn every_reason_has_its_text() {
    let texts: serde_json::Value =
        serde_json::from_str(include_str!("../../../ui/src/lib/i18n/fr.json")).unwrap();
    let source = [
        include_str!("open.rs"),
        include_str!("open/existing.rs"),
        include_str!("existing.rs"),
    ]
    .concat();
    let mut reasons = 0;
    for part in source.split("blocked").skip(1) {
        let Some(rest) = part
            .trim_start_matches("_by")
            .strip_prefix('(')
            .and_then(|rest| rest.trim_start().strip_prefix('"'))
        else {
            continue;
        };
        let reason = rest.split('"').next().unwrap();
        // The text is that of the code which goes with it.
        if matches!(reason, "error" | "library") {
            continue;
        }
        let key = format!("open.blocked.{reason}");
        assert!(texts[&key].is_string(), "{key}");
        reasons += 1;
    }
    assert!(reasons > 25, "{reasons}");
    for key in ["packages", "files_missing", "in_use"] {
        assert!(texts[format!("open.blocked.{key}")].is_string());
    }
}

#[path = "open/existing_tests.rs"]
mod begun_without_banc;
