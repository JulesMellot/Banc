//! Command-line options.

use std::path::PathBuf;

use banc_resolve::bridge::Join;

use crate::library::Step;

pub const HELP: &str = "\
banc-session: Banc session helper

Usage: banc-session [options]
       banc-session bridge-check [options]
       banc-session library [--look | --close-project | --confirm] [options]
       banc-session open [--close-project] [options] <name>
       banc-session preferences [--confirm] [options]

bridge-check tries on the open DaVinci Resolve what Banc relies on, and prints
a JSON report. It saves the open project, closes it, works in a temporary
project that it deletes, then opens the first one again. It takes up to six
minutes. Do not use Resolve meanwhile.

library connects DaVinci Resolve to the shared library of the team, once, and
prints a JSON state. It leaves an open project alone, unless --close-project
says to save it and close it. --look changes nothing. --confirm says that a
person joined the library by hand.

open synchronizes a project of the team, starts DaVinci Resolve if needed, then
opens the project in the shared library, or creates it there. It prints one
JSON state per line, the last one being `opened` or `blocked`. It leaves an
open project alone, unless --close-project says to save it and close it.

preferences sets the Banc volume and local scripting in the preferences of
DaVinci Resolve, after a copy, and prints a JSON state. If Resolve is open, it
waits for it to close. --confirm says that a person made these settings.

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
    BridgeCheck(Options),
    Library {
        options: Options,
        step: Step,
    },
    Open {
        options: Options,
        name: String,
        /// The open project may be saved and closed.
        agreed: bool,
    },
    Preferences {
        options: Options,
        confirm: bool,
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
    let mut project = None;
    let mut step = Step::Join(Join::WhenIdle);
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
            Long("close-project") if command == Some("open") => agreed = true,
            Long("close-project") if command == Some("library") => {
                step = Step::Join(Join::CloseProject);
            }
            Value(name) if command.is_none() && name == "library" => {
                command = Some("library");
            }
            Value(name) if command.is_none() && name == "open" => command = Some("open"),
            Value(name) if command == Some("open") && project.is_none() => {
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
        Some("bridge-check") => Command::BridgeCheck(options),
        Some("library") => Command::Library { options, step },
        Some("open") => Command::Open {
            options,
            name: project.ok_or("open needs the name of a project")?,
            agreed,
        },
        Some(_) => Command::Preferences { options, confirm },
        None => Command::Run(options),
    })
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
            };
            assert_eq!(parse_args(args).unwrap(), expected);
        }
        assert!(parse_args(&["open"]).is_err());
        assert!(parse_args(&["open", "Film", "Clip"]).is_err());
        assert!(parse_args(&["open", "--confirm", "Film"]).is_err());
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
