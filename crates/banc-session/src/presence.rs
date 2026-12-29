//! Tells the team which project is open in Resolve here, once a minute while
//! Resolve is open. The server forgets it by itself when nothing comes any
//! more. It only informs people: Resolve does the locking.
//!
//! Only a project of the team's library is told, by Resolve's identifier. So
//! is the version of Resolve that has this library open: after a change of
//! version, it tells the server that the library is upgraded.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use banc_proto::library;
use banc_proto::local::{AgentStatus, Request, Response, TunnelState};
use banc_proto::project::{self, PRESENCE_EVERY};
use banc_resolve::bridge::{BridgeError, Database, DatabaseKind, Observation, Project, Watch};
use banc_resolve::renders::is_temporary;
use banc_resolve::script::ScriptBridge;
use tokio::sync::watch;

use crate::consolidation::Consolidator;
use crate::notify::Teller;
use crate::renders::{Follower, Pause};
use crate::rushes::import::{self, Importer, Moment};
use crate::sync::ask;
use crate::versions::{Keeper, Workstation};

/// The team's library, as Resolve would describe it.
pub fn team_library() -> Database {
    Database {
        kind: DatabaseKind::PostgreSql,
        name: library::NAME.to_owned(),
        address: Some(library::ADDRESS.to_owned()),
    }
}

/// What this needs from the workstation, replaced in tests.
trait Station {
    /// Whether Resolve can have a project of the team open.
    async fn library_open(&mut self) -> bool;
    /// Whether the server knows about presence. An older one does not.
    async fn server_listens(&mut self) -> bool;
    /// Looks at Resolve. `told` is the open project that the server knows of.
    async fn observe(&mut self, told: Option<String>) -> Result<Observation, BridgeError>;
    /// The open project, and the version of the Resolve on the library.
    async fn tell(&mut self, resolve: Option<String>, library: Option<String>) -> bool;
    /// Resolve is on the team's library, with this project open. The
    /// versions follow from it.
    async fn keep_versions(&mut self, open: Option<Project>);
    /// The same, with the clips that this observation brought.
    async fn consolidate(&mut self, seen: Observation);
    /// After it, the files of the project that Resolve does not have yet.
    async fn bring_in(&mut self, seen: Observation);
    /// The same, with the render queue.
    async fn follow_renders(&mut self, seen: Observation);
    /// What the look says of a render under way, or `None` when Resolve
    /// closed: the service is told if it has to be.
    async fn pause(&mut self, observed: Option<&Result<Observation, BridgeError>>);
    /// Resolve closed: what is exported goes now.
    async fn send_versions(&mut self);
}

/// Never ends. `open` says whether Resolve is, and nothing happens while it
/// is not.
/// `settings` is the file in which this workstation keeps those of the
/// consolidation.
pub async fn run(
    socket: PathBuf,
    volume: PathBuf,
    agent: PathBuf,
    settings: PathBuf,
    open: watch::Receiver<bool>,
    teller: Teller,
) {
    let mut here = Here {
        teller,
        socket,
        volume,
        agent,
        settings,
        pause: Pause::default(),
        kept: None,
    };
    follow(&mut here, open, PRESENCE_EVERY).await;
}

async fn follow(here: &mut impl Station, open: watch::Receiver<bool>, every: Duration) {
    follow_from(here, open, every, None).await;
}

/// `told` is the project that the server was told last.
async fn follow_from(
    here: &mut impl Station,
    mut open: watch::Receiver<bool>,
    every: Duration,
    mut told: Option<String>,
) {
    let mut listens = true;
    loop {
        if open.wait_for(|open| *open).await.is_err() {
            return std::future::pending().await;
        }
        let mut on_library = false;
        loop {
            // Resolve is not disturbed for a server that does not listen.
            if here.library_open().await && (listens || here.server_listens().await) {
                // During a render, Resolve does not say which library is
                // open: only the project told before it is known.
                let observed = here.observe(told.clone()).await;
                here.pause(Some(&observed)).await;
                let ours = observed.as_ref().ok();
                let ours = ours.filter(|o| !renders_for_someone(o));
                let rendering = ours.filter(|o| o.is_rendering()).cloned();
                let ours = ours.filter(|o| is_ours(o)).cloned();
                let now = seen(told.clone(), observed);
                let library = ours.as_ref().map(|seen| seen.resolve.version.clone());
                if now.is_some() || told.is_some() || library.is_some() {
                    listens = here.tell(now.clone(), library).await;
                    told = now;
                }
                on_library |= ours.is_some() || told.is_some();
                if let Some(seen) = rendering {
                    // Nothing can be exported nor replaced before the end.
                    here.follow_renders(seen).await;
                } else if let Some(seen) = ours {
                    here.keep_versions(seen.project.clone()).await;
                    here.follow_renders(seen.clone()).await;
                    here.consolidate(seen.clone()).await;
                    here.bring_in(seen).await;
                }
            }
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                _ = open.wait_for(|open| !*open) => break,
            }
        }
        here.pause(None).await;
        if told.take().is_some() {
            here.tell(None, None).await;
        }
        if on_library {
            here.send_versions().await;
        }
    }
}

