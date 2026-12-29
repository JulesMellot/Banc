//! The projects of the team, through `banc-agent`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context as _;
use banc_agent::project::find::Clip;
use banc_agent::project::free::{Freed, Kept, Plan, Reason};
use banc_agent::project::ingest::{Destination, Problem, ProblemKind, State, Summary};
use banc_agent::project::keep::Offload;
use banc_agent::project::media::{Amount, Media};
use banc_agent::project::refile::Moved;
use banc_agent::project::shoot::Question;
use banc_agent::project::{IssueKind, Report};
use banc_proto::collaborators::{Apart, OlderResolve};
use banc_proto::local::{Request, Response, VolumeState};
use banc_proto::project::{self, Behind, Class, Keep, Presence, Project, Reply};
use serde_json::{json, Value};

use crate::args::{Card, Options};
use crate::child::{part, Call, Ended, Program};
use crate::out::{self, count, size, Exit};
use crate::{proxies, service, text};

pub fn agent(options: &Options, args: &[&str]) -> Call {
    Call::new(Program::Agent, options).args(args)
}

/// Runs to the end, with its progress. `None` after an error, already told.
pub fn finish(options: &Options, call: Call) -> anyhow::Result<Option<Value>> {
    let mut progress = out::Progress::new();
    let ended = call.run(options, &mut |line| {
        if let Some(text) = progress_text(line) {
            progress.show(&text);
        }
    })?;
    progress.end();
    let Ended { last, success } = ended;
    if last["type"] == "error" {
        let word = |key: &str| last[key].as_str().unwrap_or_default().to_owned();
        out::complain(&text::error(&word("code"), &word("message")));
        return Ok(None);
    }
    anyhow::ensure!(success, "banc-agent failed");
    Ok(Some(last))
}

fn progress_text(line: &Value) -> Option<String> {
    let progress = line.get("progress")?;
    let step = match line["step"].as_str() {
        Some("copy") => "copying",
        Some("publish") => "publishing",
        _ if progress["frees"] == true => "freeing",
        _ => "working",
    };
    let (done, total) = (progress["done"].as_u64()?, progress["total"].as_u64()?);
    let percent = match progress["percent"].as_u64() {
        Some(percent) => format!(", {percent}%"),
        None => String::new(),
    };
    let path = progress["path"].as_str().unwrap_or_default();
    Some(format!("{step}: {done} of {total}{percent}  {path}"))
}

fn title(project: &Project) -> String {
    match &project.title {
        Some(title) if *title != project.name => format!("{} ({title})", project.name),
        _ => project.name.clone(),
    }
}

pub fn list(options: &Options) -> anyhow::Result<Exit> {
    let Some(answer) = finish(options, agent(options, &["project", "list"]))? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        let projects: Vec<Project> = part(&answer, "projects")?;
        out::line(&project_table(&projects))?;
        let behind: Vec<Behind> = part(&answer, "behind").unwrap_or_default();
        for line in behind_lines(&projects, &behind) {
            out::line(&line)?;
        }
    }
    Ok(Exit::Good)
}

/// Who does not see the projects with the numbered folders.
fn behind_lines(projects: &[Project], behind: &[Behind]) -> Vec<String> {
    let mut hidden = projects.iter().filter(|one| !one.layout.is_classic());
    if hidden.next().is_none() {
        return Vec::new();
    }
    let line = |one: &Behind| {
        format!(
            "{} ({}) does not see the projects with numbered folders: update Banc there.",
            one.user, one.machine
        )
    };
    behind.iter().map(line).collect()
}

/// Only the list of the project changes, and a retired file can come back:
/// there is nothing to agree to.
pub fn refile_exports(options: &Options, name: &str) -> anyhow::Result<Exit> {
    let call = agent(options, &["project", "refile-exports"])
        .volume(options)
        .args(&["--", name]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        let moved: Vec<Moved> = part(&answer, "moved")?;
        if moved.is_empty() {
            out::line("Every export is in its folder.")?;
        }
        for one in moved {
            out::line(&format!("{} is now {}", one.from, one.to))?;
        }
    }
    Ok(Exit::Good)
}

fn project_table(projects: &Vec<Project>) -> String {
    if projects.is_empty() {
        return "The team has no project yet. `banc new <name>` creates one.".to_owned();
    }
    let mut rows = vec![["PROJECT", "FILES", "SIZE", "ON THE DEPOT", ""]
        .map(str::to_owned)
        .to_vec()];
    for project in projects {
        let state = match (project.erased, project.archived_at) {
            (true, _) => "erased".to_owned(),
            (false, Some(_)) => "archived".to_owned(),
            _ => proxies::left(project.on_proxies).unwrap_or_default(),
        };
        rows.push(vec![
            title(project),
            project.files.to_string(),
            size(project.bytes),
            format!("{} of {}", project.at_depot, project.files),
            state,
        ]);
    }
    out::table(&rows)
}

