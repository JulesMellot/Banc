//! Command-line options.

use std::path::PathBuf;

use banc_agent::project::bring::Choice;
use banc_agent::project::sort::Goes;
use banc_proto::local::InviteInput;
use banc_proto::project::Keep;

pub const HELP: &str = "\
banc: look at this machine and work on a project, from a terminal

Usage: banc <command> [options]

This machine
  status                       where Banc stands here
  doctor                       check what must work, and say what to do
  update                       install the new version, if you agree
  logs [--lines <n>] [--follow]
                               the last lines of the service and of the helper
  report [--output <file>]     write status, doctor and logs to one file to send
                               for help, without keys nor passwords
  enroll <link>                join a team with an invitation link
  enroll --server <url> --key <key>
                               the same with the address and the key;
                               --name <name> names this machine

Projects
  projects                     the projects of the team
  who                          who has a project open in DaVinci Resolve
  new <project>                create a project
  sync <project>               publish and fetch its files; --originals also
                               fetches rushes and exports, --freed what was
                               deleted here to free some space
  media <project>              what it holds, and what is on this machine
  find <project> <words>       the clips that have all these words: a name, a
                               day (D03, 15/08), a camera, a card, a time code
                               (10:12:05), or what the camera wrote (iso800)
  ingest <project> <folder>    copy a card into its rushes, and send each clip
                               once it is verified, the proxies of the camera
                               first; Banc works out the day and the camera
      --day <n> --camera <name>
                               choose them; --plan only shows where it would go
      --rushes-later           only send the proxies for now
  move-card <project> <card> --day <n> --camera <name>
                               put a copied card, such as
                               01_RUSHES/D03/CAM_A/CARD_01, under another day
                               or camera, as long as the team has nothing of it
  list-card <folder>           print the names, sizes and dates of a card, and
                               what Banc reads in them, to add its camera
  read-clip <file>             print what the camera wrote in a clip, as Banc
                               reads it
  send-rushes <project>        send the rushes that --rushes-later held back
  add <project> <path>...      sort files and folders, show where each would
                               go, then copy them: cards and rushes, sounds,
                               images, other videos; --plan only shows it
      --set <n>=<where>        send the group <n> of the plan elsewhere:
                               D03/CamB, media, audio, graphics or none
      --resolve                then put them in the bins of Resolve
  add <project> --resume       go on with a copy that was cut; --forget gives
                               it up
  cards <project>              which cards can be formatted
  refile-exports <project>     put in the folder of the exports those that were
                               rendered into one named almost like it
  keep <project> <what>        what this machine keeps of it, which Banc then
                               follows by itself: `everything`, `proxies`
                               (proxies, sounds and images, as at first), or
                               `nothing`: what is here goes once the depot
                               proves that it has it
  free <project>               delete here the files that the depot has, after
                               showing them

DaVinci Resolve (in the session of a person, with a screen)
  open <project>               open it in Resolve; --close-project saves and
                               closes the one that is open, --fetch-freed or
                               --leave-freed say what to do with freed files
  import <project> <file.drp>  bring in a project begun without Banc, exported
                               from Resolve, after showing where its files go;
                               --search <dir> looks there for missing files.
                               Without the file, go on with one that stopped;
                               --done says that what is left is fine
  versions <project>           its versions; --publish [--comment <text>] makes
                               one, --restore <n> brings one back as a new
                               project
  review <project>             what people said of an export, for the timeline
                               open in Resolve: shows it, then --add puts
                               markers and drawings there, --remove takes away
                               those of Banc; --export <n> chooses the export
      --start <place>          where the export begins, if its file does not
                               say: a time code, or `timeline` for its start
  proxies <project>            the clips made from the proxies of a camera that
                               still wait for their originals, and why; --link
                               gives them even if the framing of a timeline
                               may change
  bridge-check                 try on the open Resolve what Banc relies on

Options
  --json           for a script: what the programs answer, as JSON
  --yes            agree without being asked; without a terminal, what deletes
                   or installs something is refused without it
  --volume <dir>   folder of the projects (default: the Banc volume)
  --socket <path>  local endpoint of the service
  --log-dir <dir>  with `logs` and `report`, read only this folder
  --version        print the version
  --help           print this help

