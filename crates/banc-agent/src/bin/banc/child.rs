//! The two other programs of this installation. They do the work, and answer
//! with one JSON object per line.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};

use anyhow::Context;
use banc_platform::command;
use serde_json::Value;

use crate::args::Options;
use crate::out;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Agent,
    Session,
}

impl Program {
    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => "banc-agent",
            Self::Session => "banc-session",
        }
    }

    /// The one of this installation. The variables are for development, as in
    /// the window.
    pub fn path(self) -> anyhow::Result<PathBuf> {
        let variable = match self {
            Self::Agent => "BANC_AGENT_BIN",
            Self::Session => "BANC_SESSION_BIN",
        };
        if let Some(path) = std::env::var_os(variable) {
            return Ok(path.into());
        }
        let own = own_path()?;
        command::companion(&own, self.name()).with_context(|| {
            format!(
                "{} is not beside {}: this installation is not complete",
                self.name(),
                own.display()
            )
        })
    }
}

/// This program itself, not the link that leads to it.
pub fn own_path() -> std::io::Result<PathBuf> {
    let path = banc_platform::process::program()?;
    if path.is_symlink() {
        return path.canonicalize();
    }
    Ok(path)
}

pub struct Call {
    program: Program,
    args: Vec<OsString>,
    input: Option<Vec<u8>>,
}

pub struct Ended {
    /// The last line.
    pub last: Value,
    pub success: bool,
}

impl Call {
    /// The common options first: what follows may be the name of a project,
    /// after a `--`.
    pub fn new(program: Program, options: &Options) -> Self {
        let mut args = Vec::new();
        if let Some(socket) = &options.socket {
            args.extend(["--socket".into(), socket.into()]);
        }
        Self {
            program,
            args,
            input: None,
        }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args(mut self, args: &[&str]) -> Self {
        self.args.extend(args.iter().map(OsString::from));
        self
    }

    pub fn flag(self, on: bool, flag: &str) -> Self {
        if on {
            self.arg(flag)
        } else {
            self
        }
    }

    pub fn volume(self, options: &Options) -> Self {
        match &options.volume {
            Some(volume) => self.arg("--volume").arg(volume),
            None => self,
        }
    }

    pub fn input(mut self, input: Vec<u8>) -> Self {
        self.input = Some(input);
        self
    }

    fn spawn(self) -> anyhow::Result<Child> {
        let path = self.program.path()?;
        let stdin = if self.input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        };
        let mut child = std::process::Command::new(&path)
            .args(self.args)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {}", path.display()))?;
        if let (Some(mut stdin), Some(input)) = (child.stdin.take(), self.input) {
            // Read whole before the first line is written.
            stdin.write_all(&input).context("sending the list")?;
        }
        Ok(child)
    }

    /// Gives each line to `each`, and prints it as it is with `--json`.
    pub fn run(self, options: &Options, each: &mut dyn FnMut(&Value)) -> anyhow::Result<Ended> {
        let name = self.program.name();
        let mut child = self.spawn()?;
        let stdout = child.stdout.take().context("no output")?;
        let mut last = Value::Null;
        for line in BufReader::new(stdout).lines() {
            let line = line?;
            if options.json {
                out::line(&line)?;
            }
            if let Ok(value) = serde_json::from_str(&line) {
                each(&value);
                last = value;
            }
        }
        let success = child.wait()?.success();
        // It said why on standard error.
        anyhow::ensure!(!last.is_null(), "{name} stopped without an answer");
        Ok(Ended { last, success })
    }

    /// The whole output, for one that is not made of lines.
    pub fn output(self) -> anyhow::Result<(String, bool)> {
        let mut child = self.spawn()?;
        let mut text = String::new();
        if let Some(mut stdout) = child.stdout.take() {
            stdout.read_to_string(&mut text)?;
        }
        Ok((text, child.wait()?.success()))
    }
}

/// A part of an answer. An older or newer program may lack it.
pub fn part<T: serde::de::DeserializeOwned>(answer: &Value, key: &str) -> anyhow::Result<T> {
    serde_json::from_value(answer[key].clone())
        .with_context(|| format!("the answer has no readable `{key}`"))
}

/// The version that a program says it is.
pub fn version_of(program: Program) -> Option<String> {
    let output = std::process::Command::new(program.path().ok()?)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let version = text.trim().strip_prefix(program.name())?;
    Some(version.trim().to_owned())
}
