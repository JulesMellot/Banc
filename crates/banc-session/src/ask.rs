//! Asks the team's queue to render a timeline of the open project
//! (`docs/render-queue.md`). What the workstation can see to be missing is
//! said here, before anyone waits for the render.

use std::path::Path;

use banc_proto::local::{Request, Response, VolumeState};
use banc_proto::project::valid_name;
use banc_proto::render::{self, missing_names, Order, Refusal, Reply};
use banc_resolve::renders::{Look, Looked};
use banc_resolve::rushes::Place;
use serde::Serialize;

use crate::jobs::Originals;
use crate::presence::team_library;
use crate::versions::{self, is_synchronized, linked, reason, Step, Workstation};

/// What the person chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    pub timeline: String,
    pub preset: String,
    /// In Unix seconds. Without it, as soon as a machine is free.
    pub not_before: Option<i64>,
    /// Only on this workstation.
    pub own_only: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Choice {
        timelines: Vec<String>,
        /// The one that is open.
        current: Option<String>,
        presets: Vec<String>,
    },
    Asked {
        job: i64,
        version: u32,
    },
    /// Like those of `banc-session open`.
    Blocked {
        reason: &'static str,
        detail: Vec<String>,
    },
}

/// What this needs from the workstation, replaced in tests. The errors are
/// codes of the interface text.
pub trait Desk: versions::Desk {
    fn originals(
        &mut self,
        volume: &Path,
        name: &str,
        paths: &[String],
    ) -> Result<Originals, String>;
    fn queue(&mut self, request: render::Request) -> Result<Reply, String>;
}

fn blocked(reason: &'static str) -> Answer {
    let detail = Vec::new();
    Answer::Blocked { reason, detail }
}

fn missing<S: AsRef<str>>(reason: &'static str, names: impl IntoIterator<Item = S>) -> Answer {
    let detail = missing_names(names);
    Answer::Blocked { reason, detail }
}

fn error(code: impl Into<String>) -> Answer {
    let detail = vec![code.into()];
    Answer::Blocked {
        reason: "error",
        detail,
    }
}

/// With its disk unplugged, a project is not one that is not here.
pub fn unplugged(volume: VolumeState) -> Option<Answer> {
    (volume == VolumeState::Missing).then(|| error("volume_missing"))
}

pub fn answer(desk: &mut dyn Desk, volume: &Path, name: &str, wish: Option<Wish>) -> Answer {
    // The error is what blocks.
    ask(desk, volume, name, wish).unwrap_or_else(|blocked| blocked)
}

fn ask(
    desk: &mut dyn Desk,
    volume: &Path,
    name: &str,
    wish: Option<Wish>,
) -> Result<Answer, Answer> {
    // The name is a folder here.
    let folder = valid_name(name).then(|| volume.join(name));
    let folder = folder.filter(|folder| is_synchronized(folder));
    let folder = folder.ok_or_else(|| blocked("not_synchronized"))?;
    let project = linked(&folder).ok_or_else(|| blocked("never_opened"))?;
    let looked = desk.bridge().look_at_renders(&Look {
        place: Place {
            library: team_library(),
            project: project.id,
        },
        timeline: wish.as_ref().map(|wish| wish.timeline.clone()),
    });
    let found = match looked.map_err(|error| blocked(reason(&error)))? {
        Looked::Found(found) => found,
        Looked::OtherLibrary => return Err(blocked("library_not_selected")),
        Looked::OtherProject => return Err(blocked("other_project")),
    };
    let Some(wish) = wish else {
        return Ok(Answer::Choice {
            timelines: found.timelines,
            current: found.current,
            presets: found.presets,
        });
    };
    if !found.presets.contains(&wish.preset) {
        return Err(missing("preset_missing", [&wish.preset]));
    }
    // Two timelines may have the same name: nobody could tell them apart.
    let sources = found
        .sources
        .ok_or_else(|| missing("timeline_missing", [&wish.timeline]))?;
    let originals = desk.originals(volume, name, &sources).map_err(error)?;
    // The machine that renders would refuse them, hours later.
    if !originals.on_proxies.is_empty() {
        return Err(missing("on_proxies", originals.on_proxies));
    }
    let lost = if wish.own_only {
        originals.missing()
    } else {
        let Originals {
            unpublished,
            only_here,
            retired,
            outside,
            ..
        } = originals;
        [unpublished, only_here, retired, outside].concat()
    };
    if !lost.is_empty() {
        let reason = if wish.own_only {
            "originals_missing"
        } else {
            "originals_not_sent"
        };
        return Err(missing(reason, lost));
    }
    let project = desk.find(name).map_err(error)?;
    let comment = String::new();
    let version = match versions::answer(desk, volume, name, Step::Publish { comment }) {
        versions::Answer::Published { number } | versions::Answer::Unchanged { number } => number,
        versions::Answer::Waiting { reason } => return Err(error(reason)),
        versions::Answer::Blocked { reason, detail } => {
            return Err(Answer::Blocked { reason, detail })
        }
        _ => return Err(error("internal")),
    };
    let order = Order {
        project,
        version,
        timeline: wish.timeline,
        preset: wish.preset,
        not_before: wish.not_before,
        own_only: wish.own_only,
    };
    match desk.queue(render::Request::Ask { order }).map_err(error)? {
        Reply::Job { job } => Ok(Answer::Asked {
            job: job.id,
            version,
        }),
        Reply::Refused {
            reason: Refusal::QueueFull,
        } => Err(blocked("render_queue_full")),
        Reply::Refused {
            reason: Refusal::ProjectArchived,
        } => Err(error("project_archived")),
        _ => Err(error("bad_request")),
    }
}

