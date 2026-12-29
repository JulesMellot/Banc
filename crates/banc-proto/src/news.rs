//! What people are told without looking: a render that ended, a file that two
//! people changed, a card that can be formatted, an export that was commented on.
//!
//! The server keeps the news of each workstation, which asks for them after
//! the last one it saw. The same events go to the webhook of the team, if it
//! has one. The words come from `fr.json`, through a function of the caller:
//! the names inside the events come from people, and are only ever text.

use serde::{Deserialize, Serialize};

use crate::control::MAX_FRAME;
use crate::render::Failure;

/// Most news in one reply, and kept for one workstation.
pub const NEWS_KEPT: usize = 50;
/// Room in a frame for what goes around the news.
const AROUND: usize = 1024;
/// Longest name shown, in characters.
const MAX_NAME: usize = 80;
/// Names of missing files shown.
const MAX_NAMES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    /// Goes up, never used twice.
    pub id: i64,
    /// Unix time.
    pub at: i64,
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A render is in the exports of the project.
    RenderDone { project: String, timeline: String },
    RenderFailed {
        project: String,
        timeline: String,
        reason: Failure,
        /// See [`crate::render::missing_names`].
        #[serde(default)]
        missing: Vec<String>,
    },
    /// Two people changed a file, and both versions are kept.
    Conflict {
        project: String,
        path: String,
        /// Whose version is now next to the other one.
        user: String,
        /// Whose version kept the name.
        other: String,
    },
    /// Every file of a card has two verified copies. Only said by the
    /// workstation that copied it, after a proof of the depot.
    CardSafe {
        project: String,
        day: u16,
        camera: String,
        source: String,
        files: usize,
    },
    /// People with the link of an export commented on it.
    Comments {
        project: String,
        /// The name of its folder, for a workstation to know if it has it.
        folder: String,
        /// The title of the link.
        link: String,
        count: usize,
    },
    /// A person renders a timeline in which the drawings of a review show.
    /// Only said by the workstation that renders.
    ReviewShown { project: String, timeline: String },
    /// A person renders a timeline that uses the proxies of a camera, whose
    /// originals did not come. Only said by the workstation that renders.
    RenderOnProxies {
        project: String,
        timeline: String,
        count: u32,
    },
    /// A timeline was not as before once a clip had its original. Only said by
    /// the workstation that did it.
    OriginalsStopped { project: String },
    /// From a newer server.
    #[serde(other)]
    Unknown,
}

/// The newest of these news that fit in one frame, from the server or from
/// the local endpoint: the oldest give way. `news` is the oldest first.
pub fn fitting(mut news: Vec<News>) -> Vec<News> {
    let mut room = MAX_FRAME - AROUND;
    let kept = news.iter().rev().take_while(|one| {
        // With the comma. One that cannot be written would lose them all.
        let size = serde_json::to_vec(one).map_or(usize::MAX, |json| json.len() + 1);
        let fits = size <= room;
        room = room.saturating_sub(size);
        fits
    });
    let extra = news.len() - kept.count();
    news.drain(..extra);
    news
}

/// A text of the interface, by its key. The key itself if there is none.
pub type Words<'a> = &'a dyn Fn(&str) -> String;

/// What is shown for some events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub text: String,
}

/// A name of a person, a file or a project, as a short text on one line.
/// Without the characters that change the direction of what follows.
pub fn clean(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let mut clean = String::new();
    for (number, c) in name.chars().enumerate() {
        if number == MAX_NAME {
            clean.push('…');
            break;
        }
        clean.push(if hidden(c) { ' ' } else { c });
    }
    clean
}

/// Replaces `{name}` by its value. A value is never read again: a file may
/// be called `{project}`.
fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut filled = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let value = after
            .split_once('}')
            .and_then(|(name, then)| Some((values.iter().find(|(key, _)| *key == name)?.1, then)));
        match value {
            Some((value, then)) => {
                filled.push_str(value);
                rest = then;
            }
            None => {
                filled.push('{');
                rest = after;
            }
        }
    }
    filled.push_str(rest);
    filled
}

/// Why a render failed, with the words of the page of the renders.
fn failure(reason: Failure, missing: &[String], words: Words<'_>) -> String {
    let wanted = format!("queue.failed.{}", reason.as_str());
    let names: Vec<_> = missing.iter().take(MAX_NAMES).map(|n| clean(n)).collect();
    let names = names.join(", ");
    let unnamed = format!("{wanted}.unnamed");
    let first = if names.is_empty() { &unnamed } else { &wanted };
    let text = [first.as_str(), &wanted]
        .into_iter()
        .map(|key| (key, words(key)))
        .find(|(key, text)| key != text)
        .map_or_else(|| words("queue.failed"), |(_, text)| text);
    fill(&text, &[("names", &names)])
}

