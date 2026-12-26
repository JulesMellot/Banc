//! `banc add`: what the window does with files dropped on a project. The plan
//! first, then the copy, then Resolve if asked.

use std::path::PathBuf;

use anyhow::Context;
use banc_agent::project::bring::{Brought, Choice, Ended, Plan, Reason, Shown, Wish};
use banc_agent::project::ingest::ProblemKind;
use banc_agent::project::sort::{DayFrom, Goes, Guess, Kind};
use serde_json::Value;

use crate::args::{Add, Options};
use crate::child::part;
use crate::out::{self, count, size, Exit};
use crate::project::{agent, disk_is_agreed, finish};
use crate::{resolve, text};

/// Folders and files shown for each group.
const SHOWN: usize = 5;

fn step(options: &Options, action: &str, name: &str) -> crate::child::Call {
    agent(options, &["drop", action])
        .volume(options)
        .args(&["--", name])
}

pub fn run(options: &Options, name: &str, what: &Add) -> anyhow::Result<Exit> {
    match what {
        Add::Files {
            paths,
            sets,
            plan,
            resolve,
        } => add(options, name, paths, sets, *plan, *resolve),
        Add::Resume { resolve } => {
            let answer = finish(options, step(options, "resume", name))?;
            end(options, name, answer, *resolve)
        }
        Add::Forget => {
            if finish(options, step(options, "forget", name))?.is_none() {
                return Ok(Exit::Failed);
            }
            if !options.json {
                out::line("Banc will not go on with this copy. What is copied stays.")?;
            }
            Ok(Exit::Good)
        }
    }
}

fn add(
    options: &Options,
    name: &str,
    paths: &[PathBuf],
    sets: &[(usize, Choice)],
    only_plan: bool,
    import: bool,
) -> anyhow::Result<Exit> {
    // The numbers of the cards and the free space are those of its disk.
    if !disk_is_agreed(options)? {
        return Ok(Exit::Declined);
    }
    let sources = paths.iter().map(std::path::absolute);
    let mut wish = Wish {
        sources: sources
            .collect::<Result<_, _>>()
            .context("reading a path")?,
        ..Wish::default()
    };
    // What a script reads is the plan as it will be done.
    let quiet = Options {
        json: options.json && sets.is_empty(),
        ..options.clone()
    };
    let look = |options: &Options, wish: &Wish| -> anyhow::Result<Option<Plan>> {
        let call = step(options, "plan", name).input(serde_json::to_vec(wish)?);
        let answer = finish(options, call)?;
        answer.map(|answer| part(&answer, "plan")).transpose()
    };
    let Some(mut plan) = look(&quiet, &wish)? else {
        return Ok(Exit::Failed);
    };
    if !sets.is_empty() {
        wish.choices = plan
            .groups
            .iter()
            .map(|group| group.choice.clone())
            .collect();
        for (number, choice) in sets {
            let Some(place) = wish.choices.get_mut(number - 1) else {
                let groups = count(plan.groups.len(), "group");
                out::complain(&format!("--set {number}: the plan has {groups}"));
                return Ok(Exit::Usage);
            };
            if !plan.groups[number - 1].may_go.contains(&choice.goes) {
                out::complain(&format!("--set {number}: this group cannot go there"));
                return Ok(Exit::Usage);
            }
            place.clone_from(choice);
        }
        wish.mark = Some(plan.mark);
        plan = match look(options, &wish)? {
            Some(plan) => plan,
            None => return Ok(Exit::Failed),
        };
    }
    if !options.json {
        out::line(&plan_text(&plan))?;
    }
    if only_plan {
        return Ok(Exit::Good);
    }
    if !plan.fits {
        out::complain(&text::error("ingest_no_space", ""));
        return Ok(Exit::Failed);
    }
    if plan.files == 0 {
        return Ok(Exit::good_if(plan.groups.iter().all(Shown::can_go)));
    }
    let question = format!(
        "Copy {} ({}) into \"{name}\"?",
        count(plan.files, "file"),
        size(plan.bytes)
    );
    if !out::agrees(&question, options.yes)? {
        return Ok(Exit::Declined);
    }
    wish.mark = Some(plan.mark);
    wish.choices = plan.groups.into_iter().map(|group| group.choice).collect();
    let call = step(options, "copy", name).input(serde_json::to_vec(&wish)?);
    let answer = finish(options, call)?;
    end(options, name, answer, import)
}

fn end(options: &Options, name: &str, answer: Option<Value>, import: bool) -> anyhow::Result<Exit> {
    let Some(answer) = answer else {
        return Ok(Exit::Failed);
    };
    let brought: Brought = part(&answer, "brought")?;
    let (text, exit) = brought_text(&brought, name);
    if !options.json {
        out::line(&text)?;
    }
    if !import {
        return Ok(exit);
    }
    let imported = resolve::import(options, name)?;
    Ok(if exit == Exit::Good { imported } else { exit })
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Card => "card",
        Kind::Rushes => "rushes",
        Kind::Video => "videos",
        Kind::Sound => "sounds",
        Kind::Image => "images",
        Kind::Other => "files that Banc does not know",
    }
}

