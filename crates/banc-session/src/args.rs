//! Command-line options.

use std::path::PathBuf;

pub const HELP: &str = "\
banc-session: Banc session helper

Usage: banc-session [options]
       banc-session bridge-check [options]

bridge-check tries on the open DaVinci Resolve what Banc relies on, and prints
a JSON report. It saves the open project, closes it, works in a temporary
project that it deletes, then opens the first one again. It takes up to six
minutes. Do not use Resolve meanwhile.

Options:
  --log-dir <dir>  write the logs to this folder
  --socket <path>  local endpoint of the agent
  --stderr         also copy the logs to standard error
  --version        print the version
  --help           print this help
";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub log_dir: Option<PathBuf>,
    pub socket: Option<PathBuf>,
    pub stderr: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run(Options),
    BridgeCheck(Options),
    Help,
    Version,
}

pub fn parse(mut parser: lexopt::Parser) -> Result<Command, lexopt::Error> {
    use lexopt::prelude::*;

    let mut options = Options::default();
    let mut bridge_check = false;
    while let Some(arg) = parser.next()? {
        match arg {
            Long("log-dir") => options.log_dir = Some(parser.value()?.into()),
            Long("socket") => options.socket = Some(parser.value()?.into()),
            Long("stderr") => options.stderr = true,
            Long("version") => return Ok(Command::Version),
            Long("help") => return Ok(Command::Help),
            Value(name) if name == "bridge-check" && !bridge_check => bridge_check = true,
            _ => return Err(arg.unexpected()),
        }
    }
    Ok(if bridge_check {
        Command::BridgeCheck(options)
    } else {
        Command::Run(options)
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
        ])
        .unwrap();
        let expected = Options {
            log_dir: Some(PathBuf::from("/tmp/logs")),
            socket: Some(PathBuf::from("/tmp/a.sock")),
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