/// The machines that have a project open, as the window shows them.
pub fn who(options: &Options) -> anyhow::Result<Exit> {
    if service::status(options).is_none() {
        anyhow::bail!("{}", service::silence(options));
    }
    let request = project::Request::Presence;
    let (present, older) = match service::ask(options, &Request::Project { request })? {
        Response::Project {
            reply: Reply::Presence { present, older },
        } => (present, older),
        Response::Error { code, message } => {
            out::complain(&text::error(&code, &message));
            return Ok(Exit::Failed);
        }
        _ => anyhow::bail!("this server does not say who is there"),
    };
    let list = agent(options, &["project", "list"]);
    let (answer, _) = list.output()?;
    let answer: Value = serde_json::from_str(&answer)?;
    // Without the list, only the names are missing.
    let projects: Vec<Project> = part(&answer, "projects").unwrap_or_default();
    if options.json {
        out::json(&json!({ "present": present, "older": older, "projects": projects }))?;
    } else {
        out::line(&presence_table(&present, &projects))?;
        for one in &older {
            out::line(&older_resolve(one))?;
        }
    }
    Ok(Exit::Good)
}

fn presence_table(present: &[Presence], projects: &[Project]) -> String {
    if present.is_empty() {
        return "Nobody has a project open in DaVinci Resolve.".to_owned();
    }
    let mut rows = vec![["PROJECT", "PERSON", "MACHINE"].map(str::to_owned).to_vec()];
    for one in present {
        let found = projects.iter().find(|project| project.id == one.project);
        let project = found.map_or_else(|| format!("project {}", one.project), title);
        rows.push(vec![project, one.user.clone(), one.machine.clone()]);
    }
    let mut text = out::table(&rows);
    for one in present {
        if let Some(apart) = one.apart {
            text.push_str(&format!("\n{}", kept_apart(apart, &one.machine)));
        }
    }
    text
}

fn older_resolve(one: &OlderResolve) -> String {
    format!(
        "{} has Resolve {}, {} has Resolve {}: in one project, they do not see all the work of \
         each other. Install the same version on both.",
        one.machine, one.version, one.newer_machine, one.newer_version
    )
}

fn kept_apart(apart: Apart, machine: &str) -> String {
    let todo = match apart {
        Apart::Agent => "update Banc there first",
        Apart::Server => "update the server first",
        Apart::Port => "close and open Resolve there first",
        Apart::Unknown => "check that Banc is up to date everywhere",
    };
    format!(
        "Do not open the project of {machine} at the same time, Resolve would close it: {todo}."
    )
}

pub fn create(options: &Options, name: &str) -> anyhow::Result<Exit> {
    let call = agent(options, &["project", "create", "--", name]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        let project: Project = part(&answer, "project")?;
        out::line(&format!("The project \"{}\" is created.", project.name))?;
    }
    Ok(Exit::Good)
}

/// The first synchronization creates the volume. With several disks, the
/// window lets a person choose; here Banc names the one it would take.
pub fn disk_is_agreed(options: &Options) -> anyhow::Result<bool> {
    if options.volume.is_some() {
        return Ok(true);
    }
    let absent =
        service::status(options).is_some_and(|status| status.volume.state == VolumeState::Absent);
    if !absent {
        return Ok(true);
    }
    let Ok(Response::Disks {
        disks, preferred, ..
    }) = service::ask(options, &Request::Disks)
    else {
        return Ok(true);
    };
    let chosen = disks
        .iter()
        .find(|disk| Some(&disk.id) == preferred.as_ref());
    match chosen {
        Some(disk) if disks.len() > 1 => out::agrees(
            &format!(
                "The projects of this machine will go on the disk \"{}\" ({} free), for good. To \
                 choose another one, open a project in the Banc window first. Go on?",
                disk.name,
                size(disk.free)
            ),
            options.yes,
        ),
        _ => Ok(true),
    }
}

pub fn sync(options: &Options, name: &str, originals: bool, freed: bool) -> anyhow::Result<Exit> {
    if !disk_is_agreed(options)? {
        return Ok(Exit::Declined);
    }
    let call = agent(options, &["project", "sync", "--by-hand"])
        .flag(originals, "--originals")
        .flag(freed, "--freed")
        .volume(options)
        .args(&["--", name]);
    // `--freed` goes alone.
    let call = if freed {
        agent(options, &["project", "sync", "--freed"])
            .volume(options)
            .args(&["--", name])
    } else {
        call
    };
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    let report: Report = part(&answer, "report")?;
    if !options.json {
        out::line(&sync_text(name, &report))?;
    }
    Ok(Exit::good_if(report.issues.iter().all(|issue| {
        matches!(issue.kind, IssueKind::Busy | IssueKind::Unfinished)
    })))
}

fn sync_text(name: &str, report: &Report) -> String {
    let mut lines = vec![
        format!(
            "{name}: {} sent, {} received.",
            count(report.published, "file"),
            report.received
        ),
        format!("Folder: {}", report.folder.display()),
    ];
    if report.keep == Keep::Nothing {
        lines.push(format!(
            "This machine keeps nothing of it. In the project: {} ({}).",
            count(report.on_demand, "file"),
            size(report.on_demand_bytes)
        ));
        lines.extend(offload_text(report.offload.as_ref()));
        return end_of_sync(lines, report);
    }
    if report.on_demand > report.freed {
        lines.push(format!(
            "Not here, fetched on demand: {} ({}). --originals fetches them all.",
            count(report.on_demand, "file"),
            size(report.on_demand_bytes)
        ));
    }
    if report.freed > 0 {
        lines.push(format!(
            "Deleted here to free some space: {}. --freed fetches them again.",
            count(report.freed, "file")
        ));
    }
    if report.left_out > 0 {
        lines.push(format!(
            "Not fetched, to leave some space on the disk: {} ({}).",
            count(report.left_out, "file"),
            size(report.left_out_bytes)
        ));
    }
    lines.extend(offload_text(report.offload.as_ref()));
    end_of_sync(lines, report)
}

