//! A video that goes from the depot straight to a browser.
//!
//! The server only makes the two meet. It hands the depot what the browser
//! says of itself, gives back the answer, then keeps the depot sending for as
//! long as it would send the video itself: the link is open, the session has
//! not ended, and the admin allows it. Whatever stops this task stops the
//! depot, at once when the connection closes and after a lease if the server
//! is lost. The video of the page never waits for any of this.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use banc_proto::control::{read_frame, write_frame};
use banc_proto::direct::is_public;
use banc_proto::keys::PublicKey;
use banc_proto::viewer::{self, Answer, Call, Seen, Side, Stay, STAY_EVERY};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use rusqlite::{Connection as Db, OptionalExtension};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;
use tokio::time::timeout;

use super::links::{self, Version};
use super::{held, needs};
use crate::cache::table;
use crate::depots::ANSWER;
use crate::state::AppState;
use crate::store::{log_event, Actor, Result};

/// A depot has its own limit, lower.
const VIEWS: usize = 24;
/// For one link, so that one that went around leaves room for the others.
const PER_LINK: usize = 6;

/// Whether the admin allows it. They do until they say otherwise.
pub fn is_allowed(db: &Db) -> Result<bool> {
    let sql = "SELECT direct FROM review_settings WHERE id = 1";
    let said = db.query_row(sql, [], |row| row.get(0)).optional()?;
    Ok(said.unwrap_or(true))
}

pub fn allow(db: &Db, admin: i64, direct: bool, now: i64) -> Result<()> {
    db.execute(
        "INSERT INTO review_settings (id, direct) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET direct = ?1",
        [direct],
    )?;
    let detail = serde_json::json!({ "direct": direct });
    let actor = Actor::Admin(admin);
    log_event(db, now, actor, "review_direct_changed", None, &detail)
}

/// The services that tell a browser its address. None: no direct video.
pub fn services(state: &AppState, db: &Db) -> Result<Vec<String>> {
    Ok(if !state.browser_hosts.is_empty() && is_allowed(db)? {
        state.browser_hosts.clone()
    } else {
        Vec::new()
    })
}

struct Live {
    id: u64,
    link: i64,
    viewer: [u8; 16],
    /// The two sides reached each other.
    connected: bool,
    /// Missing for the instant between the place and the task.
    task: Option<AbortHandle>,
}

/// Who watches this way.
#[derive(Default)]
pub struct Views {
    live: Mutex<Vec<Live>>,
    next: AtomicU64,
}