fn plan_text(plan: &Plan) -> String {
    let mut lines = Vec::new();
    for (number, group) in plan.groups.iter().enumerate() {
        let name = match &group.name {
            Some(name) => format!(" \"{name}\""),
            None => String::new(),
        };
        lines.push(format!(
            "{}. {}{name}: {} ({})",
            number + 1,
            kind_name(group.kind),
            count(group.files, "file"),
            size(group.bytes)
        ));
        lines.extend(
            group_lines(group)
                .into_iter()
                .map(|line| format!("   {line}")),
        );
    }
    if plan.left_out_total > 0 {
        lines.push(format!("Left out: {}", count(plan.left_out_total, "file")));
        lines.extend(plan.left_out.iter().map(|left| {
            let why = match left.reason {
                Reason::Hidden => "hidden",
                Reason::Link => "a link, or no file",
                Reason::Unreadable => "it cannot be read",
                Reason::BadName => "its name cannot be read",
                Reason::InBanc => "in the folder of Banc already, or around it",
                Reason::TooLong => "its folders and its name are too long",
            };
            format!("   {}: {why}", left.path)
        }));
        if plan.left_out_total > plan.left_out.len() {
            let more = plan.left_out_total - plan.left_out.len();
            lines.push(format!("   and {more} more"));
        }
    }
    lines.push(format!(
        "To write: {}, {} free on the disk of the projects.",
        size(plan.needed),
        size(plan.available)
    ));
    lines.join("\n")
}

fn group_lines(group: &Shown) -> Vec<String> {
    let mut lines = Vec::new();
    if group.kind != Kind::Card {
        lines.push(group.names.join(", "));
    }
    match group.guess {
        Some(Guess::Format) => lines.push("a guess: files of a camera format".to_owned()),
        Some(Guess::Piece) => lines.push("a guess: a piece of a card".to_owned()),
        Some(Guess::Files) => lines.push("a guess: files named as by a camera".to_owned()),
        Some(Guess::Folder) => lines.push("a guess: the name of the folder".to_owned()),
        None => {}
    }
    if group.by_name {
        lines.push("a guess: music, voices or effects, by the names of the folders".to_owned());
    }
    if let Some(code) = &group.error {
        lines.push(format!("NOT COPIED: {}", text::error(code, "")));
        return lines;
    }
    if group.problems_total > 0 {
        lines.push(format!(
            "NOT COPIED, {}:",
            count(group.problems_total, "problem")
        ));
        lines.extend(group.problems.iter().take(SHOWN).map(|problem| {
            let why = match problem.kind {
                ProblemKind::BadName => "this name does not exist on every system",
                ProblemKind::Twins => "another file differs only by its case",
                ProblemKind::Taken => "the project has another file at this place",
            };
            format!("  {}: {why}", problem.path)
        }));
        return lines;
    }
    if let Some(destination) = &group.destination {
        let again = if destination.again {
            ", where it seems to be already: only what is missing is copied"
        } else {
            ""
        };
        lines.push(format!("-> {}{again}", destination.folder));
        let day = match group.day_from {
            _ if group.choice.goes != Goes::Rushes => None,
            DayFrom::Name | DayFrom::Project => None,
            DayFrom::Dates => Some("the day comes from the dates of the files"),
            DayFrom::Nothing => Some("nothing says the day"),
        };
        let camera = (!group.camera_known).then_some("nothing says the camera");
        let unsure: Vec<&str> = day.into_iter().chain(camera).collect();
        if !unsure.is_empty() && !destination.again {
            lines.push(format!("check it: {}", unsure.join(", ")));
        }
        return lines;
    }
    if group.choice.goes == Goes::Nowhere {
        lines.push("-> not copied, unless --set says where".to_owned());
        return lines;
    }
    let folders = group.folders.iter().take(SHOWN);
    lines.extend(folders.map(|folder| format!("-> {folder}")));
    if group.folders_total > SHOWN {
        lines.push(format!(
            "   and {} more folders",
            group.folders_total - SHOWN
        ));
    }
    if group.already > 0 {
        lines.push(format!(
            "there already, it seems: {}",
            count(group.already, "file")
        ));
    }
    if group.renamed > 0 {
        let files = count(group.renamed, "file");
        lines.push(format!(
            "another file has this name, a number is added: {files}"
        ));
    }
    lines
}

