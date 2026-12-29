//! `banc import`: a project begun without Banc, through `banc-session
//! existing`. The plan is shown first, and a person agrees.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{json, Value};

use crate::args::{Import, Options};
use crate::out::{self, count, size, Exit};
use crate::resolve::{opening_text, session, why, word, words};

/// Lines shown of each list, so that the question stays on the screen.
const SHOWN: usize = 10;

pub fn import(
    options: &Options,
    name: &str,
    step: &Import,
    search: Option<&Path>,
    close: bool,
) -> anyhow::Result<Exit> {
    let act = |args: &[&str], more: Option<&Path>, input: Option<Vec<u8>>| {
        let mut call = session(options, &["existing"]).args(args);
        if let Some(more) = more {
            call = call.arg(more);
        }
        if let Some(input) = input {
            call = call.input(input);
        }
        let call = call.flag(close, "--close-project").volume(options);
        let mut progress = out::Progress::new();
        let ended = call.args(&["--", name]).run(options, &mut |state| {
            if let Some(text) = opening_text(state).or_else(|| progress_text(state)) {
                progress.show(&text);
            }
        })?;
        progress.end();
        anyhow::Ok(ended.last)
    };

    let mut answer = match step {
        Import::Done => {
            let answer = act(&["--done"], None, None)?;
            return end(options, name, &answer);
        }
        Import::File(file) => act(&["--file"], Some(file), None)?,
        Import::GoOn => act(&["--status"], None, None)?,
    };
    if answer["state"] == "known" {
        answer = match word(&answer, "stage") {
            // Agreed to already: it goes on.
            "copying" | "partial" if search.is_none() => act(&["--continue"], None, None)?,
            "finished" if search.is_none() => return end(options, name, &answer),
            // One that is not known here says it better itself.
            _ => act(&[], None, None)?,
        };
    }
    if let (Some(folder), "plan") = (search, word(&answer, "state")) {
        answer = act(&["--search"], Some(folder), None)?;
    }
    if answer["state"] != "plan" {
        return end(options, name, &answer);
    }
    let plan = &answer["plan"];
    if !options.json {
        out::line(&plan_text(plan))?;
    }
    if plan["fits"] == false {
        out::complain(&crate::text::error("existing_no_space", ""));
        return Ok(Exit::Failed);
    }
    let question = format!("Copy the files of \"{name}\" into the project?");
    if !out::agrees(&question, options.yes)? {
        return Ok(Exit::Declined);
    }
    let choice = serde_json::to_vec(&agreed(plan))?;
    end(options, name, &act(&["--bring"], None, Some(choice))?)
}

fn end(options: &Options, name: &str, answer: &Value) -> anyhow::Result<Exit> {
    let (text, exit) = match word(answer, "state") {
        "finished" | "known" if answer["report"].is_object() => {
            report_text(&answer["report"], name, answer["stage"] == "finished")
        }
        "known" => (
            "Its files were not brought in yet.".to_owned(),
            Exit::Failed,
        ),
        _ => {
            out::complain(&why(answer));
            return Ok(Exit::Failed);
        }
    };
    if !options.json {
        out::line(&text)?;
    }
    Ok(exit)
}

fn progress_text(state: &Value) -> Option<String> {
    let bytes = |key: &str| size(state[key].as_u64().unwrap_or(0));
    Some(match word(state, "state") {
        "comparing" => format!("comparing files: {} of {}", state["done"], state["total"]),
        "copying" => format!("copying: {} of {}", bytes("done"), bytes("total")),
        "replacing" => format!(
            "pointing the clips at their copy: {} of {}",
            state["done"], state["total"]
        ),
        "saving" => "saving a version of the project".to_owned(),
        _ => return None,
    })
}