/// What went from here because it is not kept any more, and what stays.
fn offload_text(offload: Option<&Offload>) -> Vec<String> {
    let Some(offload) = offload else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    if offload.files > 0 {
        lines.push(format!(
            "Deleted here: {} ({}).",
            count(offload.files, "file"),
            size(offload.bytes)
        ));
    }
    if offload.alone > 0 {
        lines.push(format!(
            "The depot now has the only copy of {}.",
            count(offload.alone, "file")
        ));
    }
    if offload.kept_files > 0 {
        lines.push(format!("Stay here:\n{}", kept_text(&offload.kept)));
        let more = offload.kept_files - offload.kept.len().min(offload.kept_files);
        if more > 0 {
            lines.push(format!("  and {} more", count(more, "file")));
        }
    }
    if offload.waiting {
        lines.push("Banc tries again by itself.".to_owned());
    }
    lines
}

fn end_of_sync(mut lines: Vec<String>, report: &Report) -> String {
    for conflict in &report.conflicts {
        lines.push(format!(
            "Two versions of {}: the one of this machine is now {}.",
            conflict.path, conflict.kept_as
        ));
    }
    for issue in &report.issues {
        let why = match issue.kind {
            IssueKind::BadName => "this name does not exist on every system: rename it",
            IssueKind::Damaged => "it is not the file of the team any more",
            IssueKind::Busy => "it is still being written: seen next time",
            IssueKind::Unfinished => "this render is not over",
            IssueKind::SourceRenders => "the only machine that has it is rendering: try later",
            IssueKind::Archived => "the project was archived before it was sent",
            IssueKind::Failed => "it failed",
        };
        let detail = if issue.detail.is_empty() {
            String::new()
        } else {
            format!(" ({})", issue.detail)
        };
        lines.push(format!("Not done: {}: {why}{detail}", issue.path));
    }
    lines.join("\n")
}

fn class_name(class: Class) -> &'static str {
    match class {
        Class::Original => "rushes",
        Class::Proxy => "proxies",
        Class::Media => "media",
        Class::Export => "exports",
    }
}

pub fn media(options: &Options, name: &str) -> anyhow::Result<Exit> {
    let call = agent(options, &["project", "media"])
        .volume(options)
        .args(&["--", name]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        out::line(&media_text(&part(&answer, "media")?))?;
    }
    Ok(Exit::Good)
}

/// The clips that have all these words.
pub fn find(options: &Options, name: &str, words: &str) -> anyhow::Result<Exit> {
    let call = agent(options, &["project", "clips"])
        .volume(options)
        .args(&["--", name, words]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        let clips: Vec<Clip> = part(&answer, "clips")?;
        out::line(&found_text(&clips))?;
    }
    Ok(Exit::Good)
}

/// Enough for a screen or two: one word more finds better.
const MAX_FOUND: usize = 100;

fn note_text(clip: &Clip) -> String {
    let good = clip.good.then_some("good take");
    let said = [good.unwrap_or_default(), &clip.note];
    let said: Vec<_> = said.into_iter().filter(|one| !one.is_empty()).collect();
    said.join(", ")
}

fn found_text(clips: &[Clip]) -> String {
    if clips.is_empty() {
        return "No clip has all these words.".to_owned();
    }
    let mut rows = vec![["CLIP", "TIME CODE", "CAMERA", "HERE", "NOTE"]
        .map(str::to_owned)
        .to_vec()];
    for clip in clips.iter().take(MAX_FOUND) {
        let here = match (clip.here, clip.proxy_here) {
            (true, _) => "yes",
            (false, true) => "its proxy",
            (false, false) => "no",
        };
        rows.push(vec![
            clip.path.clone(),
            clip.facts.timecode.clone().unwrap_or_default(),
            clip.facts.model.clone().unwrap_or_default(),
            here.to_owned(),
            note_text(clip),
        ]);
    }
    let mut text = out::table(&rows);
    if clips.len() > MAX_FOUND {
        let left = clips.len() - MAX_FOUND;
        text.push_str(&format!("\nAnd {}: add a word.", count(left, "other clip")));
    }
    text
}

fn keep_name(keep: Keep) -> &'static str {
    match keep {
        Keep::Everything => "everything",
        Keep::Proxies => "proxies, sounds and images",
        Keep::Nothing => "nothing",
    }
}

/// What is here and would go, and what would come.
fn change(media: &Media, keep: Keep) -> (Amount, Amount) {
    let (mut goes, mut comes) = (Amount::default(), Amount::default());
    for group in &media.groups {
        let (sum, more) = if keep.wants(group.class) {
            (&mut comes, &group.away)
        } else {
            (&mut goes, &group.here)
        };
        sum.files += more.files;
        sum.bytes += more.bytes;
    }
    (goes, comes)
}