impl Desk for Workstation {
    fn originals(
        &mut self,
        volume: &Path,
        name: &str,
        paths: &[String],
    ) -> Result<Originals, String> {
        let input = serde_json::json!(paths);
        let (agent, socket) = (&self.agent, &self.socket);
        let plan =
            crate::originals::run_listed(agent, socket, "originals", volume, name, &input, "plan")?;
        serde_json::from_value(plan).map_err(|_| "bad_request".to_owned())
    }

    fn queue(&mut self, request: render::Request) -> Result<Reply, String> {
        let request = Request::Render { request };
        let asked = crate::sync::ask(&self.socket, &request);
        match self.runtime.block_on(asked) {
            Ok(Response::Render { reply }) => Ok(reply),
            Ok(Response::Error { code, .. }) => Err(code),
            Ok(_) => Err("bad_request".to_owned()),
            Err(_) => Err("agent_unreachable".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use banc_proto::hash::Hash;
    use banc_proto::project::{self, Version};
    use banc_resolve::bridge::Bridge;
    use banc_resolve::fake::{FakeBridge, Fault, Timeline};
    use serde_json::json;

    use super::*;

    struct Fake {
        bridge: FakeBridge,
        dir: tempfile::TempDir,
        originals: Originals,
        published: u32,
        orders: Vec<Order>,
        reply: Option<Reply>,
        /// The server no longer answers.
        cut: bool,
    }

    impl versions::Desk for Fake {
        fn bridge(&mut self) -> &mut dyn Bridge {
            &mut self.bridge
        }

        fn find(&mut self, name: &str) -> Result<i64, String> {
            assert_eq!(name, "Film");
            Ok(7)
        }

        fn find_open(&mut self, name: &str) -> Result<i64, String> {
            self.find(name)
        }

        fn server(&mut self, request: project::Request) -> Result<project::Reply, String> {
            if self.cut {
                return Err("server_unreachable".to_owned());
            }
            match request {
                project::Request::Versions { .. } => {
                    let versions = Vec::new();
                    Ok(project::Reply::Versions { versions })
                }
                project::Request::PublishVersion { hash, base, .. } => {
                    self.published += 1;
                    let version = Version {
                        number: 4,
                        hash,
                        size: 1,
                        user: "Paul".to_owned(),
                        machine: "Station".to_owned(),
                        published_at: 0,
                        comment: String::new(),
                        base,
                    };
                    Ok(project::Reply::Published { version })
                }
                project::Request::VersionMatches { version: 4, .. } => Ok(project::Reply::Noted),
                other => panic!("{other:?}"),
            }
        }

        fn publish(&mut self, file: &Path) -> Result<Hash, String> {
            Ok(Hash::of(&fs::read(file).unwrap()))
        }

        fn fetch(&mut self, _: Hash, _: &Path) -> Result<(), String> {
            Err("server_unreachable".to_owned())
        }

        fn now(&self) -> i64 {
            1_800_000_000
        }
    }

    impl Desk for Fake {
        fn originals(&mut self, _: &Path, _: &str, _: &[String]) -> Result<Originals, String> {
            Ok(self.originals.clone())
        }

        fn queue(&mut self, request: render::Request) -> Result<Reply, String> {
            let render::Request::Ask { order } = request else {
                panic!("{request:?}");
            };
            assert!(order.is_valid());
            let job = render::Job {
                id: 12,
                order: order.clone(),
                hash: None,
                asked_by: 1,
                user: String::new(),
                machine: String::new(),
                asked_at: 0,
                state: render::State::Waiting,
                renderer: None,
                attempt: 0,
                failure: None,
                missing: Vec::new(),
                ended_at: None,
            };
            self.orders.push(order);
            Ok(self
                .reply
                .take()
                .unwrap_or(Reply::Job { job: Box::new(job) }))
        }
    }

    impl Fake {
        /// "Film", open in Resolve.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let private = dir.path().join("Film/.banc");
            fs::create_dir_all(&private).unwrap();
            fs::write(private.join("index.json"), b"{}").unwrap();
            let record = br#"{"id":"p1","name":"Film","shared":true}"#;
            fs::write(private.join("resolve.json"), record).unwrap();
            let mut bridge = FakeBridge::default();
            bridge.world.open_new("pub", "Pub");
            let project = bridge.world.open_new("p1", "Film");
            for (id, name) in [("t1", "Montage 16/9"), ("t2", "Teaser")] {
                project.timelines.push(Timeline {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    items: Vec::new(),
                });
            }
            bridge.world.presets.insert("ProRes".to_owned(), json!({}));
            Self {
                bridge,
                dir,
                originals: Originals::default(),
                published: 0,
                orders: Vec::new(),
                reply: None,
                cut: false,
            }
        }

        fn answer(&mut self, wish: Option<Wish>) -> Answer {
            let volume = self.dir.path().to_owned();
            answer(self, &volume, "Film", wish)
        }

        fn assert_nothing_asked(&self) {
            assert_eq!((self.published, self.orders.len()), (0, 0));
        }
    }

    fn wish(own_only: bool) -> Wish {
        Wish {
            timeline: "Montage 16/9".to_owned(),
            preset: "ProRes".to_owned(),
            not_before: Some(1_800_000_500),
            own_only,
        }
    }

    #[test]
    fn what_can_be_rendered_is_listed() {
        let mut fake = Fake::new();
        let Answer::Choice {
            timelines, presets, ..
        } = fake.answer(None)
        else {
            panic!("not listed");
        };
        assert_eq!(timelines, ["Montage 16/9", "Teaser"]);
        assert!(presets.contains(&"ProRes".to_owned()));
        fake.assert_nothing_asked();
    }

    #[test]
    fn a_render_is_asked_for_the_version_made_now() {
        let mut fake = Fake::new();
        let asked = Answer::Asked {
            job: 12,
            version: 4,
        };
        assert_eq!(fake.answer(Some(wish(false))), asked);
        let expected = Order {
            project: 7,
            version: 4,
            timeline: "Montage 16/9".to_owned(),
            preset: "ProRes".to_owned(),
            not_before: Some(1_800_000_500),
            own_only: false,
        };
        assert_eq!(fake.orders, [expected]);
        assert_eq!(fake.published, 1);
    }

    #[test]
    fn what_is_missing_is_said_by_its_name() {
        let mut fake = Fake::new();
        let mut other = wish(false);
        other.preset = "YouTube".to_owned();
        let expected = missing("preset_missing", ["YouTube"]);
        assert_eq!(fake.answer(Some(other)), expected);
        let mut other = wish(false);
        other.timeline = "Montage 1:1".to_owned();
        let expected = missing("timeline_missing", ["Montage 1:1"]);
        assert_eq!(fake.answer(Some(other)), expected);

        let here = fake.dir.path().join("voix.wav");
        fs::write(&here, b"1").unwrap();
        fake.originals.outside = vec![here.to_str().unwrap().to_owned()];
        fake.originals.only_here = vec!["Rushes/D01/A001.mov".to_owned()];
        let expected = missing("originals_not_sent", ["A001.mov", "voix.wav"]);
        assert_eq!(fake.answer(Some(wish(false))), expected);
        fake.assert_nothing_asked();
        // Both are on this workstation.
        assert!(matches!(
            fake.answer(Some(wish(true))),
            Answer::Asked { .. }
        ));
        assert!(fake.orders[0].own_only);

        // Never from the proxies of a camera without saying it.
        let mut small = Fake::new();
        small.originals.on_proxies = vec!["Rushes/D01/Proxy/A001.mp4".to_owned()];
        for own_only in [true, false] {
            let expected = missing("on_proxies", ["A001.mp4"]);
            assert_eq!(small.answer(Some(wish(own_only))), expected);
        }
        small.assert_nothing_asked();

        fake.originals.retired = vec!["Rushes/D01/B001.mov".to_owned()];
        let expected = missing("originals_missing", ["B001.mov"]);
        assert_eq!(fake.answer(Some(wish(true))), expected);
    }

    #[test]
    fn nothing_is_asked_in_doubt() {
        let mut fake = Fake::new();
        fake.bridge.world.current_project = Some("pub".to_owned());
        assert_eq!(fake.answer(None), blocked("other_project"));
        fake.bridge.world.fault = Some(Fault::Closed);
        assert_eq!(fake.answer(Some(wish(false))), blocked("resolve_needed"));
        fake.assert_nothing_asked();

        // The version waits on this workstation: the queue cannot have it.
        let mut fake = Fake::new();
        fake.cut = true;
        assert_eq!(fake.answer(Some(wish(false))), error("server_unreachable"));
        fake.assert_nothing_asked();

        let mut fake = Fake::new();
        let reason = Refusal::QueueFull;
        fake.reply = Some(Reply::Refused { reason });
        assert_eq!(fake.answer(Some(wish(false))), blocked("render_queue_full"));
    }
}
