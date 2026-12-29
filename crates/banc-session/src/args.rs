//! Command-line options.

use std::path::PathBuf;

use banc_resolve::bridge::Join;

use banc_session::{ask, consolidation, review, rushes, versions};

use crate::library::Step;
use crate::open::{existing, Missing};

pub const HELP: &str = "\
banc-session: Banc session helper

Usage: banc-session [options]
       banc-session ask-render [options] <name>
       banc-session ask-render --timeline <name> --preset <name>
                               [--at <time>] [--own] [options] <name>
       banc-session bridge-check [options]
       banc-session consolidation [options] <name>
       banc-session consolidation --answer <yes|no> --source <path>
                                  [options] <name>
       banc-session consolidation --replace <on|off> | --resume
                                  [options] <name>
       banc-session existing --file <drp> [--close-project] [options] <name>
       banc-session existing [--search <dir>] [--close-project] [options] <name>
       banc-session existing --bring | --continue [--close-project]
                             [options] <name>
       banc-session existing --status | --done [options] <name>
       banc-session library [--look | --close-project | --confirm] [options]
       banc-session open [--close-project] [--fetch-freed | --leave-freed]
                         [options] <name>
       banc-session originals [options] <name>
       banc-session preferences [--confirm] [options]
       banc-session renders [options] <name>
       banc-session review [--export <n>] [--start <timecode> | --start timeline]
                           [--add] [--timeline <id>] [options] <name>
       banc-session review --remove [--timeline <id>] [options] <name>
       banc-session rushes [--import | --automatic | --link | --plan |
                         --render | --stop | --resume]
                         [options] <name>
       banc-session versions [--before <n>] [options] <name>
       banc-session versions --publish [--comment <text>] [options] <name>
       banc-session versions --restore <n> [options] <name>

ask-render lists the timelines and the render presets of the project open in
DaVinci Resolve, as JSON. With --timeline and --preset, it checks the files of
that timeline, publishes a version of the project and asks the team's queue to
render it: not before --at, in seconds since 1970, and only on this
workstation with --own.

bridge-check tries on the open DaVinci Resolve what Banc relies on, and prints
a JSON report. It saves the open project, closes it, works in a temporary
project that it deletes, then opens the first one again. It takes up to six
minutes. Do not use Resolve meanwhile.

consolidation lists the files imported from elsewhere into a project, and what
became of them, as a JSON state. --answer says whether to copy a large file.
--replace says whether the clips of this workstation may point at the copies,
in every project. --resume allows it again after a clip was not as before.

existing brings in a DaVinci Resolve project that was begun without Banc. With
--file, it creates a project of the team and imports the .drp in the shared
library as its own copy. Then, and without an option, it shows what becomes of
the files that the project uses, and copies nothing. --search also looks in a
folder for those that are missing. --bring reads what a person chose, in JSON
on standard input, copies the files, publishes them and points the clips at the
copies. --continue goes on after a cut. --status says where it is, and --done
that what is left is fine. It prints one JSON state per line.

library connects DaVinci Resolve to the shared library of the team, once, and
prints a JSON state. It leaves an open project alone, unless --close-project
says to save it and close it. --look changes nothing. --confirm says that a
person joined the library by hand.

open synchronizes a project of the team, starts DaVinci Resolve if needed, then
opens the project in the shared library, or creates it there. It prints one
JSON state per line, the last one being `opened` or `blocked`. It leaves an
open project alone, unless --close-project says to save it and close it. If
proxies or media were deleted here to free some space, it says so and stops,
unless --fetch-freed fetches them or --leave-freed opens without them.

originals lists the files that the timeline shown in DaVinci Resolve uses, and
prints a JSON state: those to fetch with their size, and those that Banc cannot
fetch. It changes nothing, in Resolve or on the disk.

preferences sets the Banc volume and local scripting in the preferences of
DaVinci Resolve, after a copy, and prints a JSON state. If Resolve is open, it
waits for it to close. --confirm says that a person made these settings.

renders lists the renders of the queue of a project that the team does not
have, and why, as a JSON state.

review shows which comments and drawings of an export the timeline open in
DaVinci Resolve would get, as a JSON state, and changes nothing. --export
chooses the export by its number in that state: without it, the newest one of
this timeline. --start says where it begins, for a file without a time code.
--add adds them, as markers and as pictures on a track of their own. --remove
takes away what Banc added. With --timeline, nothing is done if another
timeline is open.