/// What Banc is sure of. A doubt is not decided here: the file stays missing.
fn agreed(plan: &Value) -> Value {
    let rushes: Vec<&str> = list(plan, "videos")
        .filter(|folder| folder["rushes"] == true)
        .map(|folder| word(folder, "folder"))
        .collect();
    let found: BTreeMap<&str, &str> = list(plan, "missing")
        .filter(|file| file["lead"] == "found")
        .map(|file| (word(file, "path"), word(file, "at")))
        .collect();
    json!({ "rushes": rushes, "found": found })
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

fn number(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or(0)
}

fn files(value: &Value, key: &str) -> String {
    let files = usize::try_from(number(value, key)).unwrap_or(usize::MAX);
    count(files, "file")
}

/// A title, then the first lines. Nothing if there are none.
fn section(lines: &mut Vec<String>, title: &str, all: &[String]) {
    if all.is_empty() {
        return;
    }
    lines.push(format!("{title} ({}):", all.len()));
    lines.extend(all.iter().take(SHOWN).map(|line| format!("  {line}")));
    if all.len() > SHOWN {
        lines.push(format!("  and {} more", all.len() - SHOWN));
    }
}

fn plan_text(plan: &Value) -> String {
    let mut lines = vec![
        format!("The project uses {}.", files(plan, "files")),
        format!(
            "To copy: {}, {}. Free on the disk of the projects: {}.",
            files(plan, "count"),
            size(number(plan, "bytes")),
            size(number(plan, "available"))
        ),
    ];
    for place in list(plan, "places") {
        let to = match word(place, "kind") {
            "rushes" => "the rushes",
            "video" => "the added videos",
            "audio" => "the sounds",
            "graphics" => "the graphics",
            _ => "the Proxy folder beside each original",
        };
        lines.push(format!("  {} to {to}", files(place, "files")));
    }
    let folder = |one: &Value| {
        let (files, bytes) = (files(one, "files"), size(number(one, "bytes")));
        format!("{}: {files}, {bytes}", word(one, "folder"))
    };
    let cards: Vec<_> = list(plan, "cards").map(folder).collect();
    section(&mut lines, "Cards, copied whole", &cards);
    let videos: Vec<_> = list(plan, "videos")
        .map(|one| {
            let to = if one["rushes"] == true {
                "the rushes"
            } else {
                "the added videos"
            };
            format!("{}, to {to}", folder(one))
        })
        .collect();
    section(&mut lines, "Folders of videos", &videos);
    let missing: Vec<_> = list(plan, "missing").map(missing_text).collect();
    section(&mut lines, "Not on this machine", &missing);
    if !missing.is_empty() {
        lines.push("  --search <dir> looks for them in a folder.".to_owned());
    }
    if plan["search_cut"] == true {
        lines.push("The folder to look in was not read whole: give a smaller one.".to_owned());
    }
    common(&mut lines, plan);
    match word(plan, "replace") {
        "off" => lines.push("Pointing clips at copies is turned off on this machine: the files will be copied and sent, and the clips stay on the first ones.".to_owned()),
        "stopped" => lines.push("Banc stopped pointing clips at copies on this machine: the files will be copied and sent. Look at the project in the Banc window.".to_owned()),
        _ => {}
    }
    lines.push("The first project and its files are only read.".to_owned());
    lines.join("\n")
}

fn missing_text(file: &Value) -> String {
    let path = word(file, "path");
    match word(file, "lead") {
        "found" => format!("{path}: found, {}", word(file, "at")),
        "doubt" => {
            let at: Vec<_> = list(file, "files").map(|one| word(one, "at")).collect();
            format!(
                "{path}: perhaps {}. Left out: the Banc window lets you choose",
                at.join(" or ")
            )
        }
        "other" => format!(
            "{path}: {} has its name but not its content",
            word(file, "at")
        ),
        _ => path.to_owned(),
    }
}

/// What the plan and the report both say.
fn common(lines: &mut Vec<String>, value: &Value) {
    let named = |key: &str, by: &str| -> Vec<String> {
        list(value, key)
            .map(|one| format!("{}: {}", word(one, by), reason(word(one, "reason"))))
            .collect()
    };
    section(lines, "Not taken", &named("left", "path"));
    section(
        lines,
        "Copied, but to point at their copy by hand in Resolve",
        &named("by_hand", "name"),
    );
    section(
        lines,
        "Compound, multicam or Fusion clips: check what they hold",
        &words(&value["made"]),
    );
    let proxies = number(value, "proxies_left");
    if proxies > 0 {
        lines.push(format!(
            "Proxies left out, because nothing proves that they match: {proxies}"
        ));
    }
    if let Some(duplicate) = value["duplicate"].as_str() {
        lines.push(format!("Someone brought it in at the same time: the project \"{duplicate}\" made here stays in the library, and is of no use."));
    }
}

fn reason(reason: &str) -> &str {
    match reason {
        "unknown_type" => "a type that Banc cannot sort",
        "not_a_file" => "not a plain file",
        "bad_name" => "a name that does not exist on every system",
        "other_project" => "a rush of another project of the team",
        "part_of_sequence" => "an image sequence that is not whole",
        "no_original" => "a proxy whose original is not taken",
        "unreadable" => "cannot be read",
        "busy" => "still being written",
        "no_space" => "not enough space",
        "disk" => "the disk of the projects refused it",
        "not_published" => "copied, not sent to the team yet",
        "file_missing" => "the file or its copy is not there any more",
        "refused" => "Resolve did not change the clip",
        "sequence" => "an image sequence",
        "attached" => "it has a synchronized sound",
        "missing" => "not on this machine",
        other => other,
    }
}

/// `closed`: the person said that what is left is fine.
fn report_text(report: &Value, name: &str, closed: bool) -> (String, Exit) {
    let clips = usize::try_from(number(report, "clips")).unwrap_or(usize::MAX);
    let mut lines = vec![format!(
        "In the project: {}. {} on these files.",
        files(report, "files"),
        count(clips, "clip")
    )];
    let waiting = number(report, "waiting");
    if waiting > 0 {
        let why = match word(report, "replace") {
            "off" => "pointing clips at copies is turned off on this machine",
            _ => "Banc stopped pointing clips at copies on this machine",
        };
        lines.push(format!(
            "Clips still on their first file: {waiting}, because {why}. See the Banc window."
        ));
    }
    let named = |key: &str| -> Vec<String> {
        list(report, key)
            .map(|one| format!("{}: {}", word(one, "path"), reason(word(one, "reason"))))
            .collect()
    };
    let (missing, again) = (named("missing"), named("again"));
    section(&mut lines, "Not on this machine", &missing);
    section(&mut lines, "To try again", &again);
    common(&mut lines, report);
    if report["version"] == false {
        lines.push("No version of the project was made: go on to make one.".to_owned());
    }
    let whole = waiting == 0 && missing.is_empty() && again.is_empty() && report["version"] == true;
    if whole || closed {
        lines.push(format!("\"{name}\" is a project of the team."));
        return (lines.join("\n"), Exit::Good);
    }
    lines.push(format!("Go on: `banc import \"{name}\"`, with --search <dir> for missing files.\nIf what is left is fine: `banc import \"{name}\" --done`."));
    (lines.join("\n"), Exit::Failed)
}

#[cfg(test)]
mod tests {
    use banc_proto::existing::{Kind, Source, Why};
    use banc_session::consolidation::Permission;
    use banc_session::existing::{
        Answer, Choice, Doubt, Leads, Missing, Named, Places, Report, Shown,
    };

    use super::*;

    fn value(answer: impl serde::Serialize) -> Value {
        serde_json::to_value(answer).unwrap()
    }

    fn missing(path: &str, lead: Leads) -> Missing {
        Missing {
            name: "x".to_owned(),
            path: path.to_owned(),
            clips: 1,
            lead,
        }
    }

    fn named(reason: &str) -> Named {
        Named {
            name: "Clip".to_owned(),
            path: "/a/one".to_owned(),
            reason: reason.to_owned(),
        }
    }

    fn source(folder: &str, rushes: bool) -> Source {
        Source {
            folder: folder.to_owned(),
            files: 2,
            bytes: 1_500,
            rushes,
        }
    }

    #[test]
    fn the_plan_says_what_is_sure_and_what_is_not() {
        let plan = value(Shown {
            project: "Film".to_owned(),
            files: 12,
            count: 30,
            bytes: 2_000_000,
            available: 9_000_000,
            fits: true,
            places: vec![Places {
                kind: Kind::Audio,
                files: 3,
                folder: Some("02_AUDIO"),
            }],
            cards: vec![source("/card", true)],
            videos: vec![source("/rushes", true), source("/stock", false)],
            missing: vec![
                missing(
                    "/gone/a.mov",
                    Leads::Found {
                        at: "/found/a.mov".to_owned(),
                        bytes: 3,
                    },
                ),
                missing(
                    "/gone/b.mov",
                    Leads::Doubt {
                        files: vec![Doubt {
                            at: "/found/b.mov".to_owned(),
                            bytes: 3,
                        }],
                    },
                ),
                missing(
                    "/gone/c.mov",
                    Leads::Other {
                        at: "/found/c.mov".to_owned(),
                    },
                ),
                missing("/gone/d.mov", Leads::None),
            ],
            left: vec![named("bad_name")],
            by_hand: vec![named("sequence")],
            made: vec!["Compound 1".to_owned()],
            proxies_left: 4,
            replace: Permission::Off,
            ..Shown::default()
        });
        let text = plan_text(&plan);
        for part in [
            "uses 12 files",
            "30 files, 2.0 MB",
            "3 files to the sounds",
            "/card: 2 files, 1.5 KB",
            "/rushes: 2 files, 1.5 KB, to the rushes",
            "/stock: 2 files, 1.5 KB, to the added videos",
            "/gone/a.mov: found, /found/a.mov",
            "perhaps /found/b.mov",
            "not its content",
            "/gone/d.mov",
            "every system",
            "Clip: an image sequence",
            "Compound 1",
            "match: 4",
            "turned off",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let choice: Choice = serde_json::from_value(agreed(&plan)).unwrap();
        assert_eq!(choice.rushes, Some(["/rushes".to_owned()].into()));
        // The doubt stays one.
        let found = [("/gone/a.mov".to_owned(), "/found/a.mov".to_owned())];
        assert_eq!(choice.found, found.into());
    }

    #[test]
    fn only_a_whole_end_is_good() {
        let whole = Report {
            files: 3,
            clips: 5,
            version: true,
            ..Report::default()
        };
        let exit = |report: &Report, closed| report_text(&value(report), "Film", closed);
        assert_eq!(exit(&whole, false).1, Exit::Good);
        for left in [
            Report {
                missing: vec![named("missing")],
                ..whole.clone()
            },
            Report {
                again: vec![named("busy")],
                ..whole.clone()
            },
            Report {
                waiting: 2,
                replace: Permission::Stopped,
                ..whole.clone()
            },
            Report {
                version: false,
                ..whole.clone()
            },
        ] {
            let (text, code) = exit(&left, false);
            assert_eq!(code, Exit::Failed, "{text}");
            assert!(text.contains("--done"));
            assert_eq!(exit(&left, true).1, Exit::Good);
        }
        // Nothing readable is never a good end.
        assert_eq!(report_text(&json!({}), "Film", false).1, Exit::Failed);
    }

    #[test]
    fn every_reason_has_its_words() {
        use Why::*;
        for why in [
            UnknownType,
            NotAFile,
            BadName,
            OtherProject,
            PartOfSequence,
            NoOriginal,
            Unreadable,
            Busy,
            NoSpace,
            Disk,
            NotPublished,
        ] {
            let code = value(why);
            let code = code.as_str().unwrap();
            assert_ne!(reason(code), code);
        }
        for code in ["file_missing", "refused", "sequence", "attached", "missing"] {
            assert_ne!(reason(code), code);
        }
        let copying = value(Answer::Replacing { done: 1, total: 4 });
        assert!(progress_text(&copying).unwrap().ends_with("1 of 4"));
        assert!(progress_text(&value(Answer::Saving)).is_some());
    }
}
