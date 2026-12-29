//! Command-line options.

use std::ffi::OsString;
use std::path::PathBuf;

use banc_agent::project::ingest::Telling;
use banc_proto::project::Keep;

pub const HELP: &str = "\
banc-agent: Banc system service

Usage:
  banc-agent [options]                     run the agent
  banc-agent enroll <link> [--name <name>] join a team with an invitation link
  banc-agent enroll --server <url> --key <key> [--name <name>]
  banc-agent status                        show the agent's state
  banc-agent publish <file>                share a file and print its hash
  banc-agent fetch <hash> <destination>    fetch a shared file under a new name
  banc-agent project list                  show the team's projects
  banc-agent project templates             show the templates for new projects
  banc-agent project create [--template <id>] <name>
                                           create a project
  banc-agent project sync [--originals] [--automatic] [--volume <dir>] <name>
                                           publish and fetch its files
  banc-agent project sync --listed [--volume <dir>] <name>
                                           the same, and fetch the files that a
                                           JSON list on standard input names
  banc-agent project sync --freed [--volume <dir>] <name>
                                           the same, and fetch the proxies and
                                           media that were freed here
  banc-agent project keep [--volume <dir>] <name> everything|proxies|nothing
                                           choose what this workstation keeps of
                                           it, then fetch and free accordingly
  banc-agent project free --look [--volume <dir>] <name>
                                           list the files that could be deleted
                                           here to free some space, and why the
                                           others cannot; changes nothing
  banc-agent project free [--volume <dir>] <name>
                                           delete here the files of a JSON list
                                           on standard input, as --look gives
                                           them, once a depot proves that it
                                           holds them
  banc-agent project media [--volume <dir>] <name>
  banc-agent project clips [--volume <dir>] <name> [<word>...]
                                           what the project holds and what is
                                           here, by folder; changes nothing
  banc-agent project note [--volume <dir>] <name>
                                           say that a clip is a good take, with
                                           a few words: path, good and text, in JSON
                                           on standard input
  banc-agent project originals [--volume <dir>] <name>
                                           show what fetching the files of a
                                           timeline takes, from a JSON list of
                                           their paths on standard input
  banc-agent project consolidate [--volume <dir>] <name>
                                           copy files from elsewhere into the
                                           project and publish them, from a JSON
                                           list on standard input
  banc-agent project existing --look [--volume <dir>] <name>
                                           show what bringing in the files of a
                                           project begun without Banc takes, from
                                           a JSON request on standard input;
                                           changes nothing
  banc-agent project existing [--volume <dir>] <name>
                                           copy them into the project and publish
                                           them
  banc-agent project export [--volume <dir>] <name>
                                           the same for finished renders, which
                                           go to the exports of the project
  banc-agent project rushes [--volume <dir>] <name>
  banc-agent project importable [--volume <dir>] <name>
                                           list the copied cards that Resolve can
                                           import
  banc-agent project restore --revision <n> --base <n> <name> <path>
                                           publish an old revision of a file
                                           again; <base> is the current one
  banc-agent project hand-over [--volume <dir>]
                                           publish every project of this machine
                                           and send what the others need to the
                                           cache of the server, before turning
                                           this machine off
  banc-agent ingest --day <n> --camera <name> [--volume <dir>] <project> <folder>
                                           copy a card into its rushes, in a
                                           folder of its own, and send each
                                           clip once it is verified, the
                                           proxies of the camera first
             --rushes-later                only send the proxies for now
  banc-agent ingest [--rushes-later] [--volume <dir>] <project> <folder>
                                           the same with the day and the camera
                                           that Banc works out; what it cannot
                                           know, it asks instead of copying
  banc-agent ingest --move --day <n> --camera <name> [--volume <dir>] <project> <card>
                                           put a copied card, such as
                                           01_RUSHES/D03/CAM_A/CARD_01, under
                                           another day or camera, as long as
                                           the team has nothing of it
  banc-agent list-card <folder>            print the names, sizes and dates of a
                                           card, and what Banc reads in them
  banc-agent ingest --send-rushes [--volume <dir>] <project>
                                           send the rushes that were held back
  banc-agent ingest --plan --day <n> --camera <name> [--volume <dir>] <project> <folder>
                                           show the folder it would go to
  banc-agent ingest --cards [--volume <dir>] <project>
                                           list the camera cards that are plugged
                                           in, and those already copied
  banc-agent ingest --check [--seen | --news] [--volume <dir>] <project>
                                           show which cards can be formatted;
                                           --seen: a person reads it, --news:
                                           only the safe ones that nobody was
                                           told about
  banc-agent drop plan [--volume <dir>] <project>
                                           show how Banc sorts the files and
                                           folders of a JSON object on standard
                                           input, and where each would go
  banc-agent drop copy [--volume <dir>] <project>
                                           copy them there and publish them
  banc-agent drop look|resume|forget [--volume <dir>] <project>
                                           show the copy that did not end, go on
                                           with it, or give it up
  banc-agent backup open <file> <folder>   open a backup of the server, with the
                                           recovery code of the admin key read
                                           from standard input, into a new folder
  banc-agent update                        install the latest version now
  banc-agent service install|uninstall     register or remove the system service
  banc-agent update-apply <file>           install a downloaded update (started by the agent)
  banc-agent package-setup|package-remove  put the programs of the Linux package in
                                           place, or remove them (run by its
                                           scripts)