rushes says what became of the rushes of a project in DaVinci Resolve, as a JSON
state. --import adds the files of the open project that no one has imported to
bins like its folders, and tries again what failed. --automatic does it when
nobody asked, unless a person stopped it. Both give the clips made from the
proxies of a camera their originals. --link does it even if the framing of a
timeline may change, or if Banc stopped because a timeline did.
--plan says which proxies are missing, and changes nothing that a person made.
--render makes them, one after the other: it prints its state, then works until
the end, and Resolve cannot be used meanwhile. --stop ends it, or the import. --resume allows
renders again after render settings were not given back.

versions lists the versions of a project, newest first, and prints a JSON
state. --publish makes one now, from the project in DaVinci Resolve, which it
saves if it is open. --restore adds a version to the shared library as a new
project, and leaves the current one alone.

Options:
  --log-dir <dir>  write the logs to this folder
  --socket <path>  local endpoint of the agent
  --volume <dir>   folder of the projects (default: the Banc volume)
  --stderr         also copy the logs to standard error
  --version        print the version
  --help           print this help
";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub log_dir: Option<PathBuf>,
    pub socket: Option<PathBuf>,
    pub volume: Option<PathBuf>,
    pub stderr: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run(Options),
    AskRender {
        options: Options,
        name: String,
        /// Without it, only list what can be rendered.
        wish: Option<ask::Wish>,
    },
    BridgeCheck(Options),
    Consolidation {
        options: Options,
        name: String,
        step: consolidation::Step,
    },
    Existing {
        options: Options,
        name: String,
        agreed: bool,
        step: existing::Step,
    },
    Library {
        options: Options,
        step: Step,
    },
    Open {
        options: Options,
        name: String,
        /// The open project may be saved and closed.
        agreed: bool,
        freed: Missing,
    },
    Originals {
        options: Options,
        name: String,
    },
    Preferences {
        options: Options,
        confirm: bool,
    },
    Renders {
        options: Options,
        name: String,
    },
    Review {
        options: Options,
        name: String,
        step: review::Step,
    },
    Rushes {
        options: Options,
        name: String,
        step: rushes::Step,
    },
    Versions {
        options: Options,
        name: String,
        step: versions::Step,
    },
    Help,
    Version,
}

