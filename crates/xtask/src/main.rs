//! Banc development commands: `cargo xtask <command>`.
//!
//! `check` runs the same checks as CI. The workflows call
//! `cargo xtask check <step>`, so that each check has a single definition.

mod architecture;
mod bench;
mod check;
mod cmd;
mod commits;
mod dist;
mod release;
mod update_e2e;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};

use crate::cmd::{root, run, say};

/// Local endpoint of the development agent.
const DEV_AGENT_SOCKET: &str = if cfg!(windows) {
    r"\\.\pipe\banc-agent-dev"
} else {
    ".dev/agent.sock"
};

#[derive(Parser)]
#[command(name = "cargo xtask", about = "Banc development commands")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Runs the CI checks (all of them, or only the steps listed)
    Check {
        /// Steps to run, in the given order
        steps: Vec<check::Step>,
        /// Starting git reference for the `commits` and `secrets` steps
        #[arg(long, default_value = "origin/main")]
        base: String,
    },
    /// Checks a commit message in a file (commit-msg hook)
    CommitMsg { file: PathBuf },
    /// Checks a PR title
    PrTitle { title: String },
    /// Rewrites migrations/schema.sql from the migrations
    Schema,
    /// Enables the repository's git hooks (.githooks)
    Hooks,
    /// Runs the server with dev/server.toml
    DevServer,
    /// Runs the agent in the foreground, logs in .dev/
    DevAgent,
    /// Runs the frontend in development mode
    DevUi,
    /// Builds the release binaries into dist/<target>/
    Dist {
        /// Rust target (repeatable). Default: the current machine
        #[arg(long = "target")]
        targets: Vec<String>,
    },
    /// Bundles the window with the agent and the session helper
    BundleApp {
        /// Version number of the bundle. Default: a development build
        #[arg(long)]
        version: Option<String>,
        /// Also writes the files of an update into this folder
        #[arg(long)]
        payload: Option<PathBuf>,
    },
    /// Prints the version the commits since the last tag call for, if any
    NextVersion,
    /// Creates a release key (private half in a file, public half in the repository)
    ReleaseKey {
        /// Where to write the private key
        #[arg(long)]
        out: PathBuf,
    },
    /// Signs the description of a version, with the key in BANC_RELEASE_KEY
    SignRelease {
        #[arg(long)]
        version: String,
        /// Folder holding the payload of each platform
        #[arg(long)]
        payloads: PathBuf,
        /// The file to write
        #[arg(long)]
        out: PathBuf,
    },
    /// The files of an update, from a folder of programs (used by
    /// packaging/linux/smoke-test.sh)
    Payload {
        /// The NAS agent, built with direct video support.
        #[arg(long)]
        depot: bool,
        #[arg(long)]
        programs: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Real update on this machine: --build, then --run with administrator rights
    UpdateE2e {
        #[arg(long)]
        build: bool,
        #[arg(long)]
        run: bool,
    },
    /// Runs the window in development (with `cargo xtask dev-ui` and `dev-agent`)
    DevApp,
    /// Measures the agent and the session helper at rest (Linux)
    IdleBench {
        /// Measurement duration
        #[arg(long, default_value_t = 60)]
        seconds: u64,
    },
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(&format!("error: {error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn execute() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let root = root()?;
    match cli.command {
        Command::Check { steps, base } => check::run_steps(&root, &steps, &base),
        Command::CommitMsg { file } => {
            let message = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            report("commit message", commits::check_message(&message))
        }
        Command::PrTitle { title } => report("PR title", commits::check_subject(&title)),
        Command::Schema => {
            let mut command = cmd::cargo(&["test", "-p", "banc-server", "--test", "migrations"]);
            command.env("BANC_WRITE_SCHEMA", "1");
            run(command.current_dir(&root))?;
            say("migrations/schema.sql rewritten, review the diff");
            Ok(())
        }
        Command::Hooks => {
            let mut command = cmd::tool("git");
            command.args(["config", "core.hooksPath", ".githooks"]);
            run(command.current_dir(&root))?;
            say("git hooks enabled (.githooks)");
            Ok(())
        }
        Command::DevServer => {
            let args = ["run", "-p", "banc-server", "--"];
            let mut command = cmd::cargo(&args);
            command.args(["--config", "dev/server.toml", "--stderr"]);
            run(command.current_dir(&root))
        }
        Command::DevAgent => {
            let mut command = cmd::cargo(&["run", "-p", "banc-agent", "--"]);
            command.args([
                "--log-dir",
                ".dev/logs",
                "--state-dir",
                ".dev/agent",
                "--stderr",
            ]);
            // Talk to it with `cargo run -p banc-agent -- status --socket <same>`.
            command.args(["--socket", DEV_AGENT_SOCKET]);
            run(command.current_dir(&root))
        }
        Command::DevUi => {
            let ui = root.join("ui");
            let mut install = cmd::tool("pnpm");
            run(install.arg("install").current_dir(&ui))?;
            let mut dev = cmd::tool("pnpm");
            run(dev.arg("dev").current_dir(&ui))
        }
        Command::Dist { targets } => dist::dist(&root, &targets),
        Command::BundleApp { version, payload } => {
            dist::bundle_app(&root, version.as_deref(), payload.as_deref())
        }
        Command::NextVersion => release::print_next_version(&root),
        Command::ReleaseKey { out } => release::new_key(&root, &out),
        Command::SignRelease {
            version,
            payloads,
            out,
        } => {
            let key = std::env::var(release::KEY_VARIABLE)
                .with_context(|| format!("{} is not set", release::KEY_VARIABLE))?;
            let secret = release::parse_secret(&key)?;
            release::sign_manifest(&payloads, version.parse()?, &secret, &out)
        }
        Command::Payload {
            programs,
            out,
            depot,
        } => {
            let files = release::files_under(&programs)?;
            let mut platform = release::platform();
            if depot {
                anyhow::ensure!(
                    files.len() == 1 && files[0].0 == "banc-agent",
                    "expected only banc-agent"
                );
                platform = format!("depot-{platform}");
            }
            release::write_payload(&files, &platform, &out).map(drop)
        }
        Command::UpdateE2e { build, run } => {
            if build {
                update_e2e::build(&root)?;
            }
            if run {
                update_e2e::run_scenario(&root)?;
            }
            Ok(())
        }
        Command::DevApp => {
            let mut command = cmd::cargo(&["run"]);
            command
                .env("BANC_AGENT_SOCKET", root.join(DEV_AGENT_SOCKET))
                .env("BANC_AGENT_BIN", root.join("target/debug/banc-agent"))
                .env("BANC_SESSION_BIN", root.join("target/debug/banc-session"));
            run(command.current_dir(root.join("ui/src-tauri")))
        }
        Command::IdleBench { seconds } => bench::idle_bench(&root, seconds),
    }
}

/// Prints the errors of a convention check and fails if there are any.
fn report(what: &str, errors: Vec<String>) -> anyhow::Result<()> {
    if errors.is_empty() {
        return Ok(());
    }
    for error in &errors {
        say(&format!("  - {error}"));
    }
    say(commits::HELP);
    anyhow::bail!("{what} refused")
}