pub fn keep(options: &Options, name: &str, keep: Keep) -> anyhow::Result<Exit> {
    if keep != Keep::Nothing && !disk_is_agreed(options)? {
        return Ok(Exit::Declined);
    }
    let call = agent(options, &["project", "media"])
        .volume(options)
        .args(&["--", name]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    let (goes, comes) = change(&part(&answer, "media")?, keep);
    let files = |amount: &Amount| {
        let files = usize::try_from(amount.files).unwrap_or(usize::MAX);
        format!("{} ({})", count(files, "file"), size(amount.bytes))
    };
    if comes.files > 0 && !options.json {
        out::line(&format!("To fetch: {}.", files(&comes)))?;
    }
    if goes.files > 0 {
        let question = format!(
            "Keep {} of \"{name}\" on this machine, and delete {} here once the depot proves that it has them? For what no other machine has, it will be the only copy.",
            keep_name(keep),
            files(&goes)
        );
        if !out::agrees(&question, options.yes)? {
            return Ok(Exit::Declined);
        }
    }
    let word = serde_json::to_value(keep)?;
    let call = agent(options, &["project", "keep"]).volume(options).args(&[
        "--",
        name,
        word.as_str().unwrap_or_default(),
    ]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        out::line(&sync_text(name, &part(&answer, "report")?))?;
    }
    Ok(Exit::Good)
}

fn media_text(media: &Media) -> String {
    let mut lines = vec![format!("This machine keeps: {}.", keep_name(media.keep))];
    if media.groups.is_empty() {
        lines.push("The team has no file in this project yet.".to_owned());
    } else {
        let mut rows = vec![["FOLDER", "KIND", "HERE", "NOT HERE"]
            .map(str::to_owned)
            .to_vec()];
        let amount = |files: u64, bytes| match files {
            0 => "-".to_owned(),
            files => format!("{files} ({})", size(bytes)),
        };
        for group in &media.groups {
            rows.push(vec![
                group.folder.clone(),
                class_name(group.class).to_owned(),
                amount(group.here.files, group.here.bytes),
                amount(group.away.files, group.away.bytes),
            ]);
        }
        lines.push(out::table(&rows));
    }
    for (amount, what) in [
        (&media.to_send, "to send"),
        (&media.to_receive, "to receive"),
    ] {
        if amount.files > 0 {
            let files = count(usize::try_from(amount.files).unwrap_or(usize::MAX), "file");
            lines.push(format!(
                "{files} {what} ({}): `banc sync` does it.",
                size(amount.bytes)
            ));
        }
    }
    lines.join("\n")
}

pub fn ingest(options: &Options, name: &str, card: &Card, plan: bool) -> anyhow::Result<Exit> {
    let Some((day, camera)) = &card.place else {
        return shoot(options, name, card);
    };
    let command = |plan: bool| {
        agent(options, &["ingest"])
            .flag(plan, "--plan")
            .flag(card.rushes_later, "--rushes-later")
            .arg("--day")
            .arg(day.to_string())
            .arg("--camera")
            .arg(camera)
            .volume(options)
            .args(&["--", name])
            .arg(&card.folder)
    };
    let Some(answer) = finish(options, command(true))? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        let destination: Destination = part(&answer, "destination")?;
        out::line(&destination_text(&destination))?;
    }
    if plan {
        return Ok(Exit::Good);
    }
    if !disk_is_agreed(options)? {
        return Ok(Exit::Declined);
    }
    let Some(answer) = finish(options, command(false))? else {
        return Ok(Exit::Failed);
    };
    let (text, exit) = ingest_text(&answer["ingest"], name)?;
    if !options.json {
        out::line(&text)?;
    }
    Ok(exit)
}

/// Banc works out the day and the camera, and says what it cannot know.
fn shoot(options: &Options, name: &str, card: &Card) -> anyhow::Result<Exit> {
    if !disk_is_agreed(options)? {
        return Ok(Exit::Declined);
    }
    let call = agent(options, &["ingest"])
        .flag(card.rushes_later, "--rushes-later")
        .volume(options)
        .args(&["--", name])
        .arg(&card.folder);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    let ingest = &answer["ingest"];
    let (text, exit) = if ingest["choose"] == true {
        let text = format!(
            "This is not only a camera card, so nothing was copied. `banc add {name} <folder>` shows what is in it and where it goes."
        );
        (text, Exit::Failed)
    } else if ingest["question"].is_object() {
        (
            question_text(&part(ingest, "question")?, name),
            Exit::Failed,
        )
    } else {
        let (text, exit) = ingest_text(ingest, name)?;
        let folder = ingest["folder"].as_str();
        let folder = folder
            .map(|folder| format!("In {folder}. "))
            .unwrap_or_default();
        (format!("{folder}{text}"), exit)
    };
    if !options.json {
        out::line(&text)?;
    }
    Ok(exit)
}

fn question_text(question: &Question, name: &str) -> String {
    let mut unknown = Vec::new();
    if !question.is_card {
        unknown.push("whether all of it is a card");
    }
    if !question.camera_known {
        unknown.push("which camera of the shoot it is");
    }
    if !question.day_known {
        unknown.push("the day of the shoot");
    }
    format!(
        "Nothing was copied: Banc cannot tell {}. Say it, for example:\n  banc ingest \"{name}\" \"{}\" --day {} --camera {}",
        unknown.join(", nor "),
        question.source.display(),
        question.day,
        question.camera
    )
}

pub fn move_card(
    options: &Options,
    name: &str,
    card: &str,
    (day, camera): (u16, &str),
) -> anyhow::Result<Exit> {
    let call = agent(options, &["ingest", "--move", "--day"])
        .arg(day.to_string())
        .arg("--camera")
        .arg(camera)
        .volume(options)
        .args(&["--", name, card]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        let folder = answer["ingest"]["folder"].as_str().unwrap_or_default();
        out::line(&format!("The card is in {folder} now."))?;
    }
    Ok(Exit::Good)
}

/// The same text with `--json`: it is a listing already.
pub fn list_card(folder: &Path) -> anyhow::Result<Exit> {
    let listing = banc_agent::project::cameras::listing(folder)
        .with_context(|| format!("reading {}", folder.display()))?;
    out::line(listing.trim_end())?;
    Ok(Exit::Good)
}

