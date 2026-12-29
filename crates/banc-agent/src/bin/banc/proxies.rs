//! The clips made from the proxies of a camera, whose originals come later.
//! Banc gives them by itself: this says what is left, and why.

use banc_proto::project::Project;
use serde_json::Value;

use crate::args::Options;
use crate::child::part;
use crate::out::{self, count, Exit};
use crate::project::{agent, finish};
use crate::resolve::{session, why, words};

/// `None` when every clip has its original, or from an older server.
pub fn left(clips: u64) -> Option<String> {
    match clips {
        0 => None,
        1 => Some("1 clip still on its proxy".to_owned()),
        _ => Some(format!("{clips} clips still on their proxies")),
    }
}

pub fn run(options: &Options, name: &str, link: bool) -> anyhow::Result<Exit> {
    if link {
        let question = "The picture or the sound of your timelines may change a little where an \
                        original does not have the framing of its proxy. Go on?";
        if !out::agrees(question, options.yes)? {
            return Ok(Exit::Declined);
        }
    }
    let call = session(options, &["rushes"])
        .flag(link, "--link")
        .volume(options)
        .args(&["--", name]);
    let answer = call.run(options, &mut |_| {})?.last;
    if answer["state"] != "known" {
        out::complain(&why(&answer));
        return Ok(Exit::Failed);
    }
    let links = &answer["import"]["links"];
    if !options.json {
        // Without the server, the rest is still true.
        let list = finish(options, agent(options, &["project", "list"]))?;
        let projects: Vec<Project> = list
            .and_then(|list| part(&list, "projects").ok())
            .unwrap_or_default();
        let clips = projects.iter().find(|one| one.name == name);
        out::line(&text(clips.map(|one| one.on_proxies), links))?;
    }
    Ok(Exit::good_if(links["stopped"] != true))
}

fn text(clips: Option<u64>, links: &Value) -> String {
    let mut lines = Vec::new();
    match clips.map(left) {
        Some(Some(left)) => lines.push(format!(
            "{left}. Banc gives the originals once a machine that has them opens the project in Resolve."
        )),
        Some(None) => lines.push("No clip waits for its original.".to_owned()),
        None => {}
    }
    let linked = links["linked"].as_u64().unwrap_or(0);
    if linked > 0 {
        let linked = usize::try_from(linked).unwrap_or(usize::MAX);
        lines.push(format!(
            "Linked here the last time: {}.",
            count(linked, "original")
        ));
    }
    for (reason, names) in links["kept"].as_object().into_iter().flatten() {
        let what = match reason.as_str() {
            "doubt" => "Another framing or sound than the proxy, --link agrees to it",
            "different" => "Not the length, frame rate or start of the proxy",
            "attached" => "The clip has a proxy or a sound set by hand, link it in Resolve",
            "unreadable" => "Resolve does not read the original here",
            "refused" => "Refused by Resolve",
            other => other,
        };
        lines.push(format!("{what}: {}", names_of(names)));
    }
    if links["graded"]["count"].as_u64().unwrap_or(0) > 0 {
        lines.push(format!(
            "Graded on the proxy, check the colors: {}",
            names_of(&links["graded"])
        ));
    }
    if links["stopped"] == true {
        lines.push(
            "A timeline was not as before once a clip had its original, so Banc stopped. \
             Check your timelines, then go on with --link."
                .to_owned(),
        );
    }
    lines.join("\n")
}

/// The first ones, and how many there are if some are not named.
fn names_of(listing: &Value) -> String {
    let names = words(&listing["names"]);
    let all = listing["count"].as_u64().unwrap_or(0);
    let more = all.saturating_sub(names.len() as u64);
    let names = names.join(", ");
    if more > 0 {
        format!("{names} and {more} more")
    } else {
        names
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_is_left_and_why() {
        let quiet = json!({ "linked": 0, "kept": {}, "graded": { "count": 0, "names": [] },
            "stopped": false });
        assert_eq!(text(Some(0), &quiet), "No clip waits for its original.");
        assert!(text(Some(1), &quiet).starts_with("1 clip still on its proxy."));
        // An older helper wrote nothing.
        assert_eq!(text(None, &Value::Null), "");
        let links = json!({ "linked": 2, "stopped": true,
            "kept": { "doubt": { "count": 3, "names": ["a.braw"] } },
            "graded": { "count": 1, "names": ["b.braw"] } });
        let text = text(Some(3), &links);
        assert!(text.contains("the last time: 2 originals."), "{text}");
        assert!(
            text.contains("--link agrees to it: a.braw and 2 more"),
            "{text}"
        );
        assert!(text.contains("check the colors: b.braw"), "{text}");
        assert!(text.contains("go on with --link"), "{text}");
    }
}
