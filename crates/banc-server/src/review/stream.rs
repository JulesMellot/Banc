//! A video on its way to a browser.
//!
//! The parts are asked a little ahead of what the browser takes: enough for
//! the way to the depot and back not to slow the video, and no more, since
//! they wait in memory. A part is always read whole, so that a browser that
//! pauses never holds the depot. One that takes nothing for a while loses its
//! place, and asks for the rest when it goes on.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use futures_util::stream;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::timeout;

use super::source::{self, within, Content, Failed, LINES, SILENCE};
use super::{held, links};
use crate::state::AppState;

const PART: u64 = 512 * 1024;
/// Parts asked at once for one video: 2 MiB at most wait in memory.
const AHEAD: usize = 4;
const GROUP: u64 = 16 * 1024;
/// Videos sent at once: about 50 MB in all.
const STREAMS: usize = 24;
/// For one link, so that one that went around leaves room for the others.
const PER_LINK: usize = 12;
/// A browser asks again at each jump, and does not always close the last one.
const PER_VIEWER: usize = 3;
/// A browser that takes nothing: paused, or gone.
const STALLED: Duration = Duration::from_secs(45);
const TRIES: usize = 3;

struct Live {
    id: u64,
    link: i64,
    viewer: [u8; 16],
    /// Missing for the instant between the place and the task.
    task: Option<AbortHandle>,
}

#[derive(Default)]
pub struct Streams {
    /// The oldest first.
    live: Mutex<Vec<Live>>,
    next: AtomicU64,
}

impl Streams {
    /// A place for one more video, by closing the oldest one of this viewer if
    /// needed. Never by closing someone else's.
    fn enter(&self, link: i64, viewer: [u8; 16]) -> Option<u64> {
        let mut live = held(&self.live);
        let same = |one: &Live| one.link == link && one.viewer == viewer;
        if live.iter().filter(|one| same(one)).count() >= PER_VIEWER {
            if let Some(oldest) = live.iter().position(same) {
                close(live.remove(oldest));
            }
        }
        let of_link = live.iter().filter(|one| one.link == link).count();
        if live.len() >= STREAMS || of_link >= PER_LINK {
            return None;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        live.push(Live {
            id,
            link,
            viewer,
            task: None,
        });
        Some(id)
    }

    fn started(&self, id: u64, task: AbortHandle) {
        match held(&self.live).iter_mut().find(|one| one.id == id) {
            Some(one) => one.task = Some(task),
            // Closed already.
            None => task.abort(),
        }
    }

    fn leave(&self, id: u64) {
        held(&self.live).retain(|one| one.id != id);
    }

    /// The link was cut: nobody goes on watching.
    pub fn stop(&self, link: i64) {
        let mut live = held(&self.live);
        let (stopped, others) = std::mem::take(&mut *live)
            .into_iter()
            .partition(|one| one.link == link);
        *live = others;
        drop(live);
        let stopped: Vec<Live> = stopped;
        stopped.into_iter().for_each(close);
    }
}

fn close(live: Live) {
    if let Some(task) = live.task {
        task.abort();
    }
}

/// Gives its place back, however the task ends.
struct Seat {
    state: Arc<AppState>,
    id: u64,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.state.review.streams.leave(self.id);
    }
}

type Groups = mpsc::Receiver<Result<Bytes, Failed>>;

/// Starts to send these bytes. The first group is there when this answers, so
/// that a video that cannot be read gets an error, not an empty success.
pub async fn send(
    state: &Arc<AppState>,
    link: i64,
    viewer: [u8; 16],
    content: Content,
    bytes: Range<u64>,
) -> Result<Body, Failed> {
    let id = state
        .review
        .streams
        .enter(link, viewer)
        .ok_or(Failed::Busy)?;
    let seat = Seat {
        state: state.clone(),
        id,
    };
    let (out, mut groups) = mpsc::channel(1);
    let length = bytes.end - bytes.start;
    let task = tokio::spawn(pump(seat, link, content, bytes, out));
    state.review.streams.started(id, task.abort_handle());
    let first = groups.recv().await.unwrap_or(Err(Failed::Busy))?;
    Ok(body(first, groups, length))
}