Exit code
  0  it is done, or all is well
  1  it failed, was refused, or `doctor` found a problem
  2  the command is not written correctly
  3  nothing was done, because nobody agreed

banc only acts on this machine, as you. It never makes another machine do
something: use it there too, over SSH for example.
";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Options {
    pub json: bool,
    pub yes: bool,
    pub volume: Option<PathBuf>,
    pub socket: Option<PathBuf>,
}

/// What to do about the proxies and media freed here, before opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freed {
    Ask,
    Fetch,
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub folder: PathBuf,
    /// The day and the camera. `None`: Banc works them out.
    pub place: Option<(u16, String)>,
    pub rushes_later: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Add {
    Files {
        paths: Vec<PathBuf>,
        /// Number of a group in the plan, and where it goes.
        sets: Vec<(usize, Choice)>,
        plan: bool,
        resolve: bool,
    },
    Resume {
        resolve: bool,
    },
    Forget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    List,
    Publish { comment: Option<String> },
    Restore { number: u32 },
}

/// What to do with the comments of an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    Show,
    Add,
    Remove,
}

/// A project begun without Banc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Import {
    File(PathBuf),
    GoOn,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Status,
    Doctor,
    Who,
    Projects,
    New {
        name: String,
    },
    Sync {
        name: String,
        originals: bool,
        freed: bool,
    },
    Media {
        name: String,
    },
    Find {
        name: String,
        words: String,
    },
    Ingest {
        name: String,
        card: Card,
        plan: bool,
    },
    Add {
        name: String,
        what: Add,
    },
    Cards {
        name: String,
    },
    SendRushes {
        name: String,
    },
    MoveCard {
        name: String,
        card: String,
        day: u16,
        camera: String,
    },
    ListCard {
        folder: PathBuf,
    },
    ReadClip {
        file: PathBuf,
    },
    RefileExports {
        name: String,
    },
    Keep {
        name: String,
        keep: Keep,
    },
    Free {
        name: String,
    },
    Open {
        name: String,
        close: bool,
        freed: Freed,
    },
    Import {
        name: String,
        step: Import,
        search: Option<PathBuf>,
        close: bool,
    },
    Versions {
        name: String,
        step: Step,
    },
    Review {
        name: String,
        what: Review,
        export: Option<i64>,
        start: Option<String>,
    },
    Proxies {
        name: String,
        link: bool,
    },
    BridgeCheck,
    Enroll {
        invite: InviteInput,
        name: Option<String>,
    },
    Update,
    Logs {
        lines: usize,
        follow: bool,
        dir: Option<PathBuf>,
    },
    Report {
        output: Option<PathBuf>,
        dir: Option<PathBuf>,
    },
    Help,
    Version,
}

const LINES: usize = 100;

/// The options of each command, besides --json and --socket.
const COMMANDS: [(&str, &[&str]); 28] = [
    ("status", &[]),
    ("doctor", &[]),
    ("update", &["yes"]),
    ("logs", &["lines", "follow", "log-dir"]),
    ("report", &["output", "log-dir"]),
    ("enroll", &["server", "key", "name"]),
    ("projects", &[]),
    ("who", &[]),
    ("new", &[]),
    ("sync", &["originals", "freed", "volume", "yes"]),
    ("media", &["volume"]),
    ("find", &["volume"]),
    (
        "ingest",
        &["day", "camera", "plan", "rushes-later", "volume", "yes"],
    ),
    ("send-rushes", &["volume"]),
    ("move-card", &["day", "camera", "volume"]),
    ("list-card", &[]),
    ("read-clip", &[]),
    (
        "add",
        &[
            "set", "plan", "resolve", "resume", "forget", "volume", "yes",
        ],
    ),
    ("cards", &["volume"]),
    ("refile-exports", &["volume"]),
    ("keep", &["volume", "yes"]),
    ("free", &["volume", "yes"]),
    (
        "open",
        &["close-project", "fetch-freed", "leave-freed", "volume"],
    ),
    (
        "import",
        &["search", "close-project", "done", "volume", "yes"],
    ),
    ("versions", &["publish", "comment", "restore", "volume"]),
    (
        "review",
        &["add", "remove", "export", "start", "volume", "yes"],
    ),
    ("proxies", &["link", "volume", "yes"]),
    ("bridge-check", &["yes"]),
];

