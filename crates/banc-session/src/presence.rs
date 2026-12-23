//! Tells the team which project is open in Resolve here, once a minute while
//! Resolve is open. The server forgets it by itself when nothing comes any
//! more. It only informs people: Resolve does the locking.
//!
//! Only a project of the team's library is told, by Resolve's identifier.

use std::path::PathBuf;
use std::time::Duration;

use banc_proto::library;
use banc_proto::local::{AgentStatus, Request, Response, TunnelState};
use banc_proto::project::{self, PRESENCE_EVERY};
use banc_resolve::bridge::{Bridge, BridgeError, Database, DatabaseKind, Observation, Watch};
use banc_resolve::script::ScriptBridge;
use tokio::sync::watch;

use crate::sync::ask;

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
    async fn observe(&mut self) -> Result<Observation, BridgeError>;
    async fn tell(&mut self, resolve: Option<String>) -> bool;
}

/// Never ends. `open` says whether Resolve is, and nothing happens while it
/// is not.
pub async fn run(socket: PathBuf, open: watch::Receiver<bool>) {
    let bridge = None;
    follow(&mut Here { socket, bridge }, open, PRESENCE_EVERY).await;
}

async fn follow(here: &mut impl Station, mut open: watch::Receiver<bool>, every: Duration) {
    let mut listens = true;
    loop {
        if open.wait_for(|open| *open).await.is_err() {
            return std::future::pending().await;
        }
        let mut told = None;
        loop {
            // Resolve is not disturbed for a server that does not listen.
            if here.library_open().await && (listens || here.server_listens().await) {
                let now = seen(told.clone(), here.observe().await);
                if now.is_some() || told.is_some() {
                    listens = here.tell(now.clone()).await;
                    told = now;
                }
            }
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                _ = open.wait_for(|open| !*open) => break,
            }
        }
        if told.is_some() {
            here.tell(None).await;
        }
    }
}

/// The team's project that is open, by Resolve's identifier.
fn seen(before: Option<String>, observed: Result<Observation, BridgeError>) -> Option<String> {
    match observed {
        Ok(observation) if observation.database.is(&team_library()) => {
            observation.project.map(|project| project.id)
        }
        Ok(_) | Err(BridgeError::ResolveClosed) => None,
        // Resolve renders, or shows a dialog: the project did not close.
        Err(_) => before,
    }
}

/// This workstation.
struct Here {
    socket: PathBuf,
    /// Kept from one call to the next: it knows which Python works.
    bridge: Option<ScriptBridge>,
}

impl Here {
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

    async fn observe(&mut self) -> Result<Observation, BridgeError> {
        let failed = |error: String| BridgeError::Failed(error);
        let mut bridge = match self.bridge.take() {
            Some(bridge) => bridge,
            None => ScriptBridge::new().map_err(|error| failed(error.to_string()))?,
        };
        let (bridge, observed) = tokio::task::spawn_blocking(move || {
            let observed = bridge.observe(&Watch::default());
            (bridge, observed)
        })
        .await
        .map_err(|error| failed(error.to_string()))?;
        self.bridge = Some(bridge);
        observed
    }

    async fn tell(&mut self, resolve: Option<String>) -> bool {
        self.project(project::Request::Present { resolve }).await
    }
}

#[cfg(test)]
mod tests {
    use banc_resolve::fake::{FakeBridge, Fault};

    use super::*;

    const EVERY: Duration = Duration::from_millis(5);

    struct Fake {
        bridge: FakeBridge,
        library: bool,
        server: bool,
        told: Vec<Option<String>>,
        asked: usize,
    }

    impl Station for Fake {
        async fn library_open(&mut self) -> bool {
            self.library
        }

        async fn server_listens(&mut self) -> bool {
            self.asked += 1;
            self.server
        }

        async fn observe(&mut self) -> Result<Observation, BridgeError> {
            self.bridge.observe(&Watch::default())
        }

        async fn tell(&mut self, resolve: Option<String>) -> bool {
            self.told.push(resolve);
            self.server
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
            asked: 0,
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
        // Shared, but another team's.
        bridge.world.database.address = Some("192.168.1.10".to_owned());
        assert_eq!(look(film.clone(), &mut bridge), None);
        bridge.world.database = team_library();
        bridge.world.current_project = None;
        assert_eq!(look(film, &mut bridge), None);
    }
}