/// Ends with an error when bytes are missing: a browser then asks for the
/// rest, and never takes half of a video for the whole.
fn body(first: Bytes, groups: Groups, length: u64) -> Body {
    let start = (Some(first), groups, length);
    Body::from_stream(stream::unfold(
        start,
        |(first, mut groups, left)| async move {
            if left == 0 {
                return None;
            }
            let group = match first {
                Some(first) => Some(Ok(first)),
                None => groups.recv().await,
            };
            match group {
                Some(Ok(group)) => {
                    let left = left.saturating_sub(group.len() as u64);
                    Some((Ok(group), (None, groups, left)))
                }
                _ => {
                    let error = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
                    Some((Err(error), (None, groups, 0)))
                }
            }
        },
    ))
}

async fn pump(
    seat: Seat,
    link: i64,
    content: Content,
    bytes: Range<u64>,
    out: mpsc::Sender<Result<Bytes, Failed>>,
) {
    // Ends its parts when it ends.
    let mut tasks = JoinSet::new();
    let mut parts: VecDeque<Groups> = VecDeque::new();
    let mut asked = bytes.start;
    loop {
        while parts.len() < AHEAD && asked < bytes.end {
            // Cut where the groups are, not to read one twice.
            let end = ((asked / PART + 1) * PART).min(bytes.end);
            // Room for all of it: the depot never waits for the browser.
            let (groups, part) = mpsc::channel((PART / GROUP) as usize + 1);
            let line = (asked / PART) as usize % LINES;
            let state = seat.state.clone();
            tasks.spawn(fetch(state, link, content, asked..end, line, groups));
            parts.push_back(part);
            asked = end;
        }
        while tasks.try_join_next().is_some() {}
        let Some(part) = parts.front_mut() else {
            return;
        };
        let group = tokio::select! {
            group = part.recv() => group,
            // The browser hung up.
            () = out.closed() => return,
        };
        let Some(group) = group else {
            parts.pop_front();
            continue;
        };
        let failed = group.is_err();
        let sent = timeout(STALLED, out.send(group)).await;
        if failed || !matches!(sent, Ok(Ok(()))) {
            return;
        }
    }
}

/// One part, asked again from where it stopped when a depot goes away. Its
/// last word is an error if some of it is missing.
async fn fetch(
    state: Arc<AppState>,
    link: i64,
    content: Content,
    mut bytes: Range<u64>,
    line: usize,
    groups: mpsc::Sender<Result<Bytes, Failed>>,
) {
    let mut failed = Failed::Offline;
    for _ in 0..TRIES {
        // Looked at again for each part: a link that ends stops a video that
        // was started before.
        let opens =
            links::by_id(&state.db(), link).map(|l| l.is_some_and(|l| l.opens(state.now())));
        if !matches!(opens, Ok(true)) {
            failed = Failed::Gone;
            break;
        }
        let mut reading = match source::begin(&state, content, bytes.clone(), line).await {
            Ok(reading) => reading,
            Err(why) => {
                failed = why;
                if why == Failed::Busy {
                    continue;
                }
                break;
            }
        };
        while let Ok(Ok(Some((offset, group)))) = timeout(SILENCE, reading.next()).await {
            let kept = within(&bytes, offset, &group);
            if kept.is_empty() {
                continue;
            }
            bytes.start += kept.len() as u64;
            if groups.send(Ok(group.slice_ref(kept))).await.is_err() {
                return;
            }
        }
        if bytes.start >= bytes.end {
            return;
        }
    }
    let _ = groups.send(Err(failed)).await;
}

/// What a `Range` header asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Whole,
    Part(Range<u64>),
    Outside,
}