/// `2=D03/CamB`, `4=none`.
fn set(text: &str) -> Option<(usize, Choice)> {
    let (number, to) = text.split_once('=')?;
    let number = number.trim().parse().ok().filter(|number| *number > 0)?;
    let to = to.trim().to_lowercase();
    let goes = match to.as_str() {
        "media" => Goes::Media,
        "audio" => Goes::Audio,
        "graphics" => Goes::Graphics,
        "none" => Goes::Nowhere,
        _ => {
            let (day, camera) = to.split_once('/')?;
            let choice = Choice {
                goes: Goes::Rushes,
                day: day.strip_prefix('d').unwrap_or(day).parse().ok()?,
                camera: camera
                    .strip_prefix("cam")
                    .unwrap_or(camera)
                    .trim_start_matches('_')
                    .to_uppercase(),
            };
            let is_whole = !choice.camera.is_empty();
            return is_whole.then_some((number, choice));
        }
    };
    let choice = Choice {
        goes,
        day: 1,
        camera: "A".to_owned(),
    };
    Some((number, choice))
}

pub fn parse(mut parser: lexopt::Parser) -> Result<(Options, Command), lexopt::Error> {
    use lexopt::prelude::*;

    let mut options = Options::default();
    let mut words: Vec<String> = Vec::new();
    let mut given: Vec<String> = Vec::new();
    let mut lines = LINES;
    let (mut log_dir, mut output): (Option<PathBuf>, Option<PathBuf>) = (None, None);
    let mut search: Option<PathBuf> = None;
    let (mut server, mut key, mut machine) = (None, None, None);
    let (mut day, mut camera) = (None, None);
    let (mut comment, mut restore) = (None, None);
    let (mut export, mut start) = (None, None);
    let mut sets = Vec::new();
    while let Some(arg) = parser.next()? {
        match arg {
            Long("help") | Short('h') => return Ok((options, Command::Help)),
            Long("version") | Short('V') => return Ok((options, Command::Version)),
            Long(option) => {
                let option = option.to_owned();
                match option.as_str() {
                    "json" => options.json = true,
                    "yes" => options.yes = true,
                    "follow" | "originals" | "freed" | "plan" | "close-project" | "fetch-freed"
                    | "leave-freed" | "publish" | "resolve" | "resume" | "forget" | "done"
                    | "add" | "remove" | "link" | "rushes-later" => {}
                    "set" => {
                        let text = parser.value()?.string()?;
                        let wrong = || format!("--set {text}: write 2=D03/CamB or 2=audio");
                        sets.push(set(&text).ok_or_else(wrong)?);
                    }
                    "search" => search = Some(parser.value()?.into()),
                    "volume" => options.volume = Some(parser.value()?.into()),
                    "socket" => options.socket = Some(parser.value()?.into()),
                    "log-dir" => log_dir = Some(parser.value()?.into()),
                    "output" => output = Some(parser.value()?.into()),
                    "lines" => lines = parser.value()?.parse()?,
                    "server" => server = Some(parser.value()?.string()?),
                    "key" => key = Some(parser.value()?.string()?),
                    "name" => machine = Some(parser.value()?.string()?),
                    "day" => day = Some(parser.value()?.parse()?),
                    "camera" => camera = Some(parser.value()?.string()?),
                    "comment" => comment = Some(parser.value()?.string()?),
                    "export" => export = Some(parser.value()?.parse()?),
                    "start" => start = Some(parser.value()?.string()?),
                    "restore" => restore = Some(parser.value()?.parse()?),
                    _ => return Err(lexopt::Error::UnexpectedOption(format!("--{option}"))),
                }
                given.push(option);
            }
            Value(value) => words.push(value.string()?),
            Short(_) => return Err(arg.unexpected()),
        }
    }
    let mut words = words.into_iter();
    let Some(command) = words.next() else {
        if let Some(option) = given.first() {
            return Err(format!("--{option} goes with a command").into());
        }
        return Ok((options, Command::Help));
    };
    if command == "help" {
        return Ok((options, Command::Help));
    }
    let Some((command, allowed)) = COMMANDS.iter().find(|(name, _)| *name == command) else {
        return Err(format!("unknown command `{command}`").into());
    };
    let common = ["json", "socket"];
    if let Some(option) = given
        .iter()
        .find(|option| !allowed.contains(&option.as_str()) && !common.contains(&option.as_str()))
    {
        return Err(format!("--{option} does not go with `{command}`").into());
    }
    let is_given = |option: &str| given.iter().any(|given| given == option);
    let mut needs = |what: &str| {
        words
            .next()
            .ok_or_else(|| lexopt::Error::from(format!("`{command}` needs {what}")))
    };
    let project = "the name of a project";
    let command = match *command {
        "status" => Command::Status,
        "doctor" => Command::Doctor,
        "update" => Command::Update,
        "logs" => Command::Logs {
            lines,
            follow: is_given("follow"),
            dir: log_dir,
        },
        "report" => Command::Report {
            output,
            dir: log_dir,
        },
        "enroll" => Command::Enroll {
            invite: match (server, key) {
                (Some(server), Some(key)) => InviteInput::Key { server, key },
                (None, None) => InviteInput::Link {
                    link: needs("a link, or --server and --key")?,
                },
                _ => return Err("--server goes with --key".into()),
            },
            name: machine,
        },
        "projects" => Command::Projects,
        "who" => Command::Who,
        "new" => Command::New {
            name: needs(project)?,
        },
        "sync" => {
            let (originals, freed) = (is_given("originals"), is_given("freed"));
            if originals && freed {
                return Err("--originals and --freed do not go together".into());
            }
            Command::Sync {
                name: needs(project)?,
                originals,
                freed,
            }
        }
        "media" => Command::Media {
            name: needs(project)?,
        },
        "find" => {
            let name = needs(project)?;
            let first = needs("what to look for")?;
            let words: Vec<_> = [first].into_iter().chain(words.by_ref()).collect();
            Command::Find {
                name,
                words: words.join(" "),
            }
        }
        "ingest" => {
            let place = match (day, camera) {
                (Some(day), Some(camera)) => Some((day, camera)),
                (None, None) if is_given("plan") => {
                    return Err("--plan needs --day and --camera".into())
                }
                (None, None) => None,
                _ => return Err("--day and --camera go together".into()),
            };
            Command::Ingest {
                name: needs(project)?,
                card: Card {
                    folder: needs("the folder of the card")?.into(),
                    place,
                    rushes_later: is_given("rushes-later"),
                },
                plan: is_given("plan"),
            }
        }
        "move-card" => Command::MoveCard {
            name: needs(project)?,
            card: needs("the folder of the card in the project")?,
            day: day.ok_or("`move-card` needs --day")?,
            camera: camera.ok_or("`move-card` needs --camera")?,
        },
        "list-card" => Command::ListCard {
            folder: needs("the folder of the card")?.into(),
        },
        "read-clip" => Command::ReadClip {
            file: needs("the file of the clip")?.into(),
        },
        "add" => {
            let name = needs(project)?;
            let (resume, forget) = (is_given("resume"), is_given("forget"));
            let resolve = is_given("resolve");
            let what = if resume || forget {
                if (resume && forget) || (forget && resolve) || is_given("plan") || !sets.is_empty()
                {
                    return Err("--resume goes only with --resolve, and --forget alone".into());
                }
                if resume {
                    Add::Resume { resolve }
                } else {
                    Add::Forget
                }
            } else {
                let first = needs("the files or folders to add")?;
                Add::Files {
                    paths: [first]
                        .into_iter()
                        .chain(words.by_ref())
                        .map(Into::into)
                        .collect(),
                    sets,
                    plan: is_given("plan"),
                    resolve,
                }
            };
            Command::Add { name, what }
        }
        "cards" => Command::Cards {
            name: needs(project)?,
        },
        "send-rushes" => Command::SendRushes {
            name: needs(project)?,
        },
        "refile-exports" => Command::RefileExports {
            name: needs(project)?,
        },
        "keep" => Command::Keep {
            name: needs(project)?,
            keep: match needs("`everything`, `proxies` or `nothing`")?.as_str() {
                "everything" => Keep::Everything,
                "proxies" => Keep::Proxies,
                "nothing" => Keep::Nothing,
                word => {
                    let wrong = "a machine keeps `everything`, `proxies` or `nothing`, not";
                    return Err(format!("{wrong} `{word}`").into());
                }
            },
        },
        "free" => Command::Free {
            name: needs(project)?,
        },
        "open" => Command::Open {
            name: needs(project)?,
            close: is_given("close-project"),
            freed: match (is_given("fetch-freed"), is_given("leave-freed")) {
                (false, false) => Freed::Ask,
                (true, false) => Freed::Fetch,
                (false, true) => Freed::Leave,
                _ => return Err("--fetch-freed and --leave-freed do not go together".into()),
            },
        },
        "import" => {
            let name = needs(project)?;
            let step = match (words.next(), is_given("done")) {
                (Some(file), false) => Import::File(file.into()),
                (None, false) => Import::GoOn,
                (None, true) if search.is_none() => Import::Done,
                _ => return Err("--done goes alone with the project".into()),
            };
            Command::Import {
                name,
                step,
                search,
                close: is_given("close-project"),
            }
        }
        "versions" => Command::Versions {
            name: needs(project)?,
            step: match (is_given("publish"), comment, restore) {
                (false, None, None) => Step::List,
                (true, comment, None) => Step::Publish { comment },
                (false, None, Some(number)) => Step::Restore { number },
                (false, Some(_), _) => return Err("--comment goes with --publish".into()),
                _ => return Err("--publish and --restore do not go together".into()),
            },
        },
        "review" => Command::Review {
            name: needs(project)?,
            what: match (is_given("add"), is_given("remove")) {
                (false, false) => Review::Show,
                (true, false) => Review::Add,
                (false, true) if export.is_none() && start.is_none() => Review::Remove,
                _ => return Err("--remove goes alone with the project".into()),
            },
            export,
            start,
        },
        "proxies" => Command::Proxies {
            name: needs(project)?,
            link: is_given("link"),
        },
        _ => Command::BridgeCheck,
    };
    if let Some(word) = words.next() {
        return Err(format!(
            "`{word}` is one word too many: put quotes around a name that has spaces"
        )
        .into());
    }
    Ok((options, command))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(args: &[&str]) -> Result<Command, String> {
        parse(lexopt::Parser::from_args(args))
            .map(|(_, command)| command)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn every_command_is_in_the_help_and_the_help_in_the_commands() {
        for (name, options) in COMMANDS {
            assert!(HELP.contains(&format!("\n  {name} ")), "{name}");
            for option in options {
                assert!(HELP.contains(&format!("--{option}")), "--{option}");
            }
        }
        assert!(HELP.is_ascii());
        assert!(HELP.lines().all(|line| line.len() <= 80));
    }

    #[test]
    fn every_command_is_understood() {
        let film = || "Film".to_owned();
        for (args, expected) in [
            (vec!["status"], Command::Status),
            (vec!["doctor"], Command::Doctor),
            (vec!["update", "--yes"], Command::Update),
            (vec!["projects"], Command::Projects),
            (vec!["who"], Command::Who),
            (vec!["new", "Film"], Command::New { name: film() }),
            (vec!["media", "Film"], Command::Media { name: film() }),
            (
                vec!["find", "Film", "d3", "iso800"],
                Command::Find {
                    name: film(),
                    words: "d3 iso800".to_owned(),
                },
            ),
            (vec!["cards", "Film"], Command::Cards { name: film() }),
            (
                vec!["send-rushes", "Film"],
                Command::SendRushes { name: film() },
            ),
            (
                vec!["keep", "Film", "nothing"],
                Command::Keep {
                    name: film(),
                    keep: Keep::Nothing,
                },
            ),
            (vec!["free", "Film"], Command::Free { name: film() }),
            (
                vec!["proxies", "Film", "--link"],
                Command::Proxies {
                    name: film(),
                    link: true,
                },
            ),
            (vec!["bridge-check"], Command::BridgeCheck),
            (vec![], Command::Help),
            (vec!["help"], Command::Help),
            (vec!["sync", "--help"], Command::Help),
            (vec!["--version"], Command::Version),
            (
                vec!["report"],
                Command::Report {
                    output: None,
                    dir: None,
                },
            ),
        ] {
            assert_eq!(command(&args), Ok(expected), "{args:?}");
        }
        assert_eq!(
            command(&["sync", "--originals", "--", "--freed"]),
            Ok(Command::Sync {
                name: "--freed".to_owned(),
                originals: true,
                freed: false
            })
        );
        assert_eq!(
            command(&["ingest", "Film", "/media/card", "--day=3", "--camera", "a"]),
            Ok(Command::Ingest {
                name: film(),
                card: Card {
                    folder: "/media/card".into(),
                    place: Some((3, "a".to_owned())),
                    rushes_later: false,
                },
                plan: false
            })
        );
        let words = "ingest Film /card --day 3 --camera a --rushes-later";
        assert!(matches!(
            command(&words.split(' ').collect::<Vec<_>>()),
            Ok(Command::Ingest {
                card: Card {
                    rushes_later: true,
                    ..
                },
                ..
            })
        ));
        assert_eq!(
            command(&["open", "Film", "--close-project", "--leave-freed"]),
            Ok(Command::Open {
                name: film(),
                close: true,
                freed: Freed::Leave
            })
        );
        assert_eq!(
            command(&["logs", "--lines", "5", "--follow"]),
            Ok(Command::Logs {
                lines: 5,
                follow: true,
                dir: None
            })
        );
    }

    #[test]
    fn exports_put_back_in_their_folder() {
        let name = "Film".to_owned();
        assert_eq!(
            command(&["refile-exports", "Film"]),
            Ok(Command::RefileExports { name })
        );
        assert!(command(&["refile-exports"]).is_err());
    }

    #[test]
    fn a_project_begun_without_banc() {
        let import = |step, search: Option<&str>, close| {
            Ok(Command::Import {
                name: "Film".to_owned(),
                step,
                search: search.map(Into::into),
                close,
            })
        };
        let file = || Import::File("/a/Film.drp".into());
        assert_eq!(
            command(&["import", "Film", "/a/Film.drp"]),
            import(file(), None, false)
        );
        assert_eq!(
            command(&[
                "import",
                "Film",
                "/a/Film.drp",
                "--search",
                "/b",
                "--close-project"
            ]),
            import(file(), Some("/b"), true)
        );
        assert_eq!(
            command(&["import", "Film"]),
            import(Import::GoOn, None, false)
        );
        assert_eq!(
            command(&["import", "Film", "--done"]),
            import(Import::Done, None, false)
        );
        for wrong in [
            &["import"][..],
            &["import", "Film", "/a/Film.drp", "--done"],
            &["import", "Film", "--done", "--search", "/b"],
            &["import", "Film", "a.drp", "b"],
        ] {
            assert!(command(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn files_are_added_with_the_choices_of_the_person() {
        let add = |args: &[&str]| match command(&[&["add", "Film"], args].concat()) {
            Ok(Command::Add { what, .. }) => Ok(what),
            other => Err(other),
        };
        let rushes = |day, camera: &str| Choice {
            goes: Goes::Rushes,
            day,
            camera: camera.to_owned(),
        };
        let args = [
            "/card",
            "a.wav",
            "--set",
            "1=D03/CamB",
            "--set=2=none",
            "--resolve",
        ];
        let Ok(Add::Files {
            paths,
            sets,
            plan,
            resolve,
        }) = add(&args)
        else {
            panic!("files");
        };
        assert_eq!(paths, [PathBuf::from("/card"), "a.wav".into()]);
        assert_eq!(sets[0], (1, rushes(3, "B")));
        assert_eq!((sets[1].0, sets[1].1.goes), (2, Goes::Nowhere));
        assert!(!plan && resolve);
        assert_eq!(set("4=12/drone"), Some((4, rushes(12, "DRONE"))));
        for wrong in ["", "1", "0=audio", "x=audio", "1=films", "1=D/A", "1=3/cam"] {
            assert_eq!(set(wrong), None, "{wrong}");
        }
        assert_eq!(add(&["--resume"]), Ok(Add::Resume { resolve: false }));
        assert_eq!(add(&["--forget"]), Ok(Add::Forget));
        for wrong in [
            &[][..],
            &["--resume", "/card"],
            &["--resume", "--forget"],
            &["--resume", "--plan"],
            &["/card", "--set", "1"],
        ] {
            assert!(add(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn versions_do_one_thing() {
        let step = |args: &[&str]| match command(&[&["versions", "Film"], args].concat()) {
            Ok(Command::Versions { step, .. }) => Ok(step),
            other => Err(other),
        };
        assert_eq!(step(&[]), Ok(Step::List));
        let comment = Some("rough cut".to_owned());
        assert_eq!(
            step(&["--publish", "--comment", "rough cut"]),
            Ok(Step::Publish { comment })
        );
        assert_eq!(step(&["--restore", "4"]), Ok(Step::Restore { number: 4 }));
        for wrong in [
            &["--comment", "a"][..],
            &["--publish", "--restore", "1"],
            &["--restore", "x"],
        ] {
            assert!(step(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_review_is_shown_added_or_taken_away() {
        let review = |args: &[&str]| match command(&[&["review", "Film"], args].concat()) {
            Ok(Command::Review {
                what,
                export,
                start,
                ..
            }) => Ok((what, export, start)),
            other => Err(other),
        };
        assert_eq!(review(&[]), Ok((Review::Show, None, None)));
        let start = Some("01:00:00:00".to_owned());
        assert_eq!(
            review(&["--add", "--export", "3", "--start", "01:00:00:00"]),
            Ok((Review::Add, Some(3), start))
        );
        assert_eq!(review(&["--remove"]), Ok((Review::Remove, None, None)));
        for wrong in [
            &["--add", "--remove"][..],
            &["--remove", "--export", "3"],
            &["--export", "film"],
        ] {
            assert!(review(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn an_invitation() {
        let link = "banc://join?u=x".to_owned();
        assert_eq!(
            command(&["enroll", "banc://join?u=x", "--name", "MAC"]),
            Ok(Command::Enroll {
                invite: InviteInput::Link { link },
                name: Some("MAC".to_owned())
            })
        );
        assert!(command(&["enroll", "--server", "https://a", "--key", "b"]).is_ok());
        assert!(command(&["enroll", "--server", "https://a"]).is_err());
        assert!(command(&["enroll"]).is_err());
    }

    #[test]
    fn refusals_say_what_is_wrong() {
        for (args, expected) in [
            (vec!["machines"], "unknown command `machines`"),
            (vec!["sync"], "needs the name of a project"),
            (vec!["sync", "Film", "2"], "quotes"),
            (vec!["status", "--yes"], "--yes does not go with `status`"),
            (vec!["keep", "Film"], "`everything`"),
            (vec!["keep", "Film", "all"], "not `all`"),
            (vec!["free", "Film", "--force"], "--force"),
            (vec!["--yes"], "--yes goes with a command"),
            (vec!["ingest", "Film", "/c", "--camera", "a"], "--day"),
            (vec!["sync", "Film", "--originals", "--freed"], "together"),
            (
                vec!["open", "Film", "--fetch-freed", "--leave-freed"],
                "together",
            ),
        ] {
            let error = command(&args).unwrap_err();
            assert!(error.contains(expected), "{args:?}: {error}");
        }
    }
}
