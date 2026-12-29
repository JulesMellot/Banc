//! The originals of the timeline open in Resolve: which files it uses, and
//! what fetching them takes. Only looks. The window shows the size, then has
//! `banc-agent project sync --listed` fetch exactly what was shown.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use banc_proto::local::VolumeState;
use banc_proto::project::valid_name;
use banc_resolve::bridge::{Bridge, Sourced, Sources};
use serde::Serialize;
use serde_json::Value;

use crate::presence::team_library;
use crate::versions::{is_synchronized, linked, reason};

/// What this needs from the workstation, replaced in tests.
pub trait Desk {
    fn bridge(&mut self) -> &mut dyn Bridge;
    /// Where these paths of Resolve stand (`banc_agent::project::originals`).
    /// The error is a code of the interface text.
    fn plan(&mut self, volume: &Path, name: &str, paths: &[String]) -> Result<Value, String>;
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Found {
        timeline: String,
        /// Titles and generators, which have no file.
        generated: usize,
        /// Compound and multicam clips that Banc cannot look into, by name.
        unopened: Vec<String>,
        plan: Value,
    },
    /// Like those of `banc-session open`.
    Blocked {
        reason: &'static str,
        detail: Vec<String>,
    },
}

fn blocked(reason: &'static str) -> Answer {
    let detail = Vec::new();
    Answer::Blocked { reason, detail }
}

/// With its disk unplugged, a project is not one that is not here.
pub fn unplugged(volume: VolumeState) -> Option<Answer> {
    (volume == VolumeState::Missing).then(|| Answer::Blocked {
        reason: "error",
        detail: vec!["volume_missing".to_owned()],
    })
}

pub fn answer(desk: &mut dyn Desk, volume: &Path, name: &str) -> Answer {
    // The error is what blocks.
    look(desk, volume, name).unwrap_or_else(|blocked| blocked)
}

fn look(desk: &mut dyn Desk, volume: &Path, name: &str) -> Result<Answer, Answer> {
    // The name is a folder here.
    let folder = valid_name(name).then(|| volume.join(name));
    let folder = folder.filter(|folder| is_synchronized(folder));
    let folder = folder.ok_or_else(|| blocked("not_synchronized"))?;
    let project = linked(&folder).ok_or_else(|| blocked("never_opened"))?;
    let wanted = Sources {
        library: team_library(),
        project: project.id,
    };
    let sourced = desk.bridge().sources(&wanted);
    let timeline = match sourced.map_err(|error| blocked(reason(&error)))? {
        Sourced::Timeline(timeline) => timeline,
        Sourced::NoTimeline => return Err(blocked("no_timeline")),
        Sourced::OtherLibrary => return Err(blocked("library_not_selected")),
        Sourced::OtherProject => return Err(blocked("other_project")),
    };
    let plan = desk
        .plan(volume, name, &timeline.paths)
        .map_err(|code| Answer::Blocked {
            reason: "error",
            detail: vec![code],
        })?;
    Ok(Answer::Found {
        timeline: timeline.name,
        generated: timeline.generated,
        unopened: timeline.unopened,
        plan,
    })
}

/// This workstation.
pub struct Workstation<B> {
    pub socket: PathBuf,
    /// `banc-agent`, run as the user.
    pub agent: PathBuf,
    pub bridge: B,
}

impl<B: Bridge> Desk for Workstation<B> {
    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }

    fn plan(&mut self, volume: &Path, name: &str, paths: &[String]) -> Result<Value, String> {
        let input = serde_json::json!(paths);
        let (agent, socket) = (&self.agent, &self.socket);
        run_listed(agent, socket, "originals", volume, name, &input, "plan")
    }
}

/// Runs `banc-agent project <command>`, which reads a list and gives its
/// answer in the field `wanted`. The error is a code of the interface text.
pub(crate) fn run_listed(
    agent: &Path,
    socket: &Path,
    command: &str,
    volume: &Path,
    name: &str,
    input: &Value,
    wanted: &str,
) -> Result<Value, String> {
    let mut program = Command::new(agent);
    program
        .arg("--socket")
        .arg(socket)
        .args(["project", command, "--volume"])
        .arg(volume)
        .args(["--", name])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    banc_platform::process::without_console(&mut program);
    let mut child = program.spawn().map_err(|_| "agent_missing".to_owned())?;
    // On the standard input: a timeline can use thousands of clips. The
    // program reads all of it before it writes.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.to_string().as_bytes());
    }
    let mut output = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_end(&mut output);
    }
    let _ = child.wait();
    read(&output, wanted)
}