/// One range only: several, or a header that says nothing clear, give the
/// whole file, as the standard allows.
pub fn asked(header: Option<&str>, size: u64) -> Asked {
    let Some(range) = header.and_then(|header| header.strip_prefix("bytes=")) else {
        return Asked::Whole;
    };
    let Some((first, last)) = range.trim().split_once('-') else {
        return Asked::Whole;
    };
    let number = |text: &str| {
        let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        // A number too large is past the end of any file.
        digits.then(|| text.parse::<u64>().unwrap_or(u64::MAX))
    };
    let range = match (number(first), number(last)) {
        (Some(first), Some(last)) if first <= last => first..last.saturating_add(1).min(size),
        (Some(first), None) if last.is_empty() => first..size,
        (None, Some(last)) if first.is_empty() => size.saturating_sub(last)..size,
        _ => return Asked::Whole,
    };
    if range.start < range.end {
        Asked::Part(range)
    } else {
        Asked::Outside
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_read_as_the_standard_says() {
        for (header, expected) in [
            (None, Asked::Whole),
            (Some("bytes=0-"), Asked::Part(0..1000)),
            (Some("bytes=0-0"), Asked::Part(0..1)),
            (Some("bytes=999-"), Asked::Part(999..1000)),
            (Some("bytes=100-199"), Asked::Part(100..200)),
            (
                Some("bytes=900-99999999999999999999999"),
                Asked::Part(900..1000),
            ),
            (Some("bytes=-10"), Asked::Part(990..1000)),
            (Some("bytes=-5000"), Asked::Part(0..1000)),
            (Some("bytes=1000-"), Asked::Outside),
            (Some("bytes=-0"), Asked::Outside),
            (Some("bytes=5-4"), Asked::Whole),
            (Some("bytes=0-1,5-6"), Asked::Whole),
            (Some("bytes=-"), Asked::Whole),
            (Some("bytes=+1-2"), Asked::Whole),
            (Some("bytes=a-b"), Asked::Whole),
            (Some("lines=1-2"), Asked::Whole),
        ] {
            assert_eq!(asked(header, 1000), expected, "{header:?}");
        }
    }

    #[tokio::test]
    async fn a_viewer_only_takes_their_own_places() {
        let streams = Streams::default();
        let task = || tokio::spawn(std::future::pending::<()>()).abort_handle();
        let enter = |link, viewer: u8| {
            let id = streams.enter(link, [viewer; 16])?;
            let task = task();
            streams.started(id, task.clone());
            Some((id, task))
        };
        let oldest = enter(1, 0).unwrap().1;
        let second = enter(1, 0).unwrap().1;
        enter(1, 0).unwrap();
        enter(1, 0).unwrap();
        tokio::task::yield_now().await;
        assert!(oldest.is_finished() && !second.is_finished());

        // One link does not take every place.
        for viewer in 1..=3 {
            for _ in 0..PER_VIEWER {
                enter(1, viewer).unwrap();
            }
        }
        assert!(enter(1, 9).is_none());
        // Someone who has a place keeps it, and can still jump.
        assert!(enter(1, 1).is_some());
        for viewer in 0..4 {
            for _ in 0..PER_VIEWER {
                enter(2, viewer).unwrap();
            }
        }
        assert!(enter(3, 0).is_none(), "the server is full");

        streams.stop(2);
        let (id, _) = enter(3, 0).unwrap();
        streams.leave(id);
        assert_eq!(held(&streams.live).len(), PER_LINK);
        // Closed before its task was known.
        let task = task();
        streams.started(id, task.clone());
        tokio::task::yield_now().await;
        assert!(task.is_finished());
    }

    #[tokio::test]
    async fn a_video_cut_short_is_an_error() {
        let read = |groups: Vec<Result<Bytes, Failed>>, length| async move {
            let (out, rest) = mpsc::channel(8);
            for group in groups {
                out.send(group).await.unwrap();
            }
            drop(out);
            axum::body::to_bytes(body(Bytes::from("ab"), rest, length), 100).await
        };
        assert_eq!(read(vec![Ok("cd".into())], 4).await.unwrap(), "abcd");
        assert!(read(vec![Ok("cd".into())], 5).await.is_err());
        assert!(read(vec![Err(Failed::Offline)], 4).await.is_err());
    }
}