pub fn read_clip(file: &Path) -> anyhow::Result<Exit> {
    // The reader of facts says nothing of a file that it cannot open.
    std::fs::File::open(file).with_context(|| format!("reading {}", file.display()))?;
    let facts = banc_agent::project::facts::read(file);
    out::line(&serde_json::to_string_pretty(&facts)?)?;
    Ok(Exit::Good)
}

fn destination_text(destination: &Destination) -> String {
    if destination.again {
        format!(
            "This card seems to be in {} already: only what is missing is copied.",
            destination.folder
        )
    } else {
        format!("This card goes to {}.", destination.folder)
    }
}

fn ingest_text(ingest: &Value, name: &str) -> anyhow::Result<(String, Exit)> {
    let refused: Vec<Problem> = part(ingest, "refused")?;
    if !refused.is_empty() {
        let mut lines = vec!["Nothing was copied:".to_owned()];
        lines.extend(refused.iter().map(|problem| {
            let why = match problem.kind {
                ProblemKind::BadName => "this name does not exist on every system",
                ProblemKind::Twins => "another file differs only by its case",
                ProblemKind::Taken => "the project has another file at this place",
            };
            format!("  {}: {why}", problem.path)
        }));
        return Ok((lines.join("\n"), Exit::Failed));
    }
    let look = format!("`banc cards {name}` says when the card can be formatted.");
    if ingest["stopped"] == true {
        let text = format!("The copy stopped before its end. DO NOT FORMAT THE CARD. {look}");
        return Ok((text, Exit::Failed));
    }
    if let Some(code) = ingest["publish_error"].as_str() {
        let why = text::error(code, "");
        let text = format!("The card is copied, but not sent to the team yet: {why}\n{look}");
        return Ok((text, Exit::Failed));
    }
    Ok((
        format!("The card is copied and verified. {look}"),
        Exit::Good,
    ))
}

/// Never tells the service that a person saw it: the notification of the
/// window has to come all the same.
pub fn cards(options: &Options, name: &str) -> anyhow::Result<Exit> {
    let call = agent(options, &["ingest", "--check"])
        .volume(options)
        .args(&["--", name]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        out::line(&cards_text(&part::<Vec<_>>(&answer, "ingests")?))?;
    }
    Ok(Exit::Good)
}

pub fn send_rushes(options: &Options, name: &str) -> anyhow::Result<Exit> {
    let call = agent(options, &["ingest", "--send-rushes"])
        .volume(options)
        .args(&["--", name]);
    let Some(answer) = finish(options, call)? else {
        return Ok(Exit::Failed);
    };
    let ingest = &answer["ingest"];
    let error = ingest["publish_error"].as_str();
    if !options.json {
        out::line(&match error {
            Some(code) => format!(
                "The rushes are not sent yet: {}. Banc sends them once it can.",
                text::error(code, "").trim_end_matches('.')
            ),
            None if ingest["cards"] == 0 => "No rushes were held back here.".to_owned(),
            None => format!("The rushes are on their way. `banc cards {name}` says where."),
        })?;
    }
    Ok(if error.is_some() {
        Exit::Failed
    } else {
        Exit::Good
    })
}

/// How far the parts of a card are.
fn details(card: &Summary) -> Vec<String> {
    let mut lines = Vec::new();
    if card.proxies.files > 0 {
        lines.push(format!(
            "proxies: {} of {} sent, {} on the depot",
            card.proxies.published, card.proxies.files, card.proxies.at_depot
        ));
    }
    if card.held > 0 {
        lines.push(format!(
            "NOT SENT, held back: {} ({}). `banc send-rushes` sends them",
            count(card.held, "rush file"),
            size(card.held_bytes)
        ));
    }
    if card.unlinked_total > 0 {
        lines.push(format!(
            "proxies left as the camera put them, their original is in doubt: {}",
            card.unlinked.join(", ")
        ));
    }
    lines
}

/// Loose rushes: what they were copied from is no card to format.
fn loose_text(card: &Summary) -> String {
    match card.state {
        State::Safe => "copied, and on the depot".to_owned(),
        State::Copying => "being copied".to_owned(),
        State::Interrupted | State::Stopped => {
            "not copied whole: add these files again, or `banc add <project> --resume`".to_owned()
        }
        State::Freed => "deleted here since to free some space, and on the depot".to_owned(),
        State::Changed => format!(
            "{} changed here since the copy: {}",
            count(card.changed_total, "file"),
            card.changed.join(", ")
        ),
        State::Waiting => format!(
            "copied, {} of {} on the depot",
            card.at_depot,
            count(card.files, "file")
        ),
    }
}