fn is_ours(observation: &Observation) -> bool {
    observation.is_on(&team_library())
}

/// A temporary project is open, made for a render (`crate::jobs`): it is
/// nobody's work, and Resolve is left to its render.
fn renders_for_someone(observation: &Observation) -> bool {
    let open = observation.project.as_ref();
    open.is_some_and(|project| is_temporary(&project.name))
}

/// The team's project that is open, by Resolve's identifier.
fn seen(before: Option<String>, observed: Result<Observation, BridgeError>) -> Option<String> {
    match observed {
        Ok(observation) if renders_for_someone(&observation) => None,
        // During a render, only the project of `before` is ever described.
        Ok(observation) if is_ours(&observation) || observation.database.is_none() => {
            observation.project.map(|project| project.id)
        }
        Ok(_) | Err(BridgeError::ResolveClosed) => None,
        // Resolve shows a dialog: the project did not close.
        Err(_) => before,
    }
}

/// Unix time.
fn now() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs() as i64)
}

/// This workstation.
struct Here {
    teller: Teller,
    socket: PathBuf,
    volume: PathBuf,
    /// `banc-agent`.
    agent: PathBuf,
    settings: PathBuf,
    pause: Pause,
    /// Kept from one call to the next: the bridge knows which Python works.
    kept: Option<Kept>,
}

struct Kept {
    station: Workstation,
    keeper: Keeper,
    consolidator: Consolidator,
    importer: Importer,
    follower: Follower,
}

impl Here {
    /// Resolve and the disk are slow: on another thread.
    async fn work<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Kept, &Path) -> T + Send + 'static,
    ) -> Result<T, BridgeError> {
        let failed = |error: String| BridgeError::Failed(error);
        let mut kept = match self.kept.take() {
            Some(kept) => kept,
            None => {
                let bridge = ScriptBridge::new().map_err(|error| failed(error.to_string()))?;
                let (socket, agent) = (self.socket.clone(), self.agent.clone());
                let station = Workstation::new(socket, agent, Box::new(bridge));
                Kept {
                    station,
                    keeper: Keeper::default(),
                    consolidator: Consolidator::new(self.settings.clone()),
                    importer: Importer::telling(self.teller.clone()),
                    follower: Follower::telling(self.teller.clone()),
                }
            }
        };
        let volume = self.volume.clone();
        let (kept, done) = tokio::task::spawn_blocking(move || {
            let done = work(&mut kept, &volume);
            (kept, done)
        })
        .await
        .map_err(|error| failed(error.to_string()))?;
        self.kept = Some(kept);
        Ok(done)
    }

    async fn project(&self, request: project::Request) -> bool {
        let request = Request::Project { request };
        matches!(
            ask(&self.socket, &request).await,
            Ok(Response::Project {
                reply: project::Reply::Presence { .. }
            })
        )
    }
}

impl Station for Here {
    async fn library_open(&mut self) -> bool {
        matches!(
            ask(&self.socket, &Request::Status).await,
            Ok(Response::Status(AgentStatus {
                tunnel: TunnelState::Open,
                ..
            }))
        )
    }

    async fn server_listens(&mut self) -> bool {
        self.project(project::Request::Presence).await
    }

