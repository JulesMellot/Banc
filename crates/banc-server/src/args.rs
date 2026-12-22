//! Command-line options.

use std::path::PathBuf;

pub const HELP: &str = "\
banc-server: Banc server

Usage: banc-server --config <file> [options]

Options:
  --config <file>  TOML configuration file (required)
  --diagnostics    write a shareable JSON report to stdout and exit
  --stderr         also copy the logs to standard error
  --version        print the version
  --help           print this help
";

#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub config: PathBuf,
    pub stderr: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run(Options),
    Diagnostics(PathBuf),
    Help,
    Version,
}

pub fn parse(mut parser: lexopt::Parser) -> Result<Command, lexopt::Error> {
    use lexopt::prelude::*;

    let mut config = None;
    let mut stderr = false;
    let mut diagnostics = false;
    while let Some(arg) = parser.next()? {
        match arg {
            Long("config") => config = Some(PathBuf::from(parser.value()?)),
            Long("diagnostics") => diagnostics = true,
            Long("stderr") => stderr = true,
            Long("version") => return Ok(Command::Version),
            Long("help") => return Ok(Command::Help),
            _ => return Err(arg.unexpected()),
        }
    }
    let config = config.ok_or("the --config <file> option is required")?;
    if diagnostics {
        Ok(Command::Diagnostics(config))
    } else {
        Ok(Command::Run(Options { config, stderr }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command, lexopt::Error> {
        parse(lexopt::Parser::from_args(args))
    }

    #[test]
    fn config_required() {
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&["--stderr"]).is_err());
        assert!(parse_args(&["--config"]).is_err());
    }

    #[test]
    fn diagnostics_only_needs_the_config() {
        assert_eq!(
            parse_args(&["--config", "config.toml", "--diagnostics"]).unwrap(),
            Command::Diagnostics("config.toml".into())
        );
        assert!(parse_args(&["--diagnostics"]).is_err());
    }

    #[test]
    fn config_and_stderr() {
        let command = parse_args(&["--config", "/etc/banc/banc-server.toml", "--stderr"]).unwrap();
        let expected = Options {
            config: PathBuf::from("/etc/banc/banc-server.toml"),
            stderr: true,
        };
        assert_eq!(command, Command::Run(expected));
    }

    #[test]
    fn version_and_help_without_config() {
        assert_eq!(parse_args(&["--version"]).unwrap(), Command::Version);
        assert_eq!(parse_args(&["--help"]).unwrap(), Command::Help);
    }

    #[test]
    fn unknown_option_refused() {
        assert!(parse_args(&["--config", "c.toml", "--unknown"]).is_err());
        assert!(parse_args(&["c.toml"]).is_err());
    }
}
