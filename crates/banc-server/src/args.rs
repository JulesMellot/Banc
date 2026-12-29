//! Command-line options.

use std::path::PathBuf;

pub const HELP: &str = "\
banc-server: Banc server

Usage: banc-server --config <file> [options]

Options:
  --config <file>  TOML configuration file (required)
  --diagnostics    write a shareable JSON report to stdout and exit
  --reset-password give an admin a new password, turn off their two-step
                   sign-in, print the password and exit
  --choose         with --reset-password: ask for the new password twice in
                   the terminal, without showing it, instead of printing one
  --admin <name>   the admin of --reset-password, needed if there are several
  --restore        read an opened backup from standard input, check it and
                   put it in place at the next start; what is there now is
                   kept in a folder next to it
  --check-udp      ask the services of address discovery what they see of this
                   machine, print it and exit; works without --config, and
                   changes nothing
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
    ResetPassword {
        config: PathBuf,
        admin: Option<String>,
        /// A person types the password, instead of a random one.
        choose: bool,
    },
    Restore(PathBuf),
    CheckUdp(Option<PathBuf>),
    Help,
    Version,
}

pub fn parse(mut parser: lexopt::Parser) -> Result<Command, lexopt::Error> {
    use lexopt::prelude::*;

    let mut config = None;
    let mut stderr = false;
    let mut diagnostics = false;
    let mut reset_password = false;
    let mut choose = false;
    let mut restore = false;
    let mut admin = None;
    let mut check_udp = false;
    while let Some(arg) = parser.next()? {
        match arg {
            Long("config") => config = Some(PathBuf::from(parser.value()?)),
            Long("diagnostics") => diagnostics = true,
            Long("reset-password") => reset_password = true,
            Long("choose") => choose = true,
            Long("restore") => restore = true,
            Long("check-udp") => check_udp = true,
            Long("admin") => admin = Some(parser.value()?.string()?),
            Long("stderr") => stderr = true,
            Long("version") => return Ok(Command::Version),
            Long("help") => return Ok(Command::Help),
            _ => return Err(arg.unexpected()),
        }
    }
    if check_udp {
        if diagnostics || reset_password || restore || choose || admin.is_some() {
            return Err("--check-udp goes alone".into());
        }
        return Ok(Command::CheckUdp(config));
    }
    let config = config.ok_or("the --config <file> option is required")?;
    if admin.is_some() && !reset_password {
        return Err("--admin only goes with --reset-password".into());
    }
    if choose && !reset_password {
        return Err("--choose only goes with --reset-password".into());
    }
    if [diagnostics, reset_password, restore]
        .iter()
        .filter(|&&asked| asked)
        .count()
        > 1
    {
        return Err("--diagnostics, --reset-password and --restore exclude each other".into());
    }
    if restore {
        Ok(Command::Restore(config))
    } else if reset_password {
        Ok(Command::ResetPassword {
            config,
            admin,
            choose,
        })
    } else if diagnostics {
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
    fn reset_password_with_or_without_a_name() {
        let reset = |admin: Option<&str>| Command::ResetPassword {
            config: "c.toml".into(),
            admin: admin.map(str::to_owned),
            choose: false,
        };
        let base = ["--config", "c.toml", "--reset-password"];
        assert_eq!(parse_args(&base).unwrap(), reset(None));
        assert_eq!(
            parse_args(&[&base[..], &["--admin", "jules"]].concat()).unwrap(),
            reset(Some("jules"))
        );
        assert!(parse_args(&["--reset-password"]).is_err());
        // Never starts a server by mistake.
        assert!(parse_args(&["--config", "c.toml", "--admin", "jules"]).is_err());
        assert!(parse_args(&[&base[..], &["--diagnostics"]].concat()).is_err());
    }

    #[test]
    fn a_chosen_password_is_never_an_argument() {
        let base = ["--config", "c.toml", "--reset-password", "--choose"];
        let expected = Command::ResetPassword {
            config: "c.toml".into(),
            admin: Some("jules".into()),
            choose: true,
        };
        let with_name = [&base[..], &["--admin", "jules"]].concat();
        assert_eq!(parse_args(&with_name).unwrap(), expected);
        assert!(parse_args(&[&base[..], &["secret"]].concat()).is_err());
        let error = parse_args(&["--config", "c.toml", "--reset-password", "--choose=secret"]);
        assert!(error.is_err());
        assert!(parse_args(&["--config", "c.toml", "--choose"]).is_err());
    }

    #[test]
    fn restore_goes_alone() {
        let base = ["--config", "c.toml", "--restore"];
        assert_eq!(
            parse_args(&base).unwrap(),
            Command::Restore("c.toml".into())
        );
        assert!(parse_args(&["--restore"]).is_err());
        for other in ["--diagnostics", "--reset-password"] {
            assert!(parse_args(&[&base[..], &[other]].concat()).is_err());
        }
    }

    #[test]
    fn check_udp_needs_nothing() {
        assert_eq!(
            parse_args(&["--check-udp"]).unwrap(),
            Command::CheckUdp(None)
        );
        assert_eq!(
            parse_args(&["--config", "c.toml", "--check-udp"]).unwrap(),
            Command::CheckUdp(Some("c.toml".into()))
        );
        assert!(parse_args(&["--check-udp", "--restore"]).is_err());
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
