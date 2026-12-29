//! What the window draws of a project, without a synchronization.

use banc_agent::project::media::{self, Amount, Media};

use super::*;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
const MUSIC: &str = "Audio/a.wav";

impl Studio {
    async fn media(&self, who: usize) -> Media {
        let volume = self.volume(who);
        let socket = &self.agents[who].socket;
        media::look(socket, &volume, &self.project).await.unwrap()
    }
}

fn amount(files: u64, bytes: u64) -> Amount {
    Amount { files, bytes }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_look_says_what_is_where_and_changes_nothing() {
    let studio = Studio::open().await;
    studio.write(0, RUSH, b"rushes");
    studio.write(0, PROXY, b"pro");
    studio.write(0, MUSIC, b"music");
    assert_eq!(studio.media(0).await.to_send, amount(3, 14));
    studio.sync(0, false).await;
    let at_paul = studio.media(0).await;
    assert_eq!(at_paul.to_send, Amount::default());
    assert!(at_paul.groups.iter().all(|group| group.away.files == 0));

    // Léa never had this project.
    let at_lea = studio.media(1).await;
    assert_eq!(
        at_lea.to_receive,
        amount(2, 8),
        "the rush waits for a request"
    );
    assert!(at_lea.groups.iter().all(|group| group.here.files == 0));
    let root = studio.volume(1).join(&studio.project.name);
    assert!(!root.exists(), "looking creates nothing");

    studio.sync(1, false).await;
    let at_lea = studio.media(1).await;
    assert_eq!(at_lea.to_receive, Amount::default());
    let away: u64 = at_lea.groups.iter().map(|group| group.away.bytes).sum();
    assert_eq!(away, 6);
    studio.close().await;
}