    async fn observe(&mut self, told: Option<String>) -> Result<Observation, BridgeError> {
        self.work(move |kept, _| {
            let (settled, counted) = kept.follower.known();
            let watch = Watch {
                clips: kept.consolidator.watched(),
                renders: Some(settled),
                counted: Some(counted),
                team_project: told.as_deref(),
                ..Watch::default()
            };
            kept.station.bridge.observe(&watch)
        })
        .await?
    }

    async fn keep_versions(&mut self, open: Option<Project>) {
        let _ = self
            .work(move |kept, volume| {
                kept.keeper.look(&mut kept.station, volume, open.as_ref());
            })
            .await;
    }

    async fn consolidate(&mut self, seen: Observation) {
        let _ = self
            .work(move |kept, volume| {
                kept.consolidator.look(&mut kept.station, volume, &seen);
            })
            .await;
    }

    async fn bring_in(&mut self, seen: Observation) {
        let socket = self.socket.clone();
        let _ = self
            .work(move |kept, volume| {
                let moment = Moment {
                    open: seen.project.as_ref(),
                    version: &seen.resolve.version,
                    consolidating: kept.consolidator.is_working(),
                    now: now(),
                };
                let mut start = |name: &str| import::start(&socket, volume, name);
                kept.importer.look(volume, moment, &mut start);
            })
            .await;
    }

    async fn follow_renders(&mut self, seen: Observation) {
        let _ = self
            .work(move |kept, volume| {
                kept.follower.look(&mut kept.station, volume, &seen);
            })
            .await;
    }

    async fn pause(&mut self, observed: Option<&Result<Observation, BridgeError>>) {
        let said = match observed {
            Some(observed) => self.pause.after(observed, now()),
            None => self.pause.end(),
        };
        if let Some(time) = said {
            let seconds = u32::try_from(time.as_secs()).unwrap_or_default();
            // An older service does not know this, and goes on sending.
            let _ = ask(&self.socket, &Request::Busy { seconds }).await;
        }
    }

    async fn send_versions(&mut self) {
        let _ = self
            .work(|kept, volume| {
                kept.follower.resolve_closed(&mut kept.station);
                kept.consolidator.resolve_closed();
                kept.importer.resolve_closed();
                kept.keeper.resolve_closed(&mut kept.station, volume);
            })
            .await;
    }

