//! What needs DaVinci Resolve, through `banc-session`.

use std::path::PathBuf;

use banc_platform::paths::{self, Scope};
use banc_proto::project::Version;
use serde_json::Value;

use crate::args::{Freed, Options, Step};
use crate::child::{part, Call, Program};
use crate::out::{self, count, Exit};
use crate::text;

pub(crate) fn session(options: &Options, args: &[&str]) -> Call {
    Call::new(Program::Session, options).args(args)
}

pub(crate) fn words(value: &Value) -> Vec<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(|word| word.as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn word<'a>(answer: &'a Value, key: &str) -> &'a str {
    answer[key].as_str().unwrap_or_default()
}

pub(crate) fn why(answer: &Value) -> String {
    text::blocked(word(answer, "reason"), &words(&answer["detail"]))
}

/// `banc-session` ends well once it said why nothing opened: the exit code
/// comes from its last state.
pub fn open(options: &Options, name: &str, close: bool, freed: Freed) -> anyhow::Result<Exit> {
    let call = session(options, &["open"])
        .flag(close, "--close-project")
        .flag(freed == Freed::Fetch, "--fetch-freed")
        .flag(freed == Freed::Leave, "--leave-freed")
        .volume(options)
        .args(&["--", name]);
    let mut progress = out::Progress::new();
    let ended = call.run(options, &mut |state| {
        if let Some(text) = opening_text(state) {
            progress.show(&text);
        }
    })?;
    progress.end();
    let state = &ended.last;
    if state["state"] == "opened" {
        if !options.json {
            out::line(&opened_text(state))?;
        }
        return Ok(Exit::Good);
    }
    out::complain(&why(state));
    Ok(Exit::Failed)
}

pub(crate) fn opening_text(state: &Value) -> Option<String> {
    Some(match word(state, "state") {
        "synchronizing" => format!("synchronizing: {} of {}", state["done"], state["total"]),
        "starting_resolve" => "starting DaVinci Resolve".to_owned(),
        "connecting" => "opening the library of the team".to_owned(),
        "waiting" => format!("{} is creating the project", word(state, "by")),
        "opening" => "opening the project".to_owned(),
        _ => return None,
    })
}

fn opened_text(state: &Value) -> String {
    let name = word(state, "name");
    let mut lines = vec![if state["created"] == true {
        format!("\"{name}\" is created and open in Resolve.")
    } else {
        format!("\"{name}\" is open in Resolve.")
    }];
    let refused = words(&state["refused"]);
    if !refused.is_empty() {
        lines.push(format!(
            "Resolve refused some settings: {}",
            refused.join(", ")
        ));
    }
    if state["unchecked"] == true {
        lines.push("The settings of the project could not be checked.".to_owned());
    }
    if let Some(duplicate) = state["duplicate"].as_str() {
        lines.push(format!("Someone created it at the same time: the project \"{duplicate}\" made here stays in the library, and is of no use."));
    }
    let kept = words(&state["kept"]);
    if !kept.is_empty() {
        lines.push(format!(
            "Folders left as another system set them: {}",
            kept.join(", ")
        ));
    }
    if let Some(number) = state["restored"].as_u64() {
        lines.push(format!("It was made again from its version {number}."));
    }
    lines.join("\n")
}

/// Puts what was copied into a project in the bins of Resolve.
pub fn import(options: &Options, name: &str) -> anyhow::Result<Exit> {
    let call = session(options, &["rushes", "--import"])
        .volume(options)
        .args(&["--", name]);
    let answer = call.run(options, &mut |_| {})?.last;
    if answer["state"] != "known" {
        out::complain(&format!("Resolve did not get the files. {}", why(&answer)));
        return Ok(Exit::Failed);
    }
    let import = &answer["import"];
    if !options.json {
        out::line(&import_text(import))?;
    }
    let is_whole = import["end"]["how"] == "done" && number(&import["refused"]["count"]) == 0;
    Ok(Exit::good_if(is_whole))
}

fn number(value: &Value) -> usize {
    let number = value.as_u64().unwrap_or(0);
    usize::try_from(number).unwrap_or(usize::MAX)
}

fn import_text(import: &Value) -> String {
    let mut lines = vec![format!(
        "In Resolve: {} added, {} there already.",
        count(number(&import["imported"]), "clip"),
        number(&import["already"])
    )];
    let refused = words(&import["refused"]["names"]);
    if !refused.is_empty() {
        lines.push(format!("Refused by Resolve: {}", refused.join(", ")));
    }
    match import["end"]["how"].as_str() {
        Some("waiting") => lines.push(format!("Not finished. {}", why(&import["end"]))),
        Some("stopped") => lines.push("Stopped by a person before the end.".to_owned()),
        _ => {}
    }
    lines.join("\n")
}