/// Only [`State::Safe`] says that a card can be formatted, and only of a
/// whole card.
fn cards_text(cards: &[Summary]) -> String {
    if cards.is_empty() {
        return "No card was copied on this machine for this project.".to_owned();
    }
    let lines = cards.iter().map(|card| {
        let verdict = match card.state {
            _ if card.loose => loose_text(card),
            State::Safe => "SAFE, it can be formatted".to_owned(),
            State::Copying => "DO NOT FORMAT, it is being copied".to_owned(),
            State::Interrupted => "DO NOT FORMAT, the copy was cut: ask for it again".to_owned(),
            State::Stopped => {
                let why = card.stopped.as_ref().map(|stopped| stopped.message.clone());
                let why = why.unwrap_or_default();
                format!("DO NOT FORMAT, the copy stopped: {why}")
            }
            State::Freed => {
                "DO NOT FORMAT, its files were deleted here and only the depot has them".to_owned()
            }
            State::Changed => format!(
                "DO NOT FORMAT, {} changed here since the copy: {}",
                count(card.changed_total, "file"),
                card.changed.join(", ")
            ),
            State::Waiting => format!(
                "DO NOT FORMAT YET, {} of {} on the depot",
                card.at_depot,
                count(card.files, "file")
            ),
        };
        let mut text = format!(
            "{}  {} ({})\n  from {} on {}\n  {verdict}",
            card.folder,
            count(card.files, "file"),
            size(card.bytes),
            card.source.display(),
            out::date(card.started_at)
        );
        for line in details(card) {
            text.push_str(&format!("\n  {line}"));
        }
        if card.left_out_total > 0 {
            text.push_str(&format!(
                "\n  left out, hidden files or links: {}",
                count(card.left_out_total, "file")
            ));
        }
        text
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// What is deleted is the list that the person saw: `banc-agent` checks each
/// file of it again, and asks the other machines for a proof.
pub fn free(options: &Options, name: &str) -> anyhow::Result<Exit> {
    let command = |look: bool| {
        agent(options, &["project", "free"])
            .flag(look, "--look")
            .volume(options)
            .args(&["--", name])
    };
    let Some(answer) = finish(options, command(true))? else {
        return Ok(Exit::Failed);
    };
    let plan: Plan = part(&answer, "plan")?;
    let files = &answer["plan"]["files"];
    let sizes = files.as_array().into_iter().flatten();
    let bytes: u64 = sizes.filter_map(|file| file["size"].as_u64()).sum();
    if !options.json {
        out::line(&plan_text(&plan, bytes))?;
    }
    if plan.files.is_empty() {
        return Ok(Exit::Good);
    }
    let question = format!(
        "Delete {} ({}) of \"{name}\" from this machine?",
        count(plan.files.len(), "file"),
        size(bytes)
    );
    if !out::agrees(&question, options.yes)? {
        return Ok(Exit::Declined);
    }
    let list = serde_json::to_vec(files)?;
    let Some(answer) = finish(options, command(false).input(list))? else {
        return Ok(Exit::Failed);
    };
    let freed: Freed = part(&answer, "freed")?;
    if !options.json {
        let mut text = format!(
            "{} deleted here, {} freed. `banc sync --freed` fetches them again.",
            count(freed.files, "file"),
            size(freed.bytes)
        );
        if !freed.kept.is_empty() {
            text.push_str(&format!("\nKept after all:\n{}", kept_text(&freed.kept)));
        }
        out::line(&text)?;
    }
    Ok(Exit::Good)
}

/// Lines of files shown, so that the question stays on the screen.
const SHOWN: usize = 20;

fn plan_text(plan: &Plan, bytes: u64) -> String {
    let mut lines = Vec::new();
    let here = plan.usage.iter().filter(|usage| usage.here_files > 0);
    for usage in here {
        lines.push(format!(
            "Here: {} of {}, {}",
            size(usage.here_bytes),
            class_name(usage.class),
            count(usage.here_files, "file")
        ));
    }
    if plan.files.is_empty() {
        lines.push("Nothing can be deleted here.".to_owned());
    } else {
        lines.push(format!(
            "Can be deleted here, because other machines have them: {} ({})",
            count(plan.files.len(), "file"),
            size(bytes)
        ));
        let shown = plan.files.iter().take(SHOWN);
        lines.extend(shown.map(|file| format!("  {}", file.path)));
        if plan.files.len() > SHOWN {
            lines.push(format!("  and {} more", plan.files.len() - SHOWN));
        }
    }
    if !plan.kept.is_empty() {
        lines.push(format!("Stay here:\n{}", kept_text(&plan.kept)));
    }
    lines.join("\n")
}

/// One line per reason.
fn kept_text(kept: &[Kept]) -> String {
    let mut reasons: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for file in kept {
        let machine = file.machine.as_deref().unwrap_or("a machine");
        let why = match file.reason {
            Reason::NotPublished => "not sent to the team yet".to_owned(),
            Reason::Changed => "changed since the last synchronization".to_owned(),
            Reason::Busy => "written a moment ago".to_owned(),
            Reason::Retired => "retired from the project: they would not come back".to_owned(),
            Reason::Link => "not plain files".to_owned(),
            Reason::NoDepot => "no depot has them".to_owned(),
            Reason::DepotSilent => format!("the depot \"{machine}\" does not answer"),
            Reason::Contested => "the server refused: they changed meanwhile, or it is an older one that wants another copy of the rushes".to_owned(),
            Reason::Unknown => "nobody could tell whether they are safe".to_owned(),
            Reason::InUse => "Resolve is open on this project, or Banc cannot tell on which one".to_owned(),
            Reason::Copying => "a card is being copied into the project".to_owned(),
            Reason::Card => "of a card that cannot be formatted yet".to_owned(),
            Reason::Empty => "empty files".to_owned(),
            Reason::Failed => "they could not be read or deleted".to_owned(),
        };
        let sum = reasons.entry(why).or_default();
        sum.0 += 1;
        sum.1 += file.size;
    }
    let lines = reasons.iter().map(|(why, (files, bytes))| {
        format!("  {} ({}): {why}", count(*files, "file"), size(*bytes))
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(state: &str) -> Summary {
        let stopped = json!({ "code": "x", "path": "a", "message": "the card is gone" });
        serde_json::from_value(json!({
            "state": state, "started_at": 1_800_000_000, "source": "/media/card", "day": 3,
            "camera": "A", "folder": "Rushes/D03/CamA/Carte01", "files": 4, "bytes": 2_000_000,
            "copied": 4, "published": 4, "at_depot": 1, "confirmed_at": null, "stopped": stopped,
            "changed": ["b.mov"], "changed_total": 1, "left_out": [], "left_out_total": 0
        }))
        .unwrap()
    }

    #[test]
    fn who_does_not_see_a_project_is_named() {
        let project = |layout: &str| -> Project {
            serde_json::from_value(json!({
                "id": 1, "uid": "u", "name": "Film", "files": 0, "bytes": 0, "at_depot": 0,
                "created_at": 0, "layout": layout
            }))
            .unwrap()
        };
        let behind = [Behind {
            user: "Paul".to_owned(),
            machine: "PC".to_owned(),
        }];
        assert!(behind_lines(&[project("classic")], &behind).is_empty());
        let lines = behind_lines(&[project("classic"), project("numbered")], &behind);
        assert!(lines[0].starts_with("Paul (PC) does not see"), "{lines:?}");
        assert!(behind_lines(&[project("numbered")], &[]).is_empty());
    }

    /// The words that make someone erase a card.
    #[test]
    fn only_a_safe_card_can_be_formatted() {
        let safe = cards_text(&[card("safe")]);
        assert!(safe.contains("SAFE, it can be formatted"), "{safe}");
        assert!(!safe.contains("DO NOT"));
        for state in [
            "copying",
            "interrupted",
            "stopped",
            "changed",
            "waiting",
            "freed",
        ] {
            let text = cards_text(&[card(state)]);
            assert!(text.contains("DO NOT FORMAT"), "{text}");
            assert!(!text.contains("SAFE"), "{text}");
        }
        for state in [
            "safe",
            "copying",
            "interrupted",
            "stopped",
            "changed",
            "waiting",
            "freed",
        ] {
            let loose = Summary {
                loose: true,
                ..card(state)
            };
            let text = cards_text(&[loose]).to_lowercase();
            assert!(!text.contains("format"), "{text}");
        }
        assert!(cards_text(&[card("waiting")]).contains("1 of 4 files on the depot"));
        assert!(cards_text(&[card("stopped")]).contains("the card is gone"));
    }

    #[test]
    fn the_end_of_a_copy() {
        let end = |ingest: Value| ingest_text(&ingest, "Film").unwrap();
        let (text, exit) = end(json!({ "refused": [], "stopped": false, "publish_error": null }));
        assert_eq!(exit, Exit::Good);
        assert!(text.contains("copied and verified"));
        let (text, exit) = end(json!({ "refused": [], "stopped": true, "publish_error": null }));
        assert_eq!(exit, Exit::Failed);
        assert!(text.contains("DO NOT FORMAT"));
        let offline =
            json!({ "refused": [], "stopped": false, "publish_error": "server_unreachable" });
        let (text, exit) = end(offline);
        assert_eq!(exit, Exit::Failed);
        assert!(text.contains("not sent to the team"));
        let (text, exit) = end(json!({ "refused": [{ "path": "a:b", "kind": "bad_name" }] }));
        assert_eq!(exit, Exit::Failed);
        assert!(text.contains("Nothing was copied") && text.contains("a:b"));
        assert!(
            ingest_text(&json!({}), "Film").is_err(),
            "never good by default"
        );
    }

    #[test]
    fn a_synchronization() {
        let report: Report = serde_json::from_value(json!({
            "folder": "/Volumes/Banc/Film", "published": 1, "received": 2, "on_demand": 3,
            "on_demand_bytes": 5_000_000_000u64, "freed": 1,
            "conflicts": [{ "path": "a.wav", "kept_as": "a (lea).wav" }],
            "issues": [{ "path": "b.mov", "kind": "damaged", "detail": "" }]
        }))
        .unwrap();
        let text = sync_text("Film", &report);
        for part in [
            "Film: 1 file sent, 2 received.",
            "3 files (5.0 GB). --originals",
            "1 file. --freed",
            "a.wav: the one of this machine is now a (lea).wav",
            "Not done: b.mov: it is not the file of the team any more",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn the_clips_found() {
        let clip = |here: bool, proxy_here: bool| -> Clip {
            serde_json::from_value(json!({
                "path": "01_RUSHES/D01/CAM_A/A001.mov", "size": 1, "here": here,
                "proxy": null, "proxy_here": proxy_here, "text": "", "time": null,
                "facts": { "timecode": "10:12:05:00", "model": "FX6" }
            }))
            .unwrap()
        };
        assert!(found_text(&[]).starts_with("No clip"));
        let text = found_text(&[clip(false, true)]);
        assert!(
            text.contains("A001.mov  10:12:05:00  FX6     its proxy"),
            "{text}"
        );
        let noted = Clip {
            good: true,
            note: "Soft at the end.".into(),
            ..clip(true, false)
        };
        assert!(found_text(&[noted]).contains("good take, Soft at the end."));
        let text = found_text(&vec![clip(true, false); MAX_FOUND + 2]);
        assert!(text.ends_with("And 2 other clips: add a word."), "{text}");
    }

    #[test]
    fn what_a_machine_keeps() {
        let amount = |files: u64, bytes: u64| json!({ "files": files, "bytes": bytes });
        let group =
            |class, here, away| json!({ "class": class, "folder": "", "here": here, "away": away });
        let media: Media = serde_json::from_value(json!({
            "groups": [
                group("original", amount(2, 20), amount(1, 10)),
                group("proxy", amount(3, 3), amount(4, 4)),
            ],
            "to_send": amount(0, 0), "to_receive": amount(0, 0)
        }))
        .unwrap();
        assert!(media_text(&media).contains("keeps: proxies, sounds"));
        let bytes = |keep| {
            let (goes, comes) = change(&media, keep);
            (goes.bytes, comes.bytes)
        };
        assert_eq!(bytes(Keep::Everything), (0, 14));
        assert_eq!(bytes(Keep::Proxies), (20, 4));
        assert_eq!(bytes(Keep::Nothing), (23, 0));

        let report: Report = serde_json::from_value(json!({
            "folder": "/v/Film", "published": 0, "received": 0, "on_demand": 3,
            "on_demand_bytes": 30, "freed": 1, "conflicts": [], "issues": [], "keep": "nothing",
            "offload": {
                "files": 2, "bytes": 20, "alone": 1, "kept_files": 4, "kept_bytes": 9,
                "waiting": true,
                "kept": [{ "path": "a", "size": 9, "reason": "no_depot", "machine": null }]
            }
        }))
        .unwrap();
        let text = sync_text("Film", &report);
        for part in [
            "keeps nothing of it. In the project: 3 files (30 B)",
            "Deleted here: 2 files (20 B).",
            "only copy of 1 file.",
            "1 file (9 B): no depot has them",
            "and 3 files more",
            "tries again by itself",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn what_can_be_freed_is_shown_with_what_stays() {
        let hash = banc_proto::hash::Hash::of(b"a");
        let files: Vec<_> = (0..25)
            .map(|n| json!({ "path": format!("Audio/{n}.wav"), "hash": hash, "size": 10, "modified": null }))
            .collect();
        let kept = json!([
            { "path": "a", "size": 5, "reason": "depot_silent", "machine": "NAS" },
            { "path": "b", "size": 5, "reason": "depot_silent", "machine": "NAS" },
            { "path": "c", "size": 1, "reason": "not_published", "machine": null }
        ]);
        let plan: Plan = serde_json::from_value(json!({
            "usage": [{ "class": "media", "here_files": 28, "here_bytes": 261, "team_files": 28, "team_bytes": 261 }],
            "files": files, "kept": kept, "opened_at": null
        }))
        .unwrap();
        let text = plan_text(&plan, 250);
        assert!(text.contains("25 files (250 B)"), "{text}");
        assert!(text.contains("  and 5 more"), "{text}");
        assert!(
            text.contains("2 files (10 B): the depot \"NAS\" does not answer"),
            "{text}"
        );
        assert!(
            text.contains("1 file (1 B): not sent to the team yet"),
            "{text}"
        );
        let none = Plan {
            files: Vec::new(),
            ..plan
        };
        assert!(plan_text(&none, 0).contains("Nothing can be deleted here."));
    }

    #[test]
    fn projects_and_people() {
        let project: Project = serde_json::from_value(json!({
            "id": 7, "uid": "u", "name": "Film", "title": "Le film", "files": 3, "bytes": 1000,
            "at_depot": 2, "created_at": 0, "archived_at": 5
        }))
        .unwrap();
        let projects = vec![project];
        let text = project_table(&projects);
        assert!(
            text.contains("Film (Le film)") && text.contains("2 of 3"),
            "{text}"
        );
        assert!(text.ends_with("archived"));
        let mut small = projects[0].clone();
        (small.archived_at, small.on_proxies) = (None, 2);
        let text = project_table(&vec![small]);
        assert!(text.ends_with("2 clips still on their proxies"), "{text}");
        let one = |project| Presence {
            project,
            machine_id: 1,
            user: "Lea".to_owned(),
            machine: "MAC".to_owned(),
            apart: None,
        };
        let text = presence_table(&[one(7), one(8)], &projects);
        assert!(text.contains("Film (Le film)  Lea     MAC"), "{text}");
        assert!(text.contains("project 8"));
        assert!(!text.contains("at the same time"), "{text}");

        let mut old = one(7);
        old.apart = Some(Apart::Agent);
        let text = presence_table(&[old], &projects);
        assert!(text.contains("update Banc there first"), "{text}");

        let older = older_resolve(&OlderResolve {
            machine_id: 1,
            user: "Lea".to_owned(),
            machine: "MAC".to_owned(),
            version: "21.0.4".to_owned(),
            newer_machine: "PC".to_owned(),
            newer_version: "21.1".to_owned(),
        });
        assert!(older.starts_with("MAC has Resolve 21.0.4, PC has Resolve 21.1"));
    }

    #[test]
    fn progress_of_each_program() {
        let line = json!({ "type": "progress", "step": "copy",
            "progress": { "done": 1, "total": 4, "percent": 30, "path": "a.mov" } });
        assert_eq!(progress_text(&line).unwrap(), "copying: 1 of 4, 30%  a.mov");
        let line =
            json!({ "type": "progress", "progress": { "done": 1, "total": 4, "path": "a" } });
        assert_eq!(progress_text(&line).unwrap(), "working: 1 of 4  a");
        assert_eq!(progress_text(&json!({ "type": "done" })), None);
    }
}
