//! `banc review`: the comments of an export in the timeline open in Resolve,
//! through `banc-session review`.

use serde_json::Value;

use crate::args::{Options, Review};
use crate::out::{self, count, Exit};
use crate::resolve::{session, why, word, words};
use crate::text;

fn number(value: &Value) -> usize {
    let number = value.as_u64().unwrap_or(0);
    usize::try_from(number).unwrap_or(usize::MAX)
}

pub fn run(
    options: &Options,
    name: &str,
    what: Review,
    export: Option<i64>,
    start: Option<&str>,
) -> anyhow::Result<Exit> {
    // The answer of `banc-session`, `None` once it said why there is none.
    let ask = |step: &str, timeline: Option<&str>, export: Option<i64>| {
        let mut call = session(options, &["review"])
            .flag(!step.is_empty(), step)
            .volume(options);
        if let Some(timeline) = timeline {
            call = call.arg("--timeline").arg(timeline);
        }
        if let Some(export) = export {
            call = call.arg("--export").arg(export.to_string());
        }
        if let Some(start) = start {
            call = call.arg("--start").arg(start);
        }
        let answer = call.args(&["--", name]).run(options, &mut |_| {})?.last;
        let is_known = matches!(word(&answer, "state"), "found" | "added" | "removed");
        if !is_known {
            out::complain(&why(&answer));
        }
        anyhow::Ok(is_known.then_some(answer))
    };
    let Some(found) = ask("", None, export)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        out::line(&found_text(&found))?;
    }
    let (question, step) = match what {
        Review::Show => return Ok(Exit::Good),
        Review::Add => {
            let refused = found["refused"].as_str();
            let refused = refused.or(found["chosen"].is_null().then_some("no_export"));
            if let Some(refused) = refused {
                out::complain(&text::blocked(refused, &[]));
                return Ok(Exit::Failed);
            }
            if left_to_add(&found["counts"]) == 0 {
                return Ok(Exit::Good);
            }
            ("Add them to this timeline?", "--add")
        }
        Review::Remove => {
            if number(&found["markers"]) + number(&found["pictures"]) == 0 {
                return Ok(Exit::Good);
            }
            ("Take away what Banc added to this timeline?", "--remove")
        }
    };
    if !out::agrees(question, options.yes)? {
        return Ok(Exit::Declined);
    }
    // What was shown, whatever is open or came since.
    let shown = found["chosen"].as_i64().filter(|_| what == Review::Add);
    let Some(done) = ask(step, found["timeline_id"].as_str(), shown)? else {
        return Ok(Exit::Failed);
    };
    if !options.json {
        out::line(&done_text(&done))?;
    }
    Ok(Exit::good_if(number(&done["left"]) == 0))
}

fn left_to_add(counts: &Value) -> usize {
    let all = number(&counts["comments"]).saturating_sub(number(&counts["comments_there"]));
    let drawings = if counts["other_shape"] == true {
        0
    } else {
        number(&counts["drawings"]).saturating_sub(number(&counts["drawings_there"]))
    };
    all + drawings + number(&counts["updates"])
}

fn found_text(found: &Value) -> String {
    let mut lines = vec![format!("Timeline \"{}\"", word(found, "timeline"))];
    let there = number(&found["markers"]) + number(&found["pictures"]);
    if there > 0 {
        lines.push(format!(
            "Added by Banc before: {}, {}.",
            count(number(&found["markers"]), "comment"),
            count(number(&found["pictures"]), "drawing")
        ));
    }
    let exports = found["exports"].as_array().cloned().unwrap_or_default();
    if exports.is_empty() {
        lines.push("Nobody commented on an export of this project yet.".to_owned());
        return lines.join("\n");
    }
    let mut rows = vec![[
        "", "EXPORT", "DATE", "FILE", "TIMELINE", "COMMENTS", "DRAWINGS",
    ]
    .map(str::to_owned)
    .to_vec()];
    rows.extend(exports.iter().map(|export| {
        let chosen = export["id"] == found["chosen"];
        vec![
            if chosen { "->" } else { "" }.to_owned(),
            export["id"].to_string(),
            out::date(export["at"].as_i64().unwrap_or_default()),
            word(export, "file").to_owned(),
            word(export, "timeline").to_owned(),
            export["comments"].to_string(),
            export["drawings"].to_string(),
        ]
    }));
    lines.push(out::table(&rows));
    if found["chosen"].is_null() {
        lines.push(text::blocked("no_export", &[]));
        return lines.join("\n");
    }
    for doubt in words(&found["doubts"]) {
        lines.push(
            match doubt.as_str() {
                "name" => "Careful: this export is not of this timeline, or nobody knows.",
                "length" => "Careful: the export and the timeline do not have the same length.",
                _ => "Careful: the project changed since this export. Comments may be beside what they are about.",
            }
            .to_owned(),
        );
    }
    if let Some(refused) = found["refused"].as_str() {
        lines.push(text::blocked(refused, &[]));
        return lines.join("\n");
    }
    let counts = &found["counts"];
    lines.push(format!(
        "{} ({} there already), {} ({} there already)",
        count(number(&counts["comments"]), "comment"),
        number(&counts["comments_there"]),
        count(number(&counts["drawings"]), "drawing"),
        number(&counts["drawings_there"]),
    ));
    let updates = number(&counts["updates"]);
    if updates > 0 {
        lines.push(format!(
            "To bring up to date: {}.",
            count(updates, "comment")
        ));
    }
    let outside = number(&counts["outside"]);
    if outside > 0 {
        lines.push(format!(
            "Outside the timeline: {}.",
            count(outside, "comment")
        ));
    }
    if counts["other_shape"] == true && number(&counts["drawings"]) > 0 {
        lines.push("The export does not have the shape of this timeline: the drawings stay on its page, and the comments give the address.".to_owned());
    }
    lines.join("\n")
}