pub fn versions(options: &Options, name: &str, step: &Step) -> anyhow::Result<Exit> {
    let mut call = session(options, &["versions"]).volume(options);
    match step {
        Step::List => {}
        Step::Publish { comment } => {
            call = call.arg("--publish");
            if let Some(comment) = comment {
                call = call.arg("--comment").arg(comment);
            }
        }
        Step::Restore { number } => call = call.arg("--restore").arg(number.to_string()),
    }
    let answer = call.args(&["--", name]).run(options, &mut |_| {})?.last;
    match versions_text(&answer)? {
        Ok(text) => {
            if !options.json {
                out::line(&text)?;
            }
            Ok(Exit::Good)
        }
        Err(why) => {
            out::complain(&why);
            Ok(Exit::Failed)
        }
    }
}

fn versions_text(answer: &Value) -> anyhow::Result<Result<String, String>> {
    let number = &answer["number"];
    Ok(Ok(match word(answer, "state") {
        "listed" => {
            let versions: Vec<Version> = part(answer, "versions")?;
            let mut lines = Vec::new();
            if versions.is_empty() {
                lines.push("This project has no version yet.".to_owned());
            } else {
                let mut rows = vec![["NUMBER", "DATE", "BY", "MACHINE", "COMMENT"]
                    .map(str::to_owned)
                    .to_vec()];
                rows.extend(versions.iter().map(|version| {
                    vec![
                        version.number.to_string(),
                        out::date(version.published_at),
                        version.user.clone(),
                        version.machine.clone(),
                        version.comment.clone(),
                    ]
                }));
                lines.push(out::table(&rows));
            }
            if answer["more"] == true {
                lines.push("There are older ones: the Banc window shows them.".to_owned());
            }
            if let Some(waiting) = answer["waiting"].as_u64().filter(|waiting| *waiting > 0) {
                let waiting = usize::try_from(waiting).unwrap_or(usize::MAX);
                lines.push(format!("Not sent yet: {}.", count(waiting, "version")));
            }
            if answer["due"] == true {
                lines.push("Opened here since its last version.".to_owned());
            }
            lines.join("\n")
        }
        "published" => format!("Version {number} is published."),
        "unchanged" => format!("Nothing changed since version {number}."),
        "waiting" => {
            let why = text::error(word(answer, "reason"), "");
            format!("The version is made, and will be sent later: {why}")
        }
        "restored" => format!(
            "The version is back in the library as \"{}\". The current project did not change.",
            word(answer, "name")
        ),
        _ => return Ok(Err(why(answer))),
    }))
}

/// The last report made here, for `banc report`.
pub fn last_check() -> anyhow::Result<PathBuf> {
    Ok(paths::state_dir(Scope::User)?.join("bridge-check.json"))
}

pub fn bridge_check(options: &Options) -> anyhow::Result<Exit> {
    let question = "This saves and closes the project open in Resolve, works in a temporary one \
                    for up to eight minutes, then opens the first one again. Do not use Resolve \
                    meanwhile. Go on?";
    if !out::agrees(question, options.yes)? {
        return Ok(Exit::Declined);
    }
    let (text, _) = session(options, &["bridge-check"]).output()?;
    let report: Value = serde_json::from_str(&text)
        .map_err(|_| anyhow::anyhow!("banc-session gave no readable report"))?;
    // Only a convenience for `banc report`.
    if let Ok(file) = last_check() {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, &text);
    }
    let (summary, exit) = check_text(&report);
    out::line(if options.json {
        text.trim_end()
    } else {
        &summary
    })?;
    Ok(exit)
}