Options:
  --volume <dir>     folder of the projects (default: the Banc volume)
  --originals        also fetch the rushes and exports
  --automatic        nobody asked: leave a rush, a proxy or an export alone
                     until nothing was written to it for a minute
  --by-hand          with `project sync`, someone reads the report: no
                     notification for a conflict found here
  --state-dir <dir>  data folder (default: the system one; secrets go there too)
  --socket <path>    local endpoint of the agent
  --log-dir <dir>    write the logs to this folder
  --stderr           also copy the logs to standard error
  --service          started by the service manager
  --version          print the version
  --help             print this help
";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub log_dir: Option<PathBuf>,
    pub state_dir: Option<PathBuf>,
    pub socket: Option<PathBuf>,
    pub stderr: bool,
    pub service: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Invite {
    Link(String),
    Key { server: String, key: String },
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProjectAction {
    List,
    Templates,
    Create {
        name: String,
        template: Option<i64>,
    },
    Sync {
        name: String,
        volume: Option<PathBuf>,
        originals: bool,
        automatic: bool,
        /// Paths of the project come on standard input.
        listed: bool,
        freed: bool,
        /// Someone reads the report.
        by_hand: bool,
    },
    Keep {
        name: String,
        volume: Option<PathBuf>,
        keep: Keep,
    },
    Free {
        name: String,
        volume: Option<PathBuf>,
        /// Otherwise the files to delete come on standard input.
        look: bool,
    },
    Media {
        name: String,
        volume: Option<PathBuf>,
    },
    Clips {
        name: String,
        /// All of them, without any.
        words: String,
        volume: Option<PathBuf>,
    },
    /// What a person says of a clip, from standard input.
    Note {
        name: String,
        volume: Option<PathBuf>,
    },
    Originals {
        name: String,
        volume: Option<PathBuf>,
    },
    Consolidate {
        name: String,
        volume: Option<PathBuf>,
        /// The files are finished renders: they go to the folder of the exports.
        exports: bool,
    },
    /// The files come on standard input.
    Existing {
        name: String,
        volume: Option<PathBuf>,
        /// Otherwise they are copied.
        look: bool,
    },
    Rushes {
        name: String,
        volume: Option<PathBuf>,
    },
    /// Puts in the folder of the exports those that are in one like it.
    RefileExports {
        name: String,
        volume: Option<PathBuf>,
    },
    Importable {
        name: String,
        volume: Option<PathBuf>,
    },
    HandOver {
        volume: Option<PathBuf>,
    },
    Restore {
        name: String,
        path: String,
        revision: u32,
        /// The current revision, as the person saw it.
        base: u32,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum IngestAction {
    /// `plan`: only shows where the card would go.
    Copy {
        source: PathBuf,
        day: u16,
        camera: String,
        plan: bool,
        rushes_later: bool,
    },
    /// The day and the camera are worked out.
    Auto {
        source: PathBuf,
        rushes_later: bool,
    },
    Move {
        folder: String,
        day: u16,
        camera: String,
    },
    /// The rushes held back until now.
    SendRushes,
    Check {
        telling: Telling,
    },
    /// The cards that are plugged in.
    Cards,
}

/// What people drop on a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAction {
    /// The paths, and the decisions of the person, come on standard input.
    Plan,
    Copy,
    /// The copy that did not end.
    Look,
    Resume,
    Forget,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run(Options),
    Enroll {
        invite: Invite,
        name: Option<String>,
        socket: Option<PathBuf>,
    },
    Status {
        socket: Option<PathBuf>,
    },
    Publish {
        file: PathBuf,
        socket: Option<PathBuf>,
    },
    Fetch {
        hash: banc_blobs::Hash,
        destination: PathBuf,
        socket: Option<PathBuf>,
    },
    Project {
        action: ProjectAction,
        socket: Option<PathBuf>,
    },
    Ingest {
        project: String,
        volume: Option<PathBuf>,
        action: IngestAction,
        socket: Option<PathBuf>,
    },
    ListCard {
        folder: PathBuf,
    },
    Drop {
        project: String,
        volume: Option<PathBuf>,
        action: DropAction,
        socket: Option<PathBuf>,
    },
    OpenBackup {
        file: PathBuf,
        folder: PathBuf,
    },
    Update {
        socket: Option<PathBuf>,
    },
    InstallService,
    UninstallService,
    ApplyUpdate(PathBuf),
    /// Run by launchd, for the agent.
    ReloadService,
    /// Run by the scripts of the Linux package.
    SetUpPackage,
    RemovePackage,
    Help,
    Version,
}

fn text(value: OsString) -> Result<String, lexopt::Error> {
    value.into_string().map_err(lexopt::Error::NonUnicodeValue)
}

pub fn parse(mut parser: lexopt::Parser) -> Result<Command, lexopt::Error> {
    use lexopt::prelude::*;

    let mut options = Options::default();
    let mut subcommand: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut name = None;
    let mut server = None;
    let mut key = None;
    let mut volume: Option<PathBuf> = None;
    let mut originals = false;
    let mut automatic = false;
    let mut listed = false;
    let mut freed = false;
    let mut by_hand = false;
    let mut look = false;
    let mut day: Option<u16> = None;
    let mut camera = None;
    let mut check = false;
    let mut cards = false;
    let mut plan = false;
    let mut rushes_later = false;
    let mut send_rushes = false;
    let mut moves = false;
    let mut seen = false;
    let mut news = false;
    let mut template: Option<i64> = None;
    let mut revision: Option<u32> = None;
    let mut base: Option<u32> = None;
    while let Some(arg) = parser.next()? {
        match arg {
            Long("log-dir") => options.log_dir = Some(parser.value()?.into()),
            Long("state-dir") => options.state_dir = Some(parser.value()?.into()),
            Long("socket") => options.socket = Some(parser.value()?.into()),
            Long("stderr") => options.stderr = true,
            Long("service") => options.service = true,
            Long("name") => name = Some(text(parser.value()?)?),
            Long("server") => server = Some(text(parser.value()?)?),
            Long("key") => key = Some(text(parser.value()?)?),
            Long("volume") => volume = Some(parser.value()?.into()),
            Long("originals") => originals = true,
            Long("automatic") => automatic = true,
            Long("listed") => listed = true,
            Long("freed") => freed = true,
            Long("by-hand") => by_hand = true,
            Long("seen") => seen = true,
            Long("news") => news = true,
            Long("look") => look = true,
            Long("day") => day = Some(parser.value()?.parse()?),
            Long("camera") => camera = Some(text(parser.value()?)?),
            Long("check") => check = true,
            Long("cards") => cards = true,
            Long("plan") => plan = true,
            Long("rushes-later") => rushes_later = true,
            Long("send-rushes") => send_rushes = true,
            Long("move") => moves = true,
            Long("template") => template = Some(parser.value()?.parse()?),
            Long("revision") => revision = Some(parser.value()?.parse()?),
            Long("base") => base = Some(parser.value()?.parse()?),
            Long("version") => return Ok(Command::Version),
            Long("help") => return Ok(Command::Help),
            Value(value) if subcommand.is_none() => subcommand = Some(text(value)?),
            Value(value) => positional.push(text(value)?),
            _ => return Err(arg.unexpected()),
        }
    }
    let socket = options.socket.clone();
    let project = |wanted: &str| {
        subcommand.as_deref() == Some("project")
            && positional.first().is_some_and(|action| action == wanted)
    };
    let ingests = subcommand.as_deref() == Some("ingest");
    if (originals || automatic) && !project("sync") {
        return Err("--originals and --automatic go with `project sync`".into());
    }
    if listed && (originals || automatic || !project("sync")) {
        return Err("--listed goes with `project sync`, alone".into());
    }
    if freed && (originals || automatic || listed || !project("sync")) {
        return Err("--freed goes with `project sync`, alone".into());
    }
    if by_hand && (automatic || !project("sync")) {
        return Err("--by-hand goes with `project sync`, without --automatic".into());
    }
    if (seen || news) && !(check && seen != news) {
        return Err("--seen or --news goes with `ingest --check`".into());
    }
    if look && !project("free") && !project("existing") {
        return Err("--look goes with `project free` and `project existing`".into());
    }
    let in_folder = [
        "sync",
        "originals",
        "media",
        "clips",
        "note",
        "free",
        "keep",
        "consolidate",
        "existing",
        "export",
        "rushes",
        "importable",
        "hand-over",
    ]
    .into_iter()
    .any(project);
    let drops = subcommand.as_deref() == Some("drop");
    if volume.is_some() && !in_folder && !ingests && !drops {
        return Err("--volume goes with the folder of a project, `ingest` and `drop`".into());
    }
    if (day.is_some() || camera.is_some() || check || plan) && !ingests {
        return Err("--day, --camera, --check and --plan go with `ingest`".into());
    }
    let alone = !check && !plan && !send_rushes && !moves && !rushes_later;
    if cards && !(ingests && alone && day.is_none() && camera.is_none()) {
        return Err("--cards goes with `ingest`, alone".into());
    }
    let copies = ingests && !check && !send_rushes && !moves && !cards;
    if rushes_later && !copies {
        return Err("--rushes-later goes with the copy of `ingest`".into());
    }
    if send_rushes && (!ingests || check || plan || day.is_some() || camera.is_some()) {
        return Err("--send-rushes goes with `ingest`, alone".into());
    }
    if moves && (!ingests || check || plan || send_rushes || day.is_none() || camera.is_none()) {
        return Err("--move goes with `ingest`, --day and --camera".into());
    }
    if template.is_some() && !project("create") {
        return Err("--template goes with `project create`".into());
    }
    if (revision.is_some() || base.is_some()) && !project("restore") {
        return Err("--revision and --base go with `project restore`".into());
    }
    match (subcommand.as_deref(), positional.as_slice()) {
        (None, []) => {
            if name.is_some() || server.is_some() || key.is_some() {
                return Err("--name, --server and --key go with `enroll`".into());
            }
            Ok(Command::Run(options))
        }
        (Some("enroll"), [link]) if server.is_none() && key.is_none() => Ok(Command::Enroll {
            invite: Invite::Link(link.clone()),
            name,
            socket,
        }),
        (Some("enroll"), []) => match (server, key) {
            (Some(server), Some(key)) => Ok(Command::Enroll {
                invite: Invite::Key { server, key },
                name,
                socket,
            }),
            _ => Err("enroll needs a link, or --server and --key".into()),
        },
        (Some("publish"), [file]) => Ok(Command::Publish {
            file: file.into(),
            socket,
        }),
        (Some("fetch"), [hash, destination]) => Ok(Command::Fetch {
            hash: hash
                .parse()
                .map_err(|_| lexopt::Error::from("invalid BLAKE3 hash"))?,
            destination: destination.into(),
            socket,
        }),
        (Some("status"), []) => Ok(Command::Status { socket }),
        (Some("update"), []) => Ok(Command::Update { socket }),
        (Some("project"), [action]) if action == "list" => Ok(Command::Project {
            action: ProjectAction::List,
            socket,
        }),
        (Some("project"), [action]) if action == "templates" => Ok(Command::Project {
            action: ProjectAction::Templates,
            socket,
        }),
        (Some("project"), [action]) if action == "hand-over" => Ok(Command::Project {
            action: ProjectAction::HandOver { volume },
            socket,
        }),
        (Some("project"), [action, name]) if action == "create" => Ok(Command::Project {
            action: ProjectAction::Create {
                name: name.clone(),
                template,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "sync" => Ok(Command::Project {
            action: ProjectAction::Sync {
                name: name.clone(),
                volume,
                originals,
                automatic,
                listed,
                freed,
                by_hand,
            },
            socket,
        }),
        (Some("project"), [action, name, keep]) if action == "keep" => Ok(Command::Project {
            action: ProjectAction::Keep {
                name: name.clone(),
                volume,
                keep: parse_keep(keep)?,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "free" => Ok(Command::Project {
            action: ProjectAction::Free {
                name: name.clone(),
                volume,
                look,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "media" => Ok(Command::Project {
            action: ProjectAction::Media {
                name: name.clone(),
                volume,
            },
            socket,
        }),
        (Some("project"), [action, name, words @ ..]) if action == "clips" => {
            Ok(Command::Project {
                action: ProjectAction::Clips {
                    name: name.clone(),
                    words: words.join(" "),
                    volume,
                },
                socket,
            })
        }
        (Some("project"), [action, name]) if action == "note" => Ok(Command::Project {
            action: ProjectAction::Note {
                name: name.clone(),
                volume,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "originals" => Ok(Command::Project {
            action: ProjectAction::Originals {
                name: name.clone(),
                volume,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "consolidate" || action == "export" => {
            Ok(Command::Project {
                action: ProjectAction::Consolidate {
                    name: name.clone(),
                    volume,
                    exports: action == "export",
                },
                socket,
            })
        }
        (Some("project"), [action, name]) if action == "existing" => Ok(Command::Project {
            action: ProjectAction::Existing {
                name: name.clone(),
                volume,
                look,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "rushes" => Ok(Command::Project {
            action: ProjectAction::Rushes {
                name: name.clone(),
                volume,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "refile-exports" => Ok(Command::Project {
            action: ProjectAction::RefileExports {
                name: name.clone(),
                volume,
            },
            socket,
        }),
        (Some("project"), [action, name]) if action == "importable" => Ok(Command::Project {
            action: ProjectAction::Importable {
                name: name.clone(),
                volume,
            },
            socket,
        }),
        (Some("project"), [action, name, path]) if action == "restore" => match (revision, base) {
            (Some(revision), Some(base)) => Ok(Command::Project {
                action: ProjectAction::Restore {
                    name: name.clone(),
                    path: path.clone(),
                    revision,
                    base,
                },
                socket,
            }),
            _ => Err("restore needs --revision and --base".into()),
        },
        (Some("backup"), [action, file, folder]) if action == "open" => Ok(Command::OpenBackup {
            file: file.into(),
            folder: folder.into(),
        }),
        (Some("ingest"), [project]) if check && !plan && day.is_none() && camera.is_none() => {
            Ok(Command::Ingest {
                project: project.clone(),
                volume,
                action: IngestAction::Check {
                    telling: if news {
                        Telling::News
                    } else if seen {
                        Telling::Seen
                    } else {
                        Telling::Nothing
                    },
                },
                socket,
            })
        }
        (Some("ingest"), [project]) if cards => Ok(Command::Ingest {
            project: project.clone(),
            volume,
            action: IngestAction::Cards,
            socket,
        }),
        (Some("ingest"), [project]) if send_rushes => Ok(Command::Ingest {
            project: project.clone(),
            volume,
            action: IngestAction::SendRushes,
            socket,
        }),
        (Some("ingest"), [project, source]) if copies => match (day, camera) {
            (Some(day), Some(camera)) => Ok(Command::Ingest {
                project: project.clone(),
                volume,
                action: IngestAction::Copy {
                    source: source.into(),
                    day,
                    camera,
                    plan,
                    rushes_later,
                },
                socket,
            }),
            (None, None) if !plan => Ok(Command::Ingest {
                project: project.clone(),
                volume,
                action: IngestAction::Auto {
                    source: source.into(),
                    rushes_later,
                },
                socket,
            }),
            _ => Err("--day and --camera go together, and --plan needs them".into()),
        },
        (Some("ingest"), [project, folder]) => match (day, camera) {
            (Some(day), Some(camera)) if moves => Ok(Command::Ingest {
                project: project.clone(),
                volume,
                action: IngestAction::Move {
                    folder: folder.clone(),
                    day,
                    camera,
                },
                socket,
            }),
            _ => Err("--check, --cards and --send-rushes take a project only".into()),
        },
        (Some("list-card"), [folder]) => Ok(Command::ListCard {
            folder: folder.into(),
        }),
        (Some("drop"), [action, project]) => Ok(Command::Drop {
            project: project.clone(),
            volume,
            action: match action.as_str() {
                "plan" => DropAction::Plan,
                "copy" => DropAction::Copy,
                "look" => DropAction::Look,
                "resume" => DropAction::Resume,
                "forget" => DropAction::Forget,
                _ => return Err("drop needs plan, copy, look, resume or forget".into()),
            },
            socket,
        }),
        (Some("service"), [action]) if action == "install" => Ok(Command::InstallService),
        (Some("service"), [action]) if action == "uninstall" => Ok(Command::UninstallService),
        (Some(banc_agent::reload::COMMAND), []) => Ok(Command::ReloadService),
        (Some(banc_agent::update::APPLY_COMMAND), [file]) => {
            Ok(Command::ApplyUpdate(PathBuf::from(file)))
        }
        (Some(banc_agent::package::SETUP_COMMAND), []) => Ok(Command::SetUpPackage),
        (Some(banc_agent::package::REMOVE_COMMAND), []) => Ok(Command::RemovePackage),
        (Some(other), _) => Err(format!("unknown command or arguments: {other}").into()),
        (None, _) => Err("unexpected arguments".into()),
    }
}

fn parse_keep(text: &str) -> Result<Keep, lexopt::Error> {
    match text {
        "everything" => Ok(Keep::Everything),
        "proxies" => Ok(Keep::Proxies),
        "nothing" => Ok(Keep::Nothing),
        _ => Err("a workstation keeps everything, proxies or nothing".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command, lexopt::Error> {
        parse(lexopt::Parser::from_args(args))
    }

    #[test]
    fn keep_takes_one_of_three_words() {
        for (word, keep) in [
            ("everything", Keep::Everything),
            ("proxies", Keep::Proxies),
            ("nothing", Keep::Nothing),
        ] {
            let args = ["project", "keep", "--volume", "/v", "Film", word];
            let action = ProjectAction::Keep {
                name: "Film".to_owned(),
                volume: Some("/v".into()),
                keep,
            };
            let expected = Command::Project {
                action,
                socket: None,
            };
            assert_eq!(parse_args(&args).unwrap(), expected);
        }
        for wrong in [
            &["project", "keep", "Film"][..],
            &["project", "keep", "Film", "x"],
        ] {
            assert!(parse_args(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn freeing_looks_or_deletes_and_nothing_mixes_them_up() {
        for (args, look) in [
            (&["project", "free", "--look", "Film"][..], true),
            (&["project", "free", "Film"], false),
        ] {
            let expected = Command::Project {
                action: ProjectAction::Free {
                    name: "Film".to_owned(),
                    volume: None,
                    look,
                },
                socket: None,
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        for wrong in [
            &["project", "free"][..],
            &["project", "sync", "--look", "Film"],
            &["project", "free", "--freed", "Film"],
            &["project", "sync", "--freed", "--automatic", "Film"],
        ] {
            assert!(parse_args(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn the_media_of_a_project_take_a_folder() {
        let args = ["project", "clips", "--", "Film", "--iso", "d3"];
        let expected = Command::Project {
            action: ProjectAction::Clips {
                name: "Film".to_owned(),
                words: "--iso d3".to_owned(),
                volume: None,
            },
            socket: None,
        };
        assert_eq!(parse_args(&args).unwrap(), expected);
        let args = ["project", "media", "--volume", "/v", "--", "Film"];
        let expected = Command::Project {
            action: ProjectAction::Media {
                name: "Film".to_owned(),
                volume: Some("/v".into()),
            },
            socket: None,
        };
        assert_eq!(parse_args(&args).unwrap(), expected);
        assert!(parse_args(&["project", "media"]).is_err());
        let expected = Command::Project {
            action: ProjectAction::Note {
                name: "Film".to_owned(),
                volume: Some("/v".into()),
            },
            socket: None,
        };
        let args = ["project", "note", "--volume", "/v", "--", "Film"];
        assert_eq!(parse_args(&args).unwrap(), expected);
    }

    #[test]
    fn consolidating_takes_a_project_and_a_folder() {
        for (action, exports) in [("consolidate", false), ("export", true)] {
            let args = ["project", action, "--volume", "/v", "--", "Film"];
            let expected = Command::Project {
                action: ProjectAction::Consolidate {
                    name: "Film".to_owned(),
                    volume: Some("/v".into()),
                    exports,
                },
                socket: None,
            };
            assert_eq!(parse_args(&args).unwrap(), expected);
        }
        assert!(parse_args(&["project", "consolidate"]).is_err());
        for look in [true, false] {
            let args = ["project", "existing", "Film", "--look"];
            let expected = Command::Project {
                action: ProjectAction::Existing {
                    name: "Film".to_owned(),
                    volume: None,
                    look,
                },
                socket: None,
            };
            assert_eq!(
                parse_args(&args[..3 + usize::from(look)]).unwrap(),
                expected
            );
        }
        assert!(parse_args(&["project", "consolidate", "--originals", "Film"]).is_err());
    }

    #[test]
    fn restoring_names_both_revisions() {
        let args = ["project", "restore", "--revision", "2", "--base=5"];
        let whole = [&args[..], &["--", "Film", "-logo.png"]].concat();
        let expected = Command::Project {
            action: ProjectAction::Restore {
                name: "Film".to_owned(),
                path: "-logo.png".to_owned(),
                revision: 2,
                base: 5,
            },
            socket: None,
        };
        assert_eq!(parse_args(&whole).unwrap(), expected);
        for wrong in [
            &["project", "restore", "--revision", "2", "Film", "a.png"][..],
            &[
                "project",
                "restore",
                "--revision=-1",
                "--base=1",
                "Film",
                "a",
            ],
            &["project", "sync", "--base", "2", "Film"],
        ] {
            assert!(parse_args(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn run_options() {
        assert_eq!(parse_args(&[]).unwrap(), Command::Run(Options::default()));
        let command = parse_args(&[
            "--log-dir",
            "/tmp/logs",
            "--state-dir",
            "/tmp/state",
            "--socket",
            "/tmp/a.sock",
            "--stderr",
            "--service",
        ])
        .unwrap();
        let expected = Options {
            log_dir: Some(PathBuf::from("/tmp/logs")),
            state_dir: Some(PathBuf::from("/tmp/state")),
            socket: Some(PathBuf::from("/tmp/a.sock")),
            stderr: true,
            service: true,
        };
        assert_eq!(command, Command::Run(expected));
    }

    #[test]
    fn enroll_forms() {
        assert_eq!(
            parse_args(&["enroll", "banc://join?u=x", "--name", "Station 3"]).unwrap(),
            Command::Enroll {
                invite: Invite::Link("banc://join?u=x".to_owned()),
                name: Some("Station 3".to_owned()),
                socket: None,
            }
        );
        assert_eq!(
            parse_args(&[
                "enroll",
                "--server",
                "https://b",
                "--key",
                "k-f",
                "--socket",
                "/s"
            ])
            .unwrap(),
            Command::Enroll {
                invite: Invite::Key {
                    server: "https://b".to_owned(),
                    key: "k-f".to_owned()
                },
                name: None,
                socket: Some(PathBuf::from("/s")),
            }
        );
        assert!(parse_args(&["enroll"]).is_err());
        assert!(parse_args(&["enroll", "--server", "https://b"]).is_err());
        assert!(parse_args(&["enroll", "link", "--key", "k"]).is_err());
    }

    #[test]
    fn other_commands() {
        let hash = banc_blobs::Hash::of(b"data");
        assert_eq!(
            parse_args(&["publish", "file"]).unwrap(),
            Command::Publish {
                file: "file".into(),
                socket: None
            }
        );
        assert_eq!(
            parse_args(&["fetch", &hash.to_string(), "file", "--socket", "/s"]).unwrap(),
            Command::Fetch {
                hash,
                destination: "file".into(),
                socket: Some("/s".into())
            }
        );
        assert!(parse_args(&["fetch", "../", "file"]).is_err());
        assert_eq!(
            parse_args(&["status"]).unwrap(),
            Command::Status { socket: None }
        );
        assert_eq!(
            parse_args(&["update"]).unwrap(),
            Command::Update { socket: None }
        );
        assert_eq!(
            parse_args(&["service", "install"]).unwrap(),
            Command::InstallService
        );
        assert_eq!(
            parse_args(&["service", "uninstall"]).unwrap(),
            Command::UninstallService
        );
        assert_eq!(
            parse_args(&["update-apply", "/a/pending.json"]).unwrap(),
            Command::ApplyUpdate(PathBuf::from("/a/pending.json"))
        );
        assert_eq!(
            parse_args(&["service-reload"]).unwrap(),
            Command::ReloadService
        );
        assert_eq!(
            parse_args(&["package-setup"]).unwrap(),
            Command::SetUpPackage
        );
        assert_eq!(
            parse_args(&["package-remove"]).unwrap(),
            Command::RemovePackage
        );
        assert!(parse_args(&["package-remove", "x"]).is_err());
        assert_eq!(parse_args(&["--version"]).unwrap(), Command::Version);
        assert_eq!(parse_args(&["--help"]).unwrap(), Command::Help);
    }

    #[test]
    fn projects() {
        assert_eq!(
            parse_args(&["project", "list", "--socket", "/s"]).unwrap(),
            Command::Project {
                action: ProjectAction::List,
                socket: Some("/s".into())
            }
        );
        // `--` lets a name start with a dash.
        assert_eq!(
            parse_args(&["project", "create", "--", "-Film"]).unwrap(),
            Command::Project {
                action: ProjectAction::Create {
                    name: "-Film".to_owned(),
                    template: None,
                },
                socket: None
            }
        );
        assert_eq!(
            parse_args(&["project", "create", "--template", "3", "Film"]).unwrap(),
            Command::Project {
                action: ProjectAction::Create {
                    name: "Film".to_owned(),
                    template: Some(3),
                },
                socket: None
            }
        );
        assert_eq!(
            parse_args(&["project", "templates"]).unwrap(),
            Command::Project {
                action: ProjectAction::Templates,
                socket: None
            }
        );
        assert!(parse_args(&["project", "create", "--template", "x", "Film"]).is_err());
        assert!(parse_args(&["project", "sync", "--template", "3", "Film"]).is_err());
        assert_eq!(
            parse_args(&["project", "sync", "--originals", "--volume", "/v", "Film"]).unwrap(),
            Command::Project {
                action: ProjectAction::Sync {
                    name: "Film".to_owned(),
                    volume: Some("/v".into()),
                    originals: true,
                    automatic: false,
                    listed: false,
                    freed: false,
                    by_hand: false,
                },
                socket: None
            }
        );
        assert_eq!(
            parse_args(&["project", "sync", "--listed", "Film"]).unwrap(),
            Command::Project {
                action: ProjectAction::Sync {
                    name: "Film".to_owned(),
                    volume: None,
                    originals: false,
                    automatic: false,
                    listed: true,
                    freed: false,
                    by_hand: false,
                },
                socket: None
            }
        );
        assert_eq!(
            parse_args(&["project", "originals", "--volume", "/v", "Film"]).unwrap(),
            Command::Project {
                action: ProjectAction::Originals {
                    name: "Film".to_owned(),
                    volume: Some("/v".into()),
                },
                socket: None
            }
        );
        let parsed = parse_args(&["project", "sync", "--by-hand", "Film"]).unwrap();
        assert!(matches!(
            parsed,
            Command::Project {
                action: ProjectAction::Sync { by_hand: true, .. },
                ..
            }
        ));
        assert!(parse_args(&["project", "sync", "--by-hand", "--automatic", "Film"]).is_err());
        assert!(parse_args(&["project", "list", "--by-hand"]).is_err());
        assert!(parse_args(&["project", "sync", "--listed", "--originals", "Film"]).is_err());
        assert!(parse_args(&["project", "originals", "--listed", "Film"]).is_err());
        assert!(parse_args(&["project"]).is_err());
        assert!(parse_args(&["project", "sync"]).is_err());
        assert!(parse_args(&["project", "list", "--originals"]).is_err());
        assert!(parse_args(&["project", "list", "--automatic"]).is_err());
        assert!(parse_args(&["--volume", "/v"]).is_err());
    }

    #[test]
    fn a_workstation_about_to_stop() {
        let action = |volume| Command::Project {
            action: ProjectAction::HandOver { volume },
            socket: None,
        };
        assert_eq!(parse_args(&["project", "hand-over"]).unwrap(), action(None));
        let args = ["project", "hand-over", "--volume", "/v"];
        assert_eq!(parse_args(&args).unwrap(), action(Some("/v".into())));
        assert!(parse_args(&["project", "hand-over", "Film"]).is_err());
    }

    #[test]
    fn what_resolve_can_receive_from_a_project() {
        let name = "Film".to_owned();
        let volume = Some(PathBuf::from("/v"));
        for (command, action) in [
            (
                "rushes",
                ProjectAction::Rushes {
                    name: name.clone(),
                    volume: volume.clone(),
                },
            ),
            ("importable", ProjectAction::Importable { name, volume }),
        ] {
            let args = ["project", command, "--volume", "/v", "--", "Film"];
            let socket = None;
            let expected = Command::Project { action, socket };
            assert_eq!(parse_args(&args).unwrap(), expected);
            assert!(parse_args(&["project", command]).is_err());
        }
    }

    #[test]
    fn opens_a_backup() {
        assert_eq!(
            parse_args(&["backup", "open", "a.backup", "out"]).unwrap(),
            Command::OpenBackup {
                file: "a.backup".into(),
                folder: "out".into()
            }
        );
        // The code never goes on the command line, which others can read.
        assert!(parse_args(&["backup", "open", "a.backup", "out", "CODE"]).is_err());
        assert!(parse_args(&["backup", "open", "a.backup"]).is_err());
    }

    #[test]
    fn drops() {
        for (action, expected) in [
            ("plan", DropAction::Plan),
            ("copy", DropAction::Copy),
            ("look", DropAction::Look),
            ("resume", DropAction::Resume),
            ("forget", DropAction::Forget),
        ] {
            assert_eq!(
                parse_args(&["drop", action, "--volume", "/v", "Film"]).unwrap(),
                Command::Drop {
                    project: "Film".to_owned(),
                    volume: Some("/v".into()),
                    action: expected,
                    socket: None,
                }
            );
        }
        for wrong in [&["drop"][..], &["drop", "plan"], &["drop", "all", "Film"]] {
            assert!(parse_args(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn ingests() {
        assert_eq!(
            parse_args(&["ingest", "--day", "3", "--camera", "A", "Film", "/card"]).unwrap(),
            Command::Ingest {
                project: "Film".to_owned(),
                volume: None,
                action: IngestAction::Copy {
                    source: "/card".into(),
                    day: 3,
                    camera: "A".to_owned(),
                    plan: false,
                    rushes_later: false,
                },
                socket: None
            }
        );
        let action = |words: &str| {
            let words: Vec<&str> = words.split(' ').collect();
            match parse_args(&words).unwrap() {
                Command::Ingest { action, .. } => action,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            action("ingest --rushes-later Film /card"),
            IngestAction::Auto {
                source: "/card".into(),
                rushes_later: true,
            }
        );
        assert_eq!(
            action("ingest --move --day 4 --camera B Film Rushes/D03/CamA/Carte01"),
            IngestAction::Move {
                folder: "Rushes/D03/CamA/Carte01".to_owned(),
                day: 4,
                camera: "B".to_owned(),
            }
        );
        let words = "ingest --day 3 --camera A --rushes-later Film /card";
        let words: Vec<_> = words.split(' ').collect();
        assert!(matches!(
            parse_args(&words).unwrap(),
            Command::Ingest {
                action: IngestAction::Copy {
                    rushes_later: true,
                    ..
                },
                ..
            }
        ));
        assert_eq!(
            parse_args(&["ingest", "--cards", "Film"]).unwrap(),
            Command::Ingest {
                project: "Film".to_owned(),
                volume: None,
                action: IngestAction::Cards,
                socket: None,
            }
        );
        assert!(matches!(
            parse_args(&["ingest", "--send-rushes", "Film"]).unwrap(),
            Command::Ingest {
                action: IngestAction::SendRushes,
                ..
            }
        ));
        let planned = parse_args(&[
            "ingest", "--plan", "--day", "3", "--camera", "A", "Film", "/card",
        ]);
        assert!(matches!(
            planned.unwrap(),
            Command::Ingest {
                action: IngestAction::Copy { plan: true, .. },
                ..
            }
        ));
        assert_eq!(
            parse_args(&["ingest", "--check", "--volume", "/v", "Film"]).unwrap(),
            Command::Ingest {
                project: "Film".to_owned(),
                volume: Some("/v".into()),
                action: IngestAction::Check {
                    telling: Telling::Nothing,
                },
                socket: None
            }
        );
        for (option, expected) in [("--seen", Telling::Seen), ("--news", Telling::News)] {
            let parsed = parse_args(&["ingest", "--check", option, "Film"]).unwrap();
            assert!(
                matches!(parsed, Command::Ingest { action: IngestAction::Check { telling }, .. } if telling == expected)
            );
        }
        for args in [
            &["ingest", "--day", "3", "Film", "/card"][..],
            &["ingest", "--camera", "A", "Film", "/card"],
            &["ingest", "--move", "Film", "/card"],
            &["ingest", "--move", "--day", "3", "--camera", "A", "Film"],
            &["project", "list", "--move"],
            &["ingest", "--day", "x", "--camera", "A", "Film", "/card"],
            &["ingest", "--day", "3", "--camera", "A", "Film"],
            &["ingest", "--check", "--day", "3", "Film"],
            &["ingest", "--check", "--plan", "Film"],
            &["ingest", "--plan", "Film", "/card"],
            &["project", "list", "--plan"],
            &["ingest", "--cards"],
            &["ingest", "--cards", "Film", "/card"],
            &["ingest", "--cards", "--check", "Film"],
            &["ingest", "--cards", "--rushes-later", "Film"],
            &["ingest", "--check", "--seen", "--news", "Film"],
            &[
                "ingest", "--day", "3", "--camera", "A", "--seen", "Film", "/card",
            ],
            &["ingest", "--check", "Film", "/card"],
            &["project", "list", "--check"],
            &["status", "--camera", "A"],
            &["ingest", "--send-rushes", "Film", "/card"],
            &["ingest", "--send-rushes", "--check", "Film"],
            &["ingest", "--check", "--rushes-later", "Film"],
            &["project", "list", "--send-rushes"],
        ] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn refused() {
        assert!(parse_args(&["--unknown"]).is_err());
        assert!(parse_args(&["argument"]).is_err());
        assert!(parse_args(&["--log-dir"]).is_err());
        assert!(parse_args(&["service", "restart"]).is_err());
        assert!(parse_args(&["--name", "x"]).is_err());
        assert!(parse_args(&["status", "extra"]).is_err());
    }
}