impl Event {
    /// Its texts are under this key.
    fn key(&self) -> Option<&'static str> {
        Some(match self {
            Self::RenderDone { .. } => "notice.render_done",
            Self::RenderFailed { .. } => "notice.render_failed",
            Self::Conflict { .. } => "notice.conflict",
            Self::CardSafe { .. } => "notice.card_safe",
            Self::Comments { .. } => "notice.comments",
            Self::ReviewShown { .. } => "notice.review_shown",
            Self::RenderOnProxies { .. } => "notice.render_on_proxies",
            Self::OriginalsStopped { .. } => "notice.originals_stopped",
            Self::Unknown => return None,
        })
    }

    /// The event in words, `None` for one that this version does not know.
    pub fn describe(&self, words: Words<'_>) -> Option<Notice> {
        let key = self.key()?;
        let pattern = words(&format!("{key}.text"));
        let text = match self {
            Self::RenderDone { project, timeline } | Self::ReviewShown { project, timeline } => {
                fill(
                    &pattern,
                    &[("project", &clean(project)), ("timeline", &clean(timeline))],
                )
            }
            Self::RenderFailed {
                project,
                timeline,
                reason,
                missing,
            } => fill(
                &pattern,
                &[
                    ("project", &clean(project)),
                    ("timeline", &clean(timeline)),
                    ("reason", &failure(*reason, missing, words)),
                ],
            ),
            Self::Conflict {
                project,
                path,
                user,
                other,
            } => {
                let file = path.rsplit('/').next().unwrap_or(path);
                fill(
                    &pattern,
                    &[
                        ("project", &clean(project)),
                        ("file", &clean(file)),
                        ("user", &clean(user)),
                        ("other", &clean(other)),
                    ],
                )
            }
            Self::CardSafe {
                project,
                day,
                camera,
                source,
                files,
            } => fill(
                &pattern,
                &[
                    ("project", &clean(project)),
                    ("day", &day.to_string()),
                    ("camera", &clean(camera)),
                    ("source", &clean(source)),
                    ("files", &files.to_string()),
                ],
            ),
            Self::Comments {
                project,
                link,
                count,
                ..
            } => fill(
                &pattern,
                &[
                    ("project", &clean(project)),
                    ("link", &clean(link)),
                    ("count", &count.to_string()),
                ],
            ),
            Self::RenderOnProxies {
                project,
                timeline,
                count,
            } => fill(
                &pattern,
                &[
                    ("project", &clean(project)),
                    ("timeline", &clean(timeline)),
                    ("count", &count.to_string()),
                ],
            ),
            Self::OriginalsStopped { project } => fill(&pattern, &[("project", &clean(project))]),
            Self::Unknown => return None,
        };
        Some(Notice {
            title: words(key),
            text,
        })
    }
}

/// How many of each, without a name: "3 rendus terminés, 1 conflit". Empty
/// without an event that this version knows.
pub fn count(events: &[Event], words: Words<'_>) -> String {
    let mut kinds: Vec<(&str, usize)> = Vec::new();
    for key in events.iter().filter_map(Event::key) {
        match kinds.iter_mut().find(|(known, _)| *known == key) {
            Some((_, count)) => *count += 1,
            None => kinds.push((key, 1)),
        }
    }
    let counted = kinds.into_iter().map(|(key, count)| {
        let form = if count == 1 { "one" } else { "many" };
        fill(
            &words(&format!("{key}.{form}")),
            &[("count", &count.to_string())],
        )
    });
    counted.collect::<Vec<_>>().join(", ")
}

/// One notice for all these events: in full for a single one, counted
/// otherwise.
pub fn sum_up(events: &[Event], words: Words<'_>) -> Option<Notice> {
    let mut known = events.iter().filter(|event| event.key().is_some());
    let first = known.next()?;
    if known.next().is_none() {
        return first.describe(words);
    }
    Some(Notice {
        title: words("notice.several"),
        text: count(events, words),
    })
}