fn check_text(report: &Value) -> (String, Exit) {
    if let Some(code) = report["error"].as_str() {
        let why = match code {
            "resolve_closed" => "DaVinci Resolve is not open.".to_owned(),
            "scripting_disabled" | "python_missing" => text::blocked(code, &[]),
            _ => word(report, "message").to_owned(),
        };
        return (format!("Nothing was tried: {why}"), Exit::Failed);
    }
    let checks = report["checks"].as_array().cloned().unwrap_or_default();
    let mut rows = Vec::new();
    let mut good = !checks.is_empty();
    for check in &checks {
        let (label, facts) = match word(check, "status") {
            "works" => ("ok", ""),
            "not_tried" => ("skip", word(&check["facts"], "reason")),
            "differs" => ("FAIL", "Resolve does not do what Banc expects"),
            _ => ("FAIL", "it stopped on an error"),
        };
        good &= label != "FAIL";
        rows.push(vec![
            label.to_owned(),
            word(check, "name").to_owned(),
            facts.to_owned(),
        ]);
    }
    let cleanup = &report["cleanup"];
    let mut lines = vec![out::table(&rows)];
    if cleanup["dialog_waits"] == true {
        lines.push(
            "Resolve seems to wait for an answer to a message: look at it and answer, then run \
             this again. Nothing was put back."
                .to_owned(),
        );
        good = false;
    }
    if cleanup["previous_project_reopened"] == false {
        lines.push("The project that was open could not be opened again: it was saved.".to_owned());
        good = false;
    }
    let left = words(&cleanup["leftover_projects"]);
    if !left.is_empty() {
        lines.push(format!("To delete by hand in Resolve: {}", left.join(", ")));
        good = false;
    }
    lines.push("--json gives every fact, for docs/resolve-behavior.md.".to_owned());
    (lines.join("\n"), Exit::good_if(good))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_resolve_got() {
        let import = json!({
            "imported": 1, "already": 2,
            "end": { "how": "waiting", "reason": "bins_held", "detail": ["Audio / Voix"] },
            "refused": { "count": 1, "names": ["audio/a.xyz"] }
        });
        assert_eq!(
            import_text(&import),
            "In Resolve: 1 clip added, 2 there already.\nRefused by Resolve: audio/a.xyz\n\
             Not finished. Someone else holds these bins: Audio / Voix. Banc tries again while the project is open."
        );
    }

    #[test]
    fn an_opening() {
        let opened = json!({ "state": "opened", "name": "Film", "created": true, "refused": ["fps"],
            "unchecked": false, "duplicate": null, "kept": [], "restored": null });
        assert_eq!(
            opened_text(&opened),
            "\"Film\" is created and open in Resolve.\nResolve refused some settings: fps"
        );
        let blocked =
            json!({ "state": "blocked", "reason": "error", "detail": ["project_unknown"] });
        assert!(why(&blocked).contains("banc projects"));
        assert_eq!(opening_text(&blocked), None);
        let state = json!({ "state": "synchronizing", "done": 1, "total": 3 });
        assert_eq!(opening_text(&state).unwrap(), "synchronizing: 1 of 3");
    }

    /// The answers of `banc_session::versions`, as it writes them.
    #[test]
    fn every_answer_about_versions_is_read() {
        use banc_session::versions::Answer;
        let text = |answer: &Answer| versions_text(&serde_json::to_value(answer).unwrap()).unwrap();
        let version = Version {
            number: 3,
            hash: banc_proto::hash::Hash::of(b"a"),
            size: 1,
            user: "Lea".to_owned(),
            machine: "MAC".to_owned(),
            published_at: 1_800_000_000,
            comment: "rough cut".to_owned(),
            base: None,
        };
        let listed = Answer::Listed {
            versions: vec![version],
            more: true,
            waiting: 1,
            due: true,
        };
        let shown = text(&listed).unwrap();
        for part in [
            "3       2027-01-15 08:00 UTC  Lea  MAC      rough cut",
            "older ones",
            "Not sent yet: 1 version.",
            "Opened here",
        ] {
            assert!(shown.contains(part), "{part}: {shown}");
        }
        assert!(text(&Answer::Published { number: 4 })
            .unwrap()
            .contains("Version 4"));
        assert!(text(&Answer::Unchanged { number: 4 })
            .unwrap()
            .contains("since version 4"));
        let waiting = Answer::Waiting {
            reason: "server_unreachable".to_owned(),
        };
        assert!(text(&waiting).unwrap().contains("sent later"));
        let restored = Answer::Restored {
            name: "Film (version 3)".to_owned(),
        };
        assert!(text(&restored).unwrap().contains("Film (version 3)"));
        let blocked = Answer::Blocked {
            reason: "never_opened",
            detail: Vec::new(),
        };
        assert!(text(&blocked).unwrap_err().contains("banc open"));
        assert!(
            versions_text(&Value::Null).unwrap().is_err(),
            "never good by default"
        );
    }

    #[test]
    fn a_check_of_the_bridge() {
        let check =
            |status: &str| json!({ "name": "one", "status": status, "facts": { "reason": "why" } });
        let report = |status| {
            json!({ "checks": [check("works"), check(status)],
            "cleanup": { "previous_project_reopened": null, "leftover_projects": [] } })
        };
        assert_eq!(check_text(&report("works")).1, Exit::Good);
        let (text, exit) = check_text(&report("not_tried"));
        assert_eq!(exit, Exit::Good);
        assert!(text.contains("skip  one  why"), "{text}");
        for status in ["differs", "failed", "invented"] {
            assert_eq!(check_text(&report(status)).1, Exit::Failed);
        }
        let (text, exit) = check_text(&json!({ "error": "resolve_closed", "message": "x" }));
        assert_eq!(exit, Exit::Failed);
        assert!(text.starts_with("Nothing was tried"));
        assert_eq!(check_text(&json!({})).1, Exit::Failed);
        let mut left = report("works");
        left["cleanup"]["leftover_projects"] = json!(["Banc bridge-check 1"]);
        assert_eq!(check_text(&left).1, Exit::Failed);
        let mut dialog = report("works");
        dialog["cleanup"]["dialog_waits"] = json!(true);
        let (text, exit) = check_text(&dialog);
        assert_eq!(exit, Exit::Failed);
        assert!(text.contains("answer to a message"), "{text}");
    }
}