fn brought_text(brought: &Brought, name: &str) -> (String, Exit) {
    let mut lines = Vec::new();
    let mut good = brought.complete;
    for card in &brought.cards {
        let what = card.name.as_deref().unwrap_or("rushes");
        lines.push(match card.ended {
            Ended::Copied => format!("\"{what}\" is copied and verified."),
            Ended::Refused => {
                good = false;
                format!("\"{what}\" was not copied.")
            }
            Ended::Stopped => match &card.code {
                Some(code) => format!("\"{what}\" stopped: {}", text::error(code, "")),
                None => format!("\"{what}\" stopped before its end."),
            },
        });
    }
    let assets = &brought.assets;
    if assets.copied + assets.already > 0 {
        lines.push(format!(
            "Sounds, images and others: {} copied, {} there already.",
            assets.copied, assets.already
        ));
    }
    for renamed in &assets.renamed {
        lines.push(format!("{} is now {}.", renamed.wanted, renamed.path));
    }
    for failed in &assets.failed {
        let why = text::error(&failed.code, "");
        lines.push(format!("Not copied: {}: {why}", failed.path.display()));
    }
    if let Some(code) = &brought.publish_error {
        good = false;
        let why = text::error(code, "");
        lines.push(format!(
            "All is copied here, but not sent to the team yet: {why}"
        ));
    }
    if !brought.complete {
        lines.push(format!("`banc add {name} --resume` goes on with the rest."));
    }
    if !brought.cards.is_empty() {
        lines.push(format!(
            "`banc cards {name}` says which cards can be formatted."
        ));
    }
    (lines.join("\n"), Exit::good_if(good))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn plan() -> Value {
        let group = |kind: &str, goes: &str| {
            json!({
                "kind": kind, "name": "CamB", "source": "/disk/CamB", "files": 2,
                "bytes": 2_000_000, "names": ["a.x", "b.x"], "guess": null,
                "day_from": "nothing", "camera_known": true, "may_go": [goes, "nowhere"],
                "choice": { "goes": goes, "day": 3, "camera": "B" }, "destination": null,
                "folders": [], "folders_total": 0, "already": 0, "renamed": 0,
                "problems": [], "problems_total": 0, "error": null
            })
        };
        let mut card = group("card", "rushes");
        card["destination"] = json!({ "folder": "Rushes/D03/CamB/Carte01", "again": false });
        let mut rushes = group("rushes", "rushes");
        rushes["guess"] = json!("folder");
        rushes["problems"] = json!([{ "path": "a:b.mov", "kind": "bad_name" }]);
        rushes["problems_total"] = json!(1);
        let mut sound = group("sound", "audio");
        sound["folders"] = json!(["Audio", "Audio/Voix"]);
        sound["folders_total"] = json!(2);
        sound["renamed"] = json!(1);
        json!({
            "mark": banc_proto::hash::Hash::of(b"a"),
            "groups": [card, rushes, sound, group("other", "nowhere")],
            "left_out": [{ "path": "/disk/.x", "reason": "hidden" }], "left_out_total": 3,
            "files": 4, "bytes": 4_000_000, "needed": 4_000_000, "available": 9_000_000,
            "fits": true
        })
    }

    #[test]
    fn the_plan_says_everything_that_matters() {
        let text = plan_text(&serde_json::from_value(plan()).unwrap());
        for part in [
            "1. card \"CamB\": 2 files (2.0 MB)\n   -> Rushes/D03/CamB/Carte01",
            "check it: nothing says the day",
            "a guess: the name of the folder",
            "NOT COPIED, 1 problem:",
            "a:b.mov: this name does not exist on every system",
            "-> Audio/Voix",
            "a number is added: 1 file",
            "4. files that Banc does not know",
            "-> not copied, unless --set says where",
            "Left out: 3 files\n   /disk/.x: hidden\n   and 2 more",
            "To write: 4.0 MB, 9.0 MB free",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(text.is_ascii());
    }

    #[test]
    fn the_end_never_allows_to_format() {
        let end = |brought: Value| brought_text(&serde_json::from_value(brought).unwrap(), "Film");
        let assets = json!({ "copied": 2, "already": 1, "failed": [],
            "renamed": [{ "wanted": "Audio/a.wav", "path": "Audio/a 2.wav" }] });
        let card =
            |ended: &str| json!({ "group": 0, "name": "CamB", "ended": ended, "code": null });
        let mut brought = json!({
            "cards": [card("copied")], "assets": assets, "failed_total": 0, "renamed_total": 1,
            "publish_error": null, "complete": true
        });
        let (text, exit) = end(brought.clone());
        assert_eq!(exit, Exit::Good);
        assert!(text.contains("\"CamB\" is copied and verified."), "{text}");
        assert!(text.contains("Audio/a.wav is now Audio/a 2.wav."), "{text}");
        assert!(text.contains("`banc cards Film` says which"), "{text}");
        brought["cards"] = json!([card("stopped")]);
        brought["complete"] = json!(false);
        let (text, exit) = end(brought.clone());
        assert_eq!(exit, Exit::Failed);
        assert!(text.contains("--resume"), "{text}");
        brought["cards"] = json!([card("refused")]);
        brought["complete"] = json!(true);
        assert_eq!(end(brought).1, Exit::Failed);
    }
}