impl Views {
    /// One view for each viewer: another replaces it.
    fn enter(&self, link: i64, viewer: [u8; 16]) -> Option<u64> {
        let mut live = held(&self.live);
        close(&mut live, |one| one.link == link && one.viewer == viewer);
        let of_link = live.iter().filter(|one| one.link == link).count();
        if live.len() >= VIEWS || of_link >= PER_LINK {
            return None;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        live.push(Live {
            id,
            link,
            viewer,
            connected: false,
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

    fn connected(&self, id: u64) {
        if let Some(one) = held(&self.live).iter_mut().find(|one| one.id == id) {
            one.connected = true;
        }
    }

    /// Whether someone watches this link straight from a depot now.
    pub fn is_direct(&self, link: i64) -> bool {
        held(&self.live)
            .iter()
            .any(|one| one.link == link && one.connected)
    }

    /// The link was cut: nobody goes on watching.
    pub fn stop(&self, link: i64) {
        close(&mut held(&self.live), |one| one.link == link);
    }

    pub fn stop_all(&self) {
        close(&mut held(&self.live), |_| true);
    }
}

fn close(live: &mut Vec<Live>, which: impl Fn(&Live) -> bool) {
    live.retain(|one| {
        let closed = which(one);
        if let (true, Some(task)) = (closed, &one.task) {
            task.abort();
        }
        !closed
    });
}

/// Gives its place back, however the task ends.
struct Seat {
    state: Arc<AppState>,
    id: u64,
}

impl Drop for Seat {
    fn drop(&mut self) {
        held(&self.state.review.views.live).retain(|one| one.id != self.id);
    }
}

/// Someone who watches a version of a link.
pub struct Watching {
    pub link: i64,
    pub viewer: [u8; 16],
    /// Not of the team: the admin is told that the link was watched.
    pub counted: bool,
    /// When the session of the viewer ends.
    pub until: i64,
    pub version: Version,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The admin turned it off, or nobody tells the addresses.
    Off,
    /// Too many views. Another try may work.
    Busy,
    /// No depot that can: too old, offline, or behind a router that hides it.
    Unreachable,
}

/// Asks a depot to call this browser. What the depot answers is for the
/// browser, and the view goes on by itself.
pub async fn meet(
    state: &Arc<AppState>,
    watching: Watching,
    browser: Side,
) -> std::result::Result<Side, Refused> {
    let public = |browser: &Side| browser.addresses.iter().any(|at| is_public(at.ip()));
    if !browser.is_valid() || !public(&browser) {
        return Err(Refused::Unreachable);
    }
    let failed = |error| {
        tracing::warn!("a direct view: {error}");
        Refused::Unreachable
    };
    let (discovery, depots) = {
        let db = state.db();
        let hash = &watching.version.hash;
        // The rule for every content that this server asks of a depot.
        if !needs(state, &db, hash).map_err(failed)? {
            return Err(Refused::Unreachable);
        }
        let discovery = services(state, &db).map_err(failed)?;
        let depots = table::depots(&db, watching.version.blob).map_err(failed)?;
        (discovery, depots)
    };
    if discovery.is_empty() {
        return Err(Refused::Off);
    }
    let id = (state.review.views)
        .enter(watching.link, watching.viewer)
        .ok_or(Refused::Busy)?;
    let seat = Seat {
        state: state.clone(),
        id,
    };
    let call = Call {
        hash: watching.version.hash,
        size: watching.version.size,
        rate: watching.version.bytes_per_second(),
        browser,
        discovery,
    };
    let (answered, answer) = oneshot::channel();
    let task = tokio::spawn(async move {
        let mut refused = Refused::Unreachable;
        for depot in depots.iter().filter_map(|k| PublicKey::from_bytes(k).ok()) {
            match timeout(2 * ANSWER, ask(&seat.state, depot, &call)).await {
                Ok(Ok((Answer::Here { depot }, open))) => {
                    if depot.is_valid() && answered.send(Ok(depot)).is_ok() {
                        keep(&seat, &watching, open).await;
                    }
                    return;
                }
                Ok(Ok((Answer::Busy, _))) => refused = Refused::Busy,
                Ok(Ok(_)) => {}
                Ok(Err(error)) => tracing::debug!("a depot shows no export: {error:#}"),
                Err(_) => tracing::debug!("the depot does not answer about a viewer"),
            }
        }
        let _ = answered.send(Err(refused));
    });
    state.review.views.started(id, task.abort_handle());
    answer.await.unwrap_or(Err(Refused::Unreachable))
}

/// Closed when dropped, and the depot stops.
struct Open {
    send: SendStream,
    recv: RecvStream,
    _connection: Connection,
}

async fn ask(state: &AppState, depot: PublicKey, call: &Call) -> anyhow::Result<(Answer, Open)> {
    let calling = state.depots.call(state, depot, viewer::ALPN);
    let connection = calling
        .await
        .ok_or_else(|| anyhow::anyhow!("it does not take this call"))?;
    let (mut send, mut recv) = connection.open_bi().await?;
    write_frame(&mut send, call).await?;
    let answer = read_frame(&mut recv).await?;
    let answer = answer.ok_or_else(|| anyhow::anyhow!("no answer"))?;
    let open = Open {
        send,
        recv,
        _connection: connection,
    };
    Ok((answer, open))
}

/// Until the depot has nobody to send to, or the viewer no right to it.
async fn keep(seat: &Seat, watching: &Watching, open: Open) {
    let Open {
        mut send,
        mut recv,
        _connection,
    } = open;
    let state = &seat.state;
    let hears = async {
        let mut sent = 0;
        while let Ok(Some(seen)) = read_frame::<_, Seen>(&mut recv).await {
            if seen.connected {
                state.review.views.connected(seat.id);
                // Paused, it says the same again.
                if watching.counted && (sent == 0 || seen.sent > sent) {
                    let now = state.now();
                    if let Err(error) = links::watched(&state.db(), watching.link, true, now) {
                        tracing::warn!("a link is watched: {error}");
                    }
                }
                sent = seen.sent.max(1);
            }
        }
    };
    let stays = async {
        loop {
            tokio::time::sleep(Duration::from_secs(STAY_EVERY)).await;
            let goes_on = may_go_on(state, watching).unwrap_or_else(|error| {
                tracing::warn!("a direct view: {error}");
                false
            });
            if !goes_on || write_frame(&mut send, &Stay {}).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = hears => {}
        () = stays => {}
    }
}

fn may_go_on(state: &AppState, watching: &Watching) -> Result<bool> {
    let (db, now) = (state.db(), state.now());
    let link = links::by_id(&db, watching.link)?;
    Ok(now < watching.until
        && link.is_some_and(|link| link.opens(now))
        && !services(state, &db)?.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_viewer_has_one_view_and_a_link_a_few() {
        let views = Views::default();
        let task = || tokio::spawn(std::future::pending::<()>()).abort_handle();
        let enter = |link, viewer: u8| {
            let id = views.enter(link, [viewer; 16])?;
            let task = task();
            views.started(id, task.clone());
            Some((id, task))
        };
        let first = enter(1, 0).unwrap().1;
        let (id, second) = enter(1, 0).unwrap();
        tokio::task::yield_now().await;
        assert!(first.is_finished() && !second.is_finished());
        assert!(!views.is_direct(1));
        views.connected(id);
        assert!(views.is_direct(1) && !views.is_direct(2));

        for viewer in 1..PER_LINK as u8 {
            enter(1, viewer).unwrap();
        }
        assert!(enter(1, 99).is_none());
        for link in 2..=(VIEWS / PER_LINK) as i64 {
            for viewer in 0..PER_LINK as u8 {
                enter(link, viewer).unwrap();
            }
        }
        assert!(enter(9, 0).is_none(), "the server is full");

        views.stop(1);
        tokio::task::yield_now().await;
        assert!(second.is_finished() && !views.is_direct(1));
        let (_, last) = enter(9, 0).unwrap();
        views.stop_all();
        tokio::task::yield_now().await;
        assert!(last.is_finished() && held(&views.live).is_empty());
        // Closed before its task was known.
        let task = task();
        views.started(id, task.clone());
        tokio::task::yield_now().await;
        assert!(task.is_finished());
    }
}
