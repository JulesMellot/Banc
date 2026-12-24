//! What is written to each service.
//!
//! The names inside come from people. In a channel they must stay text: no
//! `@everyone`, no link, no markup. Each service gets its own escaping, and
//! is told not to look for mentions either.

use std::collections::HashMap;

use banc_proto::news::{count, Event};
use serde_json::{json, Value};

use super::Service;

/// The words of the interface: one place for all French text.
static FR: &str = include_str!("../../../../ui/src/lib/i18n/fr.json");

/// In bytes once escaped. Discord stops at 2,000 characters, ntfy at 4,096
/// bytes.
const MAX_TEXT: usize = 1800;
const TITLE: &str = "Banc";

struct Words(HashMap<String, String>);

impl Words {
    /// Only at the time of a message: nothing of it stays in memory.
    fn load() -> Self {
        Self(serde_json::from_str(FR).unwrap_or_default())
    }

    fn get(&self, key: &str) -> String {
        self.0.get(key).cloned().unwrap_or_else(|| key.to_owned())
    }
}

/// One message for all these events, ready for this service. `None` if this
/// version knows none of them.
pub(super) fn text(service: Service, events: &[Event], names: bool) -> Option<String> {
    let words = Words::load();
    let words = |key: &str| words.get(key);
    if !names {
        let counted = count(events, &words);
        return (!counted.is_empty()).then(|| escape(service, &format!("{TITLE} : {counted}")));
    }
    let lines: Vec<String> = events
        .iter()
        .filter_map(|event| event.describe(&words))
        .map(|notice| escape(service, &format!("{} : {}", notice.title, notice.text)))
        .collect();
    let more = |left: usize| {
        let more = words("notice.more").replace("{count}", &left.to_string());
        escape(service, &more)
    };
    let mut message = String::new();
    for (number, line) in lines.iter().enumerate() {
        // Room for the last line, whatever it counts.
        if message.len() + line.len() > MAX_TEXT && number > 0 {
            message.push('\n');
            message.push_str(&more(lines.len() - number));
            break;
        }
        if number > 0 {
            message.push('\n');
        }
        message.push_str(line);
    }
    (!message.is_empty()).then_some(message)
}

/// For the button of the web admin.
pub(super) fn test(service: Service) -> String {
    escape(service, &Words::load().get("notice.test"))
}

fn escape(service: Service, text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match (service, c) {
            // Also in the middle of `https://`, so that nothing is a link.
            (Service::Discord, c) if c.is_ascii_punctuation() && !matches!(c, '.' | ',' | '\'') => {
                escaped.push('\\');
                escaped.push(c);
            }
            (Service::Slack, '&') => escaped.push_str("&amp;"),
            (Service::Slack, '<') => escaped.push_str("&lt;"),
            (Service::Slack, '>') => escaped.push_str("&gt;"),
            (_, c) => escaped.push(c),
        }
    }
    escaped
}

/// The body of the request: JSON, or the text itself.
pub(super) enum Body {
    Json(Value),
    Text(String),
}

pub(super) fn body(service: Service, text: &str) -> Body {
    match service {
        Service::Discord => Body::Json(json!({
            "content": text,
            "allowed_mentions": { "parse": [] },
            // No preview of links.
            "flags": 4,
        })),
        Service::Slack => Body::Json(json!({
            "text": text,
            "mrkdwn": false,
            "link_names": false,
            "parse": "none",
            "unfurl_links": false,
            "unfurl_media": false,
        })),
        Service::Ntfy => Body::Text(text.to_owned()),
    }
}

/// For ntfy, in a header: never a name.
pub(super) fn title() -> &'static str {
    TITLE
}

#[cfg(test)]
mod tests {
    use banc_proto::news::KEYS;

    use super::*;

    fn done(timeline: &str) -> Event {
        Event::RenderDone {
            project: "Film".to_owned(),
            timeline: timeline.to_owned(),
        }
    }

    #[test]
    fn every_key_exists() {
        let words = Words::load();
        for key in KEYS.iter().chain(&["notice.more", "notice.test"]) {
            assert_ne!(&words.get(key), key, "{key} missing from fr.json");
        }
    }

    #[test]
    fn a_name_calls_nobody_and_marks_nothing() {
        let nasty = done("@everyone <!channel> <https://x.example|here> **a** `b`\n# title");
        let discord = text(Service::Discord, std::slice::from_ref(&nasty), true).unwrap();
        for raw in ["@everyone", "<!", "https://", "**", "`b", "\n"] {
            let raw_inside = discord
                .match_indices(raw)
                .any(|(at, _)| !discord[..at].ends_with('\\') || raw == "\n");
            assert!(!raw_inside, "{raw} in {discord}");
        }
        let Body::Json(body) = body(Service::Discord, &discord) else {
            panic!("JSON expected");
        };
        assert_eq!(body["allowed_mentions"], json!({ "parse": [] }));

        let slack = text(Service::Slack, &[nasty], true).unwrap();
        assert!(!slack.contains(['<', '>', '\n']), "{slack}");
        assert!(slack.contains("&lt;!channel&gt;"), "{slack}");
    }

    #[test]
    fn a_message_stays_short() {
        let many: Vec<_> = (0..100)
            .map(|n| done(&format!("{n}{}", "*".repeat(300))))
            .collect();
        for service in [Service::Discord, Service::Slack, Service::Ntfy] {
            let text = text(service, &many, true).unwrap();
            assert!(text.len() < 2000, "{}", text.len());
            let last = text.lines().last().unwrap();
            let shown = text.lines().count() - 1;
            assert!(last.contains(&(100 - shown).to_string()), "{last}");
        }
    }

    #[test]
    fn without_the_names_only_numbers_leave() {
        let events = [
            done("Secret cut"),
            done("Other"),
            Event::Conflict {
                project: "Film".to_owned(),
                path: "Graphics/logo.png".to_owned(),
                user: "Léa".to_owned(),
                other: "Paul".to_owned(),
            },
        ];
        let text = text(Service::Ntfy, &events, false).unwrap();
        assert_eq!(text, "Banc : 2 rendus terminés, 1 fichier en deux versions");
        assert_eq!(super::text(Service::Ntfy, &[Event::Unknown], false), None);
        assert_eq!(super::text(Service::Ntfy, &[Event::Unknown], true), None);
    }
}
