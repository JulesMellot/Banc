//! `banc`: what a person types in a terminal to look at this machine and to
//! work on a project.
//!
//! A front, and nothing more: it asks the service through its local endpoint,
//! or runs `banc-agent` and `banc-session` as the window does, and turns their
//! lines of JSON into sentences. It is a program of its own so that the
//! service carries none of it in memory.

mod add;
mod args;
mod child;
mod doctor;
mod existing;
mod logs;
mod out;
mod project;
mod proxies;
mod report;
mod resolve;
mod review;
mod service;
mod status;
mod text;
mod update;

use std::process::ExitCode;

use args::Command;
use out::Exit;

fn main() -> ExitCode {
    // Before an update can move this program.
    let _ = banc_platform::process::program();
    let (options, command) = match args::parse(lexopt::Parser::from_env()) {
        Ok(parsed) => parsed,
        Err(error) => {
            out::complain(&format!("{error}\nTry `banc --help`."));
            return Exit::Usage.into();
        }
    };
    match run(&options, command) {
        Ok(exit) => exit.into(),
        // `banc logs | head`: whoever reads has enough.
        Err(error) if out::is_broken_pipe(&error) => Exit::Good.into(),
        Err(error) => {
            out::complain(&format!("{error:#}"));
            Exit::Failed.into()
        }
    }
}

fn run(options: &args::Options, command: Command) -> anyhow::Result<Exit> {
    match command {
        Command::Help => out::line(args::HELP.trim_end()).map(|()| Exit::Good),
        Command::Version => {
            out::line(&format!("banc {}", banc_proto::VERSION)).map(|()| Exit::Good)
        }
        Command::Status => status::run(options),
        Command::Doctor => doctor::run(options),
        Command::Who => project::who(options),
        Command::Projects => project::list(options),
        Command::New { name } => project::create(options, &name),
        Command::RefileExports { name } => project::refile_exports(options, &name),
        Command::Sync {
            name,
            originals,
            freed,
        } => project::sync(options, &name, originals, freed),
        Command::Media { name } => project::media(options, &name),
        Command::Find { name, words } => project::find(options, &name, &words),
        Command::Ingest { name, card, plan } => project::ingest(options, &name, &card, plan),
        Command::Add { name, what } => add::run(options, &name, &what),
        Command::Cards { name } => project::cards(options, &name),
        Command::MoveCard {
            name,
            card,
            day,
            camera,
        } => project::move_card(options, &name, &card, (day, &camera)),
        Command::ListCard { folder } => project::list_card(&folder),
        Command::ReadClip { file } => project::read_clip(&file),
        Command::SendRushes { name } => project::send_rushes(options, &name),
        Command::Keep { name, keep } => project::keep(options, &name, keep),
        Command::Free { name } => project::free(options, &name),
        Command::Open { name, close, freed } => resolve::open(options, &name, close, freed),
        Command::Import {
            name,
            step,
            search,
            close,
        } => existing::import(options, &name, &step, search.as_deref(), close),
        Command::Versions { name, step } => resolve::versions(options, &name, &step),
        Command::Review {
            name,
            what,
            export,
            start,
        } => review::run(options, &name, what, export, start.as_deref()),
        Command::Proxies { name, link } => proxies::run(options, &name, link),
        Command::BridgeCheck => resolve::bridge_check(options),
        Command::Enroll { invite, name } => service::enroll(options, invite, name),
        Command::Update => update::run(options),
        Command::Logs { lines, follow, dir } => logs::run(options, lines, follow, dir.as_deref()),
        Command::Report { output, dir } => report::run(options, output, dir.as_deref()),
    }
}