pub fn parse(mut parser: lexopt::Parser) -> Result<Command, lexopt::Error> {
    use lexopt::prelude::*;

    let mut options = Options::default();
    let mut command = None;
    let mut confirm = false;
    let mut agreed = false;
    let mut freed = Missing::Ask;
    let mut project = None;
    let mut step = Step::Join(Join::WhenIdle);
    let mut before = None;
    let mut publish = false;
    let mut comment = None;
    let mut restore = None;
    let mut consolidation = consolidation::Step::Look;
    let mut rushes = rushes::Step::Look;
    let mut agreed_to = None;
    let mut source = None;
    let mut timeline = None;
    let mut preset = None;
    let mut not_before = None;
    let mut own_only = false;
    let mut existing: Option<existing::Step> = None;
    let mut choice_of = review::Choice::default();
    let (mut add, mut remove) = (false, false);
    while let Some(arg) = parser.next()? {
        match arg {
            Long("log-dir") => options.log_dir = Some(parser.value()?.into()),
            Long("socket") => options.socket = Some(parser.value()?.into()),
            Long("volume") => options.volume = Some(parser.value()?.into()),
            Long("stderr") => options.stderr = true,
            Long("version") => return Ok(Command::Version),
            Long("help") => return Ok(Command::Help),
            Long("confirm") if command == Some("preferences") => confirm = true,
            Long("confirm") if command == Some("library") => step = Step::Confirm,
            Long("look") if command == Some("library") => step = Step::Join(Join::Look),
            Long("close-project") if matches!(command, Some("open" | "existing")) => agreed = true,
            Value(name) if command.is_none() && name == "existing" => {
                command = Some("existing");
            }
            Long(option) if command == Some("existing") && existing.is_none() => {
                existing = Some(match option {
                    "file" => existing::Step::Start {
                        file: parser.value()?.into(),
                    },
                    "search" => existing::Step::Look {
                        search: Some(parser.value()?.into()),
                    },
                    "bring" => existing::Step::Bring,
                    "continue" => existing::Step::Continue,
                    "status" => existing::Step::Status,
                    "done" => existing::Step::Close,
                    _ => return Err(arg.unexpected()),
                });
            }
            Long("fetch-freed") if command == Some("open") => freed = Missing::Fetch,
            Long("leave-freed") if command == Some("open") => freed = Missing::Leave,
            Long("close-project") if command == Some("library") => {
                step = Step::Join(Join::CloseProject);
            }
            Value(name) if command.is_none() && name == "ask-render" => {
                command = Some("ask-render");
            }
            Value(name) if command.is_none() && name == "review" => command = Some("review"),
            Long("export") if command == Some("review") => {
                choice_of.export = Some(parser.value()?.parse()?);
            }
            Long("start") if command == Some("review") => {
                let start = parser.value()?.string()?;
                choice_of.start = match start.as_str() {
                    "timeline" => review::Start::Timeline,
                    _ => review::Start::At(start),
                };
            }
            Long("add") if command == Some("review") => add = true,
            Long("remove") if command == Some("review") => remove = true,
            Long("timeline") if matches!(command, Some("ask-render" | "review")) => {
                timeline = Some(parser.value()?.string()?);
            }
            Long("preset") if command == Some("ask-render") => {
                preset = Some(parser.value()?.string()?);
            }
            Long("at") if command == Some("ask-render") => {
                not_before = Some(parser.value()?.parse()?);
            }
            Long("own") if command == Some("ask-render") => own_only = true,
            Value(name) if command.is_none() && name == "library" => {
                command = Some("library");
            }
            Value(name) if command.is_none() && name == "open" => command = Some("open"),
            Long("before") if command == Some("versions") => {
                before = Some(parser.value()?.parse()?);
            }
            Long("publish") if command == Some("versions") => publish = true,
            Long("comment") if command == Some("versions") => {
                comment = Some(parser.value()?.string()?);
            }
            Long("restore") if command == Some("versions") => {
                restore = Some(parser.value()?.parse()?);
            }
            Value(name) if command.is_none() && name == "consolidation" => {
                command = Some("consolidation");
            }
            Long("answer") if command == Some("consolidation") => {
                agreed_to = Some(choice(&mut parser, "yes", "no")?);
            }
            Long("source") if command == Some("consolidation") => {
                source = Some(parser.value()?.string()?);
            }
            Long("replace") if command == Some("consolidation") => {
                let replace = choice(&mut parser, "on", "off")?;
                consolidation = consolidation::Step::Replace(replace);
            }
            Long("resume") if command == Some("consolidation") => {
                consolidation = consolidation::Step::Resume;
            }
            Value(name) if command.is_none() && name == "renders" => command = Some("renders"),
            Value(name) if command.is_none() && name == "rushes" => command = Some("rushes"),
            Long(option) if command == Some("rushes") && rushes == rushes::Step::Look => {
                rushes = match option {
                    "import" => rushes::Step::Import,
                    "automatic" => rushes::Step::Automatic,
                    "link" => rushes::Step::Link,
                    "plan" => rushes::Step::Plan,
                    "render" => rushes::Step::Render,
                    "stop" => rushes::Step::Stop,
                    "resume" => rushes::Step::Resume,
                    _ => return Err(arg.unexpected()),
                };
            }
            Value(name) if command.is_none() && name == "versions" => command = Some("versions"),
            Value(name) if command.is_none() && name == "originals" => {
                command = Some("originals");
            }
            Value(name)
                if matches!(
                    command,
                    Some(
                        "ask-render"
                            | "consolidation"
                            | "existing"
                            | "open"
                            | "originals"
                            | "renders"
                            | "review"
                            | "rushes"
                            | "versions"
                    )
                ) && project.is_none() =>
            {
                project = Some(name.into_string()?);
            }
            Value(name) if command.is_none() && name == "bridge-check" => {
                command = Some("bridge-check");
            }
            Value(name) if command.is_none() && name == "preferences" => {
                command = Some("preferences");
            }
            _ => return Err(arg.unexpected()),
        }
    }
    Ok(match command {
        Some("ask-render") => Command::AskRender {
            options,
            name: project.ok_or("ask-render needs the name of a project")?,
            wish: match (timeline, preset) {
                (None, None) if not_before.is_none() && !own_only => None,
                (Some(timeline), Some(preset)) => Some(ask::Wish {
                    timeline,
                    preset,
                    not_before,
                    own_only,
                }),
                _ => return Err("--timeline goes with --preset".into()),
            },
        },
        Some("bridge-check") => Command::BridgeCheck(options),
        Some("consolidation") => Command::Consolidation {
            options,
            name: project.ok_or("consolidation needs the name of a project")?,
            step: match (agreed_to, source) {
                (None, None) => consolidation,
                (Some(agreed), Some(source)) if consolidation == consolidation::Step::Look => {
                    consolidation::Step::Answer { source, agreed }
                }
                _ => return Err("--answer goes with --source, and nothing else".into()),
            },
        },
        Some("existing") => Command::Existing {
            options,
            name: project.ok_or("existing needs the name of a project")?,
            agreed,
            step: existing.unwrap_or(existing::Step::Look { search: None }),
        },
        Some("library") => Command::Library { options, step },
        Some("open") => Command::Open {
            options,
            name: project.ok_or("open needs the name of a project")?,
            agreed,
            freed,
        },
        Some("originals") => Command::Originals {
            options,
            name: project.ok_or("originals needs the name of a project")?,
        },
        Some("renders") => Command::Renders {
            options,
            name: project.ok_or("renders needs the name of a project")?,
        },
        Some("review") => Command::Review {
            options,
            name: project.ok_or("review needs the name of a project")?,
            step: match (add, remove) {
                (false, false) if timeline.is_none() => review::Step::Look(choice_of),
                (true, false) => review::Step::Add {
                    choice: choice_of,
                    timeline,
                },
                (false, true) if choice_of == review::Choice::default() => {
                    review::Step::Remove { timeline }
                }
                _ => return Err("these options of review do not go together".into()),
            },
        },
        Some("rushes") => Command::Rushes {
            options,
            name: project.ok_or("rushes needs the name of a project")?,
            step: rushes,
        },
        Some("versions") => Command::Versions {
            options,
            name: project.ok_or("versions needs the name of a project")?,
            step: match (before, publish, comment, restore) {
                (before, false, None, None) => versions::Step::List { before },
                (None, true, comment, None) => versions::Step::Publish {
                    comment: comment.unwrap_or_default(),
                },
                (None, false, None, Some(number)) => versions::Step::Restore { number },
                _ => return Err("these options of versions do not go together".into()),
            },
        },
        Some(_) => Command::Preferences { options, confirm },
        None => Command::Run(options),
    })
}