pub(crate) fn read(output: &[u8], wanted: &str) -> Result<Value, String> {
    let mut answer: Value =
        serde_json::from_slice(output).map_err(|_| "agent_unreachable".to_owned())?;
    if let Some(code) = answer["code"].as_str() {
        return Err(code.to_owned());
    }
    match answer[wanted].take() {
        Value::Null => Err("bad_request".to_owned()),
        found => Ok(found),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use banc_resolve::bridge::TrackKind;
    use banc_resolve::fake::{FakeBridge, Fault, Item, Timeline};
    use serde_json::json;

    use super::*;

    const RUSH: &str = r"B:\Film\Rushes\A001.mov";

    struct Fake {
        bridge: FakeBridge,
        asked: Vec<String>,
        error: Option<&'static str>,
        dir: tempfile::TempDir,
    }

    impl Desk for Fake {
        fn bridge(&mut self) -> &mut dyn Bridge {
            &mut self.bridge
        }

        fn plan(&mut self, _: &Path, name: &str, paths: &[String]) -> Result<Value, String> {
            assert_eq!(name, "Film");
            self.asked = paths.to_vec();
            self.error
                .map_or(Ok(json!({ "bytes": 5 })), |code| Err(code.to_owned()))
        }
    }

    impl Fake {
        /// A project opened from Banc, that shows a timeline.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let private = dir.path().join("Film/.banc");
            fs::create_dir_all(&private).unwrap();
            fs::write(private.join("index.json"), b"{}").unwrap();
            let record = br#"{"id":"p1","name":"Film","shared":true}"#;
            fs::write(private.join("resolve.json"), record).unwrap();
            let mut bridge = FakeBridge::default();
            let project = bridge.world.open_new("p1", "Film");
            project.root.add_clip("c1", "A001.mov", Some(RUSH));
            project.root.add_clip("c2", "Multicam", None);
            let item = |clip: Option<&str>| Item {
                track: TrackKind::Video,
                track_index: 1,
                start: 0,
                end: 24,
                source_start: None,
                source_end: None,
                clip: clip.map(str::to_owned),
            };
            project.timelines.push(Timeline {
                id: "t1".to_owned(),
                name: "Montage".to_owned(),
                items: vec![item(Some("c1")), item(None), item(Some("c2"))],
            });
            project.current_timeline = Some("t1".to_owned());
            Self {
                bridge,
                asked: Vec::new(),
                error: None,
                dir,
            }
        }

        fn answer(&mut self, name: &str) -> Answer {
            let volume = self.dir.path().to_owned();
            answer(self, &volume, name)
        }
    }

    #[test]
    fn the_files_and_what_banc_cannot_see() {
        let mut fake = Fake::new();
        let before = fake.bridge.world.clone();
        let expected = Answer::Found {
            timeline: "Montage".to_owned(),
            generated: 1,
            unopened: vec!["Multicam".to_owned()],
            plan: json!({ "bytes": 5 }),
        };
        assert_eq!(fake.answer("Film"), expected);
        assert_eq!(fake.asked, [RUSH]);
        assert_eq!(fake.bridge.world, before);
    }

    #[test]
    fn only_the_project_linked_to_the_folder() {
        let mut fake = Fake::new();
        assert_eq!(fake.answer("../Film"), blocked("not_synchronized"));
        assert_eq!(fake.answer("Pub"), blocked("not_synchronized"));
        assert_eq!(fake.bridge.calls, 0);

        // Same name, another project.
        fake.bridge.world.open_new("p2", "Film");
        assert_eq!(fake.answer("Film"), blocked("other_project"));
        fake.bridge.world.current_project = Some("p1".to_owned());
        fake.bridge.world.projects[0].current_timeline = None;
        assert_eq!(fake.answer("Film"), blocked("no_timeline"));
        fake.bridge.world.database.name = "autre".to_owned();
        assert_eq!(fake.answer("Film"), blocked("library_not_selected"));
        fake.bridge.world.fault = Some(Fault::Closed);
        assert_eq!(fake.answer("Film"), blocked("resolve_needed"));
        assert_eq!(fake.asked, [""; 0]);

        fs::remove_file(fake.dir.path().join("Film/.banc/resolve.json")).unwrap();
        assert_eq!(fake.answer("Film"), blocked("never_opened"));
    }

    #[test]
    fn an_unplugged_disk_is_said() {
        let expected = Answer::Blocked {
            reason: "error",
            detail: vec!["volume_missing".to_owned()],
        };
        assert_eq!(unplugged(VolumeState::Missing), Some(expected));
        for other in [
            VolumeState::Ready,
            VolumeState::Absent,
            VolumeState::Unknown,
        ] {
            assert_eq!(unplugged(other), None);
        }
    }

    #[test]
    fn a_failure_keeps_its_code() {
        let mut fake = Fake::new();
        fake.error = Some("server_unreachable");
        let expected = Answer::Blocked {
            reason: "error",
            detail: vec!["server_unreachable".to_owned()],
        };
        assert_eq!(fake.answer("Film"), expected);

        let error = br#"{"type":"error","code":"volume_missing","message":"x"}"#;
        assert_eq!(read(error, "plan").unwrap_err(), "volume_missing");
        assert_eq!(read(b"", "plan").unwrap_err(), "agent_unreachable");
        assert_eq!(
            read(br#"{"type":"new"}"#, "plan").unwrap_err(),
            "bad_request"
        );
        let plan = br#"{"type":"originals","plan":{"bytes":1}}"#;
        assert_eq!(read(plan, "plan").unwrap(), json!({ "bytes": 1 }));
    }
}
