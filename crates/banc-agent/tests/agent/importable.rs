//! What Resolve can receive from each workstation, with a real server that
//! remembers what it already has.

use banc_agent::project::importable::{self, Importable};
use banc_proto::project as wire;

use super::*;

const RUSH: &str = "Rushes/Drone/A001.mov";
const MUSIC: &str = "Audio/theme.wav";

impl Studio {
    pub(super) async fn importable(&self, who: usize) -> Importable {
        let volume = self.volume(who);
        let socket = &self.agents[who].socket;
        importable::look(socket, &volume, &self.project)
            .await
            .unwrap()
    }

    /// The files that no clip ever had, seen from a workstation.
    pub(super) async fn fresh(&self, who: usize) -> Vec<String> {
        let units = self.importable(who).await.units.into_iter();
        units.flat_map(|unit| unit.fresh).collect()
    }

    async fn note(&self, who: usize, path: &str) {
        let request = wire::Request::InResolve {
            project: self.project.id,
            paths: vec![path.to_owned()],
        };
        match self.agents[who].ask(&Request::Project { request }).await {
            Response::Project { reply } => assert_eq!(reply, wire::Reply::Noted),
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_that_the_team_imported_is_fresh_nowhere() {
    let studio = Studio::open().await;
    studio.write(0, RUSH, b"rush");
    studio.write(0, MUSIC, b"music");
    assert_eq!(studio.fresh(0).await, [""; 0], "nobody else has them yet");
    studio.sync(0, false).await;
    assert_eq!(studio.fresh(0).await, [MUSIC, RUSH]);

    studio.sync(1, false).await;
    let at_lea = studio.importable(1).await;
    assert_eq!(at_lea.units[0].fresh, [MUSIC]);
    assert_eq!(at_lea.elsewhere, ["Rushes/Drone"]);

    // The drawings of a review only come with their timeline.
    let drawing = "Graphics/Banc review/comment-4-1920x1080.png";
    studio.write(0, drawing, b"drawing");
    studio.write(0, "Graphics/Banc review/logo.png", b"logo");
    studio.sync(0, false).await;
    let logo = "Graphics/Banc review/logo.png";
    assert_eq!(studio.fresh(0).await, [MUSIC, logo, RUSH]);
    studio.note(0, logo).await;

    studio.note(1, MUSIC).await;
    assert_eq!(studio.fresh(0).await, [RUSH]);
    // Changed since, here only.
    studio.write(0, RUSH, b"damaged");
    assert_eq!(studio.fresh(0).await, [""; 0]);
    studio.close().await;
}