fn choice(parser: &mut lexopt::Parser, yes: &str, no: &str) -> Result<bool, lexopt::Error> {
    use lexopt::ValueExt;

    let value = parser.value()?.string()?;
    if value == yes || value == no {
        return Ok(value == yes);
    }
    Err(format!("{yes} or {no} expected, not {value}").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command, lexopt::Error> {
        parse(lexopt::Parser::from_args(args))
    }

    #[test]
    fn no_option() {
        assert_eq!(parse_args(&[]).unwrap(), Command::Run(Options::default()));
    }

    #[test]
    fn log_dir_and_stderr() {
        let command = parse_args(&[
            "--log-dir",
            "/tmp/logs",
            "--stderr",
            "--socket",
            "/tmp/a.sock",
            "--volume",
            "/tmp/volume",
        ])
        .unwrap();
        let expected = Options {
            log_dir: Some(PathBuf::from("/tmp/logs")),
            socket: Some(PathBuf::from("/tmp/a.sock")),
            volume: Some(PathBuf::from("/tmp/volume")),
            stderr: true,
        };
        assert_eq!(command, Command::Run(expected));
    }

    #[test]
    fn originals_of_a_project() {
        let name = "--help".to_owned();
        let options = Options::default();
        assert_eq!(
            parse_args(&["originals", "--", "--help"]).unwrap(),
            Command::Originals { options, name }
        );
        assert!(parse_args(&["originals"]).is_err());
        assert!(parse_args(&["originals", "Film", "Pub"]).is_err());
    }

    #[test]
    fn a_review() {
        use review::{Choice, Start, Step};
        let parsed = |args: &[&str]| match parse_args(&[&["review", "Film"], args].concat()) {
            Ok(Command::Review { step, .. }) => Some(step),
            _ => None,
        };
        let choice = Choice::default;
        assert_eq!(parsed(&[]), Some(Step::Look(choice())));
        let chosen = Choice {
            export: Some(3),
            start: Start::At("01:00:00:00".to_owned()),
        };
        let start = ["--export", "3", "--start", "01:00:00:00"];
        assert_eq!(parsed(&start), Some(Step::Look(chosen)));
        let added = Step::Add {
            choice: Choice {
                export: None,
                start: Start::Timeline,
            },
            timeline: Some("t1".to_owned()),
        };
        let args = ["--add", "--start", "timeline", "--timeline", "t1"];
        assert_eq!(parsed(&args), Some(added));
        let removed = Step::Remove { timeline: None };
        assert_eq!(parsed(&["--remove"]), Some(removed));
        for wrong in [
            &["--add", "--remove"][..],
            &["--remove", "--export", "3"],
            &["--timeline", "t1"],
            &["--export", "a"],
            &["Pub"],
        ] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
        assert!(parse_args(&["review"]).is_err());
    }

    #[test]
    fn a_project_begun_without_banc() {
        use existing::Step;
        let parsed = |args: &[&str]| match parse_args(&[&["existing"], args].concat()) {
            Ok(Command::Existing { agreed, step, .. }) => Some((agreed, step)),
            _ => None,
        };
        let file = "/a.drp".into();
        for (args, expected) in [
            (&["Film"][..], (false, Step::Look { search: None })),
            (&["--file=/a.drp", "Film"], (false, Step::Start { file })),
            (
                &["--search", "/d", "--close-project", "Film"],
                (
                    true,
                    Step::Look {
                        search: Some("/d".into()),
                    },
                ),
            ),
            (&["--bring", "Film"], (false, Step::Bring)),
            (&["--continue", "Film"], (false, Step::Continue)),
            (&["--status", "Film"], (false, Step::Status)),
            (&["--done", "Film"], (false, Step::Close)),
        ] {
            assert_eq!(parsed(args), Some(expected), "{args:?}");
        }
        for refused in [
            &[][..],
            &["--bring", "--done", "Film"],
            &["--other", "Film"],
        ] {
            assert_eq!(parsed(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn a_render_to_ask() {
        let asked = |args: &[&str]| match parse_args(args) {
            Ok(Command::AskRender { name, wish, .. }) => Some((name, wish)),
            _ => None,
        };
        let film = "Film".to_owned();
        assert_eq!(asked(&["ask-render", "Film"]), Some((film.clone(), None)));
        let wish = ask::Wish {
            timeline: "--own".to_owned(),
            preset: "H.264 Master".to_owned(),
            not_before: Some(1_800_000_000),
            own_only: true,
        };
        let args = [
            "ask-render",
            "--timeline=--own",
            "--preset=H.264 Master",
            "--at=1800000000",
            "--own",
            "--",
            "Film",
        ];
        assert_eq!(asked(&args), Some((film, Some(wish))));
        for refused in [
            &["ask-render"][..],
            &["ask-render", "--timeline=a", "Film"],
            &["ask-render", "--own", "Film"],
            &["ask-render", "--at=soon", "Film"],
            &["renders", "--own", "Film"],
        ] {
            assert_eq!(asked(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn renders_of_a_project() {
        let name = "Film".to_owned();
        let options = Options::default();
        assert_eq!(
            parse_args(&["renders", "Film"]).unwrap(),
            Command::Renders { options, name }
        );
        assert!(parse_args(&["renders"]).is_err());
    }

    #[test]
    fn bridge_check() {
        let expected = Options {
            stderr: true,
            ..Options::default()
        };
        assert_eq!(
            parse_args(&["bridge-check", "--stderr"]).unwrap(),
            Command::BridgeCheck(expected)
        );
        assert!(parse_args(&["bridge-check", "bridge-check"]).is_err());
    }

    #[test]
    fn preferences() {
        for (args, confirm) in [
            (&["preferences"][..], false),
            (&["preferences", "--confirm"], true),
        ] {
            let expected = Command::Preferences {
                options: Options::default(),
                confirm,
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        assert!(parse_args(&["--confirm"]).is_err());
        assert!(parse_args(&["bridge-check", "--confirm"]).is_err());
        assert!(parse_args(&["preferences", "bridge-check"]).is_err());
    }

    #[test]
    fn library() {
        for (args, step) in [
            (&["library"][..], Step::Join(Join::WhenIdle)),
            (&["library", "--look"], Step::Join(Join::Look)),
            (
                &["library", "--close-project"],
                Step::Join(Join::CloseProject),
            ),
            (&["library", "--confirm"], Step::Confirm),
        ] {
            let expected = Command::Library {
                options: Options::default(),
                step,
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        assert!(parse_args(&["--look"]).is_err());
        assert!(parse_args(&["preferences", "--close-project"]).is_err());
    }

    #[test]
    fn open() {
        for (args, name, agreed) in [
            (&["open", "Film"][..], "Film", false),
            (&["open", "--close-project", "--", "-Film"], "-Film", true),
            (&["open", "open"], "open", false),
        ] {
            let expected = Command::Open {
                options: Options::default(),
                name: name.to_owned(),
                agreed,
                freed: Missing::Ask,
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        for (option, wanted) in [
            ("--fetch-freed", Missing::Fetch),
            ("--leave-freed", Missing::Leave),
        ] {
            let command = parse_args(&["open", option, "Film"]).unwrap();
            assert!(matches!(command, Command::Open { freed, .. } if freed == wanted));
            assert!(parse_args(&["versions", option, "Film"]).is_err());
        }
        assert!(parse_args(&["open"]).is_err());
        assert!(parse_args(&["open", "Film", "Clip"]).is_err());
        assert!(parse_args(&["open", "--confirm", "Film"]).is_err());
    }

    #[test]
    fn consolidation() {
        use consolidation::Step;
        let answer = |agreed| Step::Answer {
            source: "--/a b.mov".to_owned(),
            agreed,
        };
        for (args, step) in [
            (&["consolidation", "Film"][..], Step::Look),
            (
                &[
                    "consolidation",
                    "--answer=yes",
                    "--source=--/a b.mov",
                    "--",
                    "Film",
                ],
                answer(true),
            ),
            (
                &[
                    "consolidation",
                    "--answer=no",
                    "--source=--/a b.mov",
                    "Film",
                ],
                answer(false),
            ),
            (
                &["consolidation", "--replace=on", "Film"],
                Step::Replace(true),
            ),
            (
                &["consolidation", "--replace=off", "Film"],
                Step::Replace(false),
            ),
            (&["consolidation", "--resume", "Film"], Step::Resume),
        ] {
            let expected = Command::Consolidation {
                options: Options::default(),
                name: "Film".to_owned(),
                step,
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        for args in [
            &["consolidation"][..],
            &["consolidation", "--answer=perhaps", "--source=a", "Film"],
            &["consolidation", "--answer=yes", "Film"],
            &["consolidation", "--source=a", "Film"],
            &[
                "consolidation",
                "--answer=no",
                "--source=a",
                "--resume",
                "Film",
            ],
            &["versions", "--resume", "Film"],
        ] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn rushes() {
        use rushes::Step;
        for (args, step) in [
            (&["rushes", "Film"][..], Step::Look),
            (&["rushes", "--import", "--", "Film"], Step::Import),
            (&["rushes", "--automatic", "Film"], Step::Automatic),
            (&["rushes", "--link", "Film"], Step::Link),
            (&["rushes", "--plan", "Film"], Step::Plan),
            (&["rushes", "--render", "Film"], Step::Render),
            (&["rushes", "--stop", "Film"], Step::Stop),
            (&["rushes", "--resume", "Film"], Step::Resume),
        ] {
            let expected = Command::Rushes {
                options: Options::default(),
                name: "Film".to_owned(),
                step,
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        for args in [
            &["rushes"][..],
            &["rushes", "--publish", "Film"],
            &["rushes", "--plan", "--render", "Film"],
            &["versions", "--render", "Film"],
        ] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn versions() {
        use versions::Step;
        let comment = |text: &str| Step::Publish {
            comment: text.to_owned(),
        };
        for (args, step) in [
            (&["versions", "Film"][..], Step::List { before: None }),
            (
                &["versions", "--before", "17", "--", "Film"],
                Step::List { before: Some(17) },
            ),
            (&["versions", "--publish", "Film"], comment("")),
            (
                &["versions", "--publish", "--comment", "Vu, ok", "Film"],
                comment("Vu, ok"),
            ),
            (
                &["versions", "--restore", "3", "Film"],
                Step::Restore { number: 3 },
            ),
        ] {
            let expected = Command::Versions {
                options: Options::default(),
                name: "Film".to_owned(),
                step,
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        for args in [
            &["versions"][..],
            &["versions", "--restore", "x", "Film"],
            &["versions", "--publish", "--restore", "3", "Film"],
            &["versions", "--comment", "x", "Film"],
            &["open", "--restore", "3", "Film"],
        ] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn version_and_help() {
        assert_eq!(parse_args(&["--version"]).unwrap(), Command::Version);
        assert_eq!(parse_args(&["--help"]).unwrap(), Command::Help);
    }

    #[test]
    fn unknown_option_refused() {
        assert!(parse_args(&["--unknown"]).is_err());
        assert!(parse_args(&["argument"]).is_err());
        assert!(parse_args(&["--log-dir"]).is_err());
    }
}