fn done_text(done: &Value) -> String {
    if done["state"] == "removed" {
        let mut lines = vec!["What Banc added is out of the timeline.".to_owned()];
        let (kept, left) = (number(&done["kept"]), number(&done["left"]));
        if kept > 0 {
            lines.push(format!(
                "Kept, because someone changed it: {}.",
                count(kept, "track or drawing")
            ));
        }
        if left > 0 {
            lines.push(format!("Resolve did not take away: {left}."));
        }
        return lines.join("\n");
    }
    let mut lines = vec![format!(
        "In the timeline: {}, {}.",
        count(number(&done["comments"]), "comment"),
        count(number(&done["drawings"]), "drawing")
    )];
    let by_address = number(&done["by_address"]);
    if by_address > 0 {
        lines.push(format!(
            "Not in the timeline: {}. The comment gives the address where to see it.",
            count(by_address, "drawing")
        ));
    }
    let left = number(&done["left"]);
    if left > 0 {
        lines.push(format!("Resolve did not take: {}.", count(left, "comment")));
    }
    if number(&done["drawings"]) > 0 {
        lines.push("The drawings would be in a render of yours: turn off the track \"Banc review\" before it.".to_owned());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use banc_session::review::{Answer, Counts, Doubt, Export, Found, Refusal};

    use super::*;

    fn found() -> Found {
        Found {
            timeline: "Cut".to_owned(),
            timeline_id: "t1".to_owned(),
            markers: 1,
            pictures: 0,
            drawings_on: false,
            exports: vec![Export {
                id: 3,
                title: "Film".to_owned(),
                number: 1,
                file: "film.mp4".to_owned(),
                timeline: Some("Cut".to_owned()),
                at: 1_800_000_000,
                comments: 4,
                drawings: 2,
                version: None,
            }],
            chosen: Some(3),
            doubts: vec![Doubt::Project],
            refused: None,
            counts: Some(Counts {
                comments: 3,
                comments_there: 1,
                drawings: 2,
                updates: 1,
                outside: 1,
                ..Counts::default()
            }),
        }
    }

    fn json(answer: Answer) -> Value {
        serde_json::to_value(answer).unwrap()
    }

    #[test]
    fn what_would_be_added() {
        let answer = json(Answer::Found(Box::new(found())));
        let text = found_text(&answer);
        for part in [
            "Timeline \"Cut\"",
            "Added by Banc before: 1 comment, 0 drawings.",
            "->  3       2027-01-15 08:00 UTC  film.mp4",
            "Careful: the project changed",
            "3 comments (1 there already), 2 drawings (0 there already)",
            "To bring up to date: 1 comment.",
            "Outside the timeline: 1 comment.",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert_eq!(left_to_add(&answer["counts"]), 5);
        let mut refused = found();
        refused.refused = Some(Refusal::StartNeeded);
        refused.counts = None;
        let text = found_text(&json(Answer::Found(Box::new(refused))));
        assert!(text.contains("--start timeline"), "{text}");
        let mut unknown = found();
        unknown.chosen = None;
        let text = found_text(&json(Answer::Found(Box::new(unknown))));
        assert!(text.contains("--export"), "{text}");
    }

    #[test]
    fn how_it_ended() {
        let added = Answer::Added {
            timeline: "Cut".to_owned(),
            comments: 3,
            drawings: 1,
            by_address: 1,
            left: 1,
            outside: 0,
        };
        let text = done_text(&json(added));
        for part in [
            "In the timeline: 3 comments, 1 drawing.",
            "gives the address",
            "did not take: 1 comment.",
            "turn off the track",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let removed = Answer::Removed {
            timeline: "Cut".to_owned(),
            kept: 1,
            left: 0,
        };
        let text = done_text(&json(removed));
        assert!(
            text.contains("Kept, because someone changed it: 1"),
            "{text}"
        );
    }
}