/// Every key read here, except those of the failures.
pub const KEYS: &[&str] = &[
    "notice.several",
    "notice.render_done",
    "notice.render_done.text",
    "notice.render_done.one",
    "notice.render_done.many",
    "notice.render_failed",
    "notice.render_failed.text",
    "notice.render_failed.one",
    "notice.render_failed.many",
    "notice.conflict",
    "notice.conflict.text",
    "notice.conflict.one",
    "notice.conflict.many",
    "notice.card_safe",
    "notice.card_safe.text",
    "notice.card_safe.one",
    "notice.card_safe.many",
    "notice.comments",
    "notice.comments.text",
    "notice.comments.one",
    "notice.comments.many",
    "notice.review_shown",
    "notice.review_shown.text",
    "notice.review_shown.one",
    "notice.review_shown.many",
    "notice.render_on_proxies",
    "notice.render_on_proxies.text",
    "notice.render_on_proxies.one",
    "notice.render_on_proxies.many",
    "notice.originals_stopped",
    "notice.originals_stopped.text",
    "notice.originals_stopped.one",
    "notice.originals_stopped.many",
    "queue.failed",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn words(key: &str) -> String {
        match key {
            "notice.several" => "Several",
            "notice.render_done" => "Done",
            "notice.render_done.text" => "{timeline} of {project}",
            "notice.render_done.one" => "1 render",
            "notice.render_done.many" => "{count} renders",
            "notice.render_failed" => "Failed",
            "notice.render_failed.text" => "{timeline}: {reason}",
            "notice.render_failed.one" => "1 failure",
            "notice.comments.text" => "{link} of {project}: {count}",
            "notice.conflict" => "Conflict",
            "notice.conflict.text" => "{file} of {project}: {user}, {other}",
            "queue.failed" => "It failed.",
            "queue.failed.originals_missing" => "Missing: {names}.",
            "queue.failed.originals_missing.unnamed" => "Something is missing.",
            key => key,
        }
        .to_owned()
    }

    #[tokio::test]
    async fn the_longest_news_fit_in_both_frames() {
        use crate::control::write_frame;
        use crate::project::{MAX_PATH, MAX_RESOLVE_NAME};
        use crate::{local, services};

        // Each one takes two bytes once written.
        let quotes = |count| "\"".repeat(count);
        let events = [
            Event::Conflict {
                project: quotes(200),
                path: "a".repeat(MAX_PATH),
                user: quotes(200),
                other: quotes(200),
            },
            Event::RenderFailed {
                project: quotes(200),
                timeline: quotes(MAX_RESOLVE_NAME),
                reason: Failure::OriginalsMissing,
                missing: vec![quotes(200); crate::render::MAX_MISSING],
            },
        ];
        for event in events {
            let all: Vec<_> = (0..NEWS_KEPT as i64)
                .map(|number| News {
                    id: i64::MAX - NEWS_KEPT as i64 + number,
                    at: i64::MAX,
                    event: event.clone(),
                })
                .collect();
            let (last, latest) = (all.last().cloned(), i64::MAX);
            assert!(serde_json::to_vec(&all).unwrap().len() > MAX_FRAME);
            let news = fitting(all);
            assert_eq!(news.last(), last.as_ref(), "the newest stay");
            assert!(news.len() > 5 && news.len() < NEWS_KEPT, "{}", news.len());
            let reply = services::Reply::News {
                latest,
                news: news.clone(),
            };
            write_frame(&mut Vec::new(), &reply).await.unwrap();
            let answer = local::Response::News { latest, news };
            write_frame(&mut Vec::new(), &answer).await.unwrap();
        }
        let few = vec![News {
            id: 1,
            at: 0,
            event: done("a"),
        }];
        assert_eq!(fitting(few.clone()), few);
    }

    fn done(timeline: &str) -> Event {
        Event::RenderDone {
            project: "Film".to_owned(),
            timeline: timeline.to_owned(),
        }
    }

    fn failed(reason: Failure, missing: &[&str]) -> Event {
        Event::RenderFailed {
            project: "Film".to_owned(),
            timeline: "Cut".to_owned(),
            reason,
            missing: missing.iter().map(|&name| name.to_owned()).collect(),
        }
    }

    fn text(event: &Event) -> String {
        event.describe(&words).unwrap().text
    }

    #[test]
    fn names_are_text_and_nothing_else() {
        assert_eq!(text(&done("{project} $(x)")), "{project} $(x) of Film");
        assert_eq!(text(&done("a\nb\u{202e}c")), "a b c of Film");
        let long = text(&done(&"é".repeat(500)));
        assert_eq!(long.chars().count(), MAX_NAME + "… of Film".chars().count());
        let conflict = Event::Conflict {
            project: "Film".to_owned(),
            path: "Graphics/logo.png".to_owned(),
            user: "Léa".to_owned(),
            other: "Paul".to_owned(),
        };
        assert_eq!(text(&conflict), "logo.png of Film: Léa, Paul");
        let comments = Event::Comments {
            project: "Film".to_owned(),
            folder: "Film".to_owned(),
            link: "Pub\u{202e}".to_owned(),
            count: 20,
        };
        assert_eq!(text(&comments), "Pub  of Film: 20");
    }

    #[test]
    fn a_failure_says_what_is_missing() {
        let missing = Failure::OriginalsMissing;
        assert_eq!(
            text(&failed(missing, &["a", "b", "c", "d"])),
            "Cut: Missing: a, b, c."
        );
        assert_eq!(text(&failed(missing, &[])), "Cut: Something is missing.");
        assert_eq!(text(&failed(Failure::DiskFull, &[])), "Cut: It failed.");
    }

    #[test]
    fn several_events_are_one_notice_that_counts_them() {
        assert_eq!(sum_up(&[], &words), None);
        assert_eq!(sum_up(&[Event::Unknown], &words), None);
        let one = sum_up(&[Event::Unknown, done("Cut")], &words).unwrap();
        assert_eq!((&*one.title, &*one.text), ("Done", "Cut of Film"));
        let events = [done("a"), failed(Failure::DiskFull, &[]), done("b")];
        let several = sum_up(&events, &words).unwrap();
        assert_eq!(several.title, "Several");
        assert_eq!(several.text, "2 renders, 1 failure");
    }

    #[test]
    fn an_event_of_a_newer_server_is_read() {
        let read: News =
            serde_json::from_str(r#"{"id":3,"at":1,"event":{"type":"new_thing","x":1}}"#).unwrap();
        assert_eq!(read.event, Event::Unknown);
    }
}