    async fn tell(&mut self, resolve: Option<String>, library: Option<String>) -> bool {
        self.project(project::Request::Present { resolve, library })
            .await
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::local::BUSY_LIMIT;
    use banc_resolve::bridge::Bridge;
    use banc_resolve::fake::{FakeBridge, Fault, World};

    use super::*;

    const EVERY: Duration = Duration::from_millis(5);

    struct Fake {
        bridge: FakeBridge,
        library: bool,
        server: bool,
        told: Vec<Option<String>>,
        libraries: Vec<Option<String>>,
        asked: usize,
        /// The open project at each look, and how often Resolve closed.
        looks: Vec<Option<String>>,
        brought: Vec<Option<String>>,
        imported: Vec<Option<String>>,
        /// The same for the renders, and what the service was told.
        followed: usize,
        queues: Vec<Option<String>>,
        pause: Pause,
        said: Vec<Duration>,
        closings: usize,
    }

    impl Station for Fake {
        async fn library_open(&mut self) -> bool {
            self.library
        }

        async fn server_listens(&mut self) -> bool {
            self.asked += 1;
            self.server
        }

        async fn observe(&mut self, told: Option<String>) -> Result<Observation, BridgeError> {
            let finished = std::collections::BTreeSet::new();
            self.bridge.observe(&Watch {
                renders: Some(&finished),
                team_project: told.as_deref(),
                ..Watch::default()
            })
        }

        async fn follow_renders(&mut self, seen: Observation) {
            self.followed += 1;
            self.queues.push(seen.project.map(|project| project.id));
        }

        async fn pause(&mut self, observed: Option<&Result<Observation, BridgeError>>) {
            self.said.extend(match observed {
                Some(observed) => self.pause.after(observed, 0),
                None => self.pause.end(),
            });
        }

        async fn tell(&mut self, resolve: Option<String>, library: Option<String>) -> bool {
            self.told.push(resolve);
            self.libraries.push(library);
            self.server
        }

        async fn keep_versions(&mut self, open: Option<Project>) {
            self.looks.push(open.map(|project| project.id));
        }

        async fn consolidate(&mut self, seen: Observation) {
            self.brought.push(seen.project.map(|project| project.id));
        }

        async fn bring_in(&mut self, seen: Observation) {
            self.imported.push(seen.project.map(|project| project.id));
        }

        async fn send_versions(&mut self) {
            self.closings += 1;
        }
    }

    fn station() -> Fake {
        let mut bridge = FakeBridge::default();
        bridge.world.open_new("film", "Film");
        Fake {
            bridge,
            library: true,
            server: true,
            told: Vec::new(),
            libraries: Vec::new(),
            asked: 0,
            looks: Vec::new(),
            brought: Vec::new(),
            imported: Vec::new(),
            followed: 0,
            queues: Vec::new(),
            pause: Pause::default(),
            said: Vec::new(),
            closings: 0,
        }
    }

    async fn for_a_while(here: &mut Fake, open: &watch::Sender<bool>) {
        let some_time = EVERY * 20;
        let _ = tokio::time::timeout(some_time, follow(here, open.subscribe(), EVERY)).await;
    }

    #[tokio::test]
    async fn told_while_resolve_is_open_and_once_when_it_closes() {
        let mut here = station();
        let open = watch::Sender::new(false);
        for_a_while(&mut here, &open).await;
        assert_eq!((here.bridge.calls, here.told.len()), (0, 0));

        open.send_replace(true);
        let closes = async {
            tokio::time::sleep(EVERY * 10).await;
            open.send_replace(false);
        };
        tokio::join!(for_a_while(&mut here, &open), closes);
        let film = Some("film".to_owned());
        assert!(here.told.len() > 2, "said again");
        assert_eq!(here.told.pop(), Some(None));
        assert!(here.told.iter().all(|told| *told == film));
        // The versions add no look at Resolve of their own.
        assert_eq!(here.looks.len(), here.bridge.calls);
        assert!(here.looks.iter().all(|open| *open == film));
        assert_eq!(here.brought, here.looks);
        assert_eq!(here.imported, here.looks);
        assert_eq!(here.followed, here.looks.len());
        assert!(here.said.is_empty(), "nothing renders");
        assert_eq!(here.closings, 1);
    }

    #[tokio::test]
    async fn the_version_that_opened_the_library_is_told_without_a_project() {
        let mut here = station();
        here.bridge.world.current_project = None;
        let version = here.observe(None).await.unwrap().resolve.version;
        let open = watch::Sender::new(true);
        for_a_while(&mut here, &open).await;
        assert!(!here.told.is_empty());
        assert!(here.told.iter().all(Option::is_none));
        assert!(here
            .libraries
            .iter()
            .all(|told| *told == Some(version.clone())));

        // Another library says nothing of the team's.
        let mut here = station();
        here.bridge.world.database.address = Some("192.168.1.10".to_owned());
        for_a_while(&mut here, &open).await;
        assert!(here.libraries.is_empty());
    }

    #[tokio::test]
    async fn a_render_is_said_at_each_look_and_its_end_once() {
        let mut here = station();
        here.bridge.world.rendering = Some("j1".to_owned());
        let open = watch::Sender::new(true);
        let closes = async {
            tokio::time::sleep(EVERY * 10).await;
            open.send_replace(false);
        };
        tokio::join!(for_a_while(&mut here, &open), closes);
        assert_eq!(here.said.pop(), Some(Duration::ZERO));
        assert_eq!(here.said.len(), here.bridge.calls, "no look of its own");
        assert!(here.said.iter().all(|time| *time == BUSY_LIMIT));
    }

    /// Before, during and after: the project stays told, and nothing that
    /// needs Resolve to change is tried meanwhile.
    #[tokio::test]
    async fn a_project_stays_told_while_it_renders() {
        let film = Some("film".to_owned());
        let mut here = station();
        let version = Some(here.bridge.world.version.clone());
        let mut told = None;
        let mut minute = async |here: &mut Fake, rendering: Option<&str>| {
            here.bridge.world.rendering = rendering.map(str::to_owned);
            let open = watch::Sender::new(true);
            // One look, from what the last one told.
            let before = here.told.len();
            let one = follow_from(here, open.subscribe(), EVERY * 100, told.clone());
            let _ = tokio::time::timeout(EVERY * 4, one).await;
            assert_eq!(here.told.len(), before + 1);
            told = here.told.last().cloned().flatten();
        };
        for (rendering, looks) in [(None, 1), (Some("j1"), 1), (Some("j1"), 1), (None, 2)] {
            minute(&mut here, rendering).await;
            assert_eq!(here.told.last(), Some(&film));
            assert_eq!((here.looks.len(), here.brought.len()), (looks, looks));
            assert_eq!(here.imported.len(), looks);
        }
        assert_eq!(here.queues, vec![film; 4], "the exports are followed");
        // Nothing says which library is open during a render.
        assert_eq!(here.libraries, [version.clone(), None, None, version]);
    }

    /// Nobody can place a project that was never seen before its render.
    #[tokio::test]
    async fn an_unknown_project_that_renders_is_not_told() {
        let mut here = station();
        here.bridge.world.database.address = None;
        here.bridge.world.rendering = Some("j1".to_owned());
        let open = watch::Sender::new(true);
        for_a_while(&mut here, &open).await;
        assert!(here.bridge.calls > 1);
        assert!(here.told.is_empty() && here.looks.is_empty());
        assert!(here.queues.iter().all(Option::is_none));
        assert!(here.said.contains(&BUSY_LIMIT), "the uploads still wait");
    }

    /// A project made for a render is nobody's work.
    #[tokio::test]
    async fn a_temporary_project_is_followed_by_nobody() {
        let mut here = station();
        here.bridge.world.open_new("temp", "Banc render 1-1-ab");
        here.bridge.world.rendering = Some("j1".to_owned());
        let open = watch::Sender::new(true);
        for_a_while(&mut here, &open).await;
        assert!(here.bridge.calls > 1);
        assert!(here.told.is_empty() && here.looks.is_empty());
        assert!(here.brought.is_empty() && here.imported.is_empty());
        // Only that something renders, not what.
        assert!(here.queues.iter().all(Option::is_none));
        // The uploads still leave the line to the render.
        assert!(here.said.contains(&BUSY_LIMIT));
    }

    #[tokio::test]
    async fn resolve_is_left_alone_when_nobody_would_hear() {
        let open = watch::Sender::new(true);
        let mut here = station();
        here.library = false;
        for_a_while(&mut here, &open).await;
        assert_eq!(here.bridge.calls, 0);

        let mut here = station();
        here.server = false;
        for_a_while(&mut here, &open).await;
        assert_eq!((here.bridge.calls, here.told.len()), (1, 1));
        assert!(here.asked > 1, "it may be updated");
    }

    #[tokio::test]
    async fn no_version_from_another_library_or_without_an_answer() {
        for change in [
            (|world| world.database.address = Some("192.168.1.10".to_owned())) as fn(&mut World),
            |world| world.fault = Some(Fault::Hangs),
        ] {
            let mut here = station();
            change(&mut here.bridge.world);
            let open = watch::Sender::new(true);
            for_a_while(&mut here, &open).await;
            assert!(here.bridge.calls > 0);
            assert!(here.looks.is_empty() && here.brought.is_empty());
        }
    }

    #[test]
    fn only_a_project_of_the_team_is_told() {
        let film = Some("film".to_owned());
        let mut bridge = station().bridge;
        let look = |before: Option<String>, bridge: &mut FakeBridge| {
            seen(before, bridge.observe(&Watch::default()))
        };
        assert_eq!(look(None, &mut bridge), film);
        for (fault, kept) in [
            (Fault::Hangs, film.clone()),
            (Fault::Refuses, film.clone()),
            (Fault::Closed, None),
        ] {
            bridge.world.fault = Some(fault);
            assert_eq!(look(film.clone(), &mut bridge), kept, "{fault:?}");
        }
        bridge.world.fault = None;
        // Nobody knows better meanwhile: the project is still there.
        bridge.world.dialog = true;
        assert_eq!(look(film.clone(), &mut bridge), film);
        bridge.world.dialog = false;
        // Shared, but another team's.
        bridge.world.database.address = Some("192.168.1.10".to_owned());
        assert_eq!(look(film.clone(), &mut bridge), None);
        bridge.world.database = team_library();
        bridge.world.current_project = None;
        assert_eq!(look(film, &mut bridge), None);
    }
}
