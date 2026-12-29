//! What a person says of a clip goes to the team, with or without a network
//! at that moment.

use banc_agent::project::{find, find_or_here, notes};
use banc_proto::note::ClipNote;

use super::*;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";

fn said(good: bool, text: &str) -> ClipNote {
    ClipNote {
        good,
        text: text.to_owned(),
    }
}

impl Studio {
    /// What this workstation knows of the only clip.
    async fn clip(&self, who: usize) -> find::Clip {
        let socket = &self.agents[who].socket;
        let found = find::look(socket, &self.volume(who), &self.project, "").await;
        found.unwrap().remove(0)
    }

    async fn say(&self, who: usize, path: &str, note: ClipNote) -> bool {
        let socket = &self.agents[who].socket;
        let path = path.to_owned();
        let sent = notes::write(socket, &self.volume(who), &self.project, path, note).await;
        sent.unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_note_waits_for_the_network_and_reaches_the_team() {
    let studio = Studio::open().await;
    studio.sync(0, false).await;
    studio.write(0, RUSH, b"rush");

    // No answer: it is written all the same, and shown here.
    let nobody = studio.volume(0).join("no.sock");
    let volume = studio.volume(0);
    let here = find_or_here(&nobody, &volume, "Film").await.unwrap();
    for (good, text) in [(true, "la bon"), (true, "la bonne")] {
        let note = said(good, text);
        let sent = notes::write(&nobody, &volume, &here, RUSH.to_owned(), note).await;
        assert!(!sent.unwrap());
    }
    let shown = find::look(&nobody, &volume, &here, "BONNE").await.unwrap();
    assert_eq!((shown[0].good, &*shown[0].note), (true, "la bonne"));

    studio.sync(0, false).await;
    let waiting = std::fs::read_dir(studio.file(0, ".banc/notes")).unwrap();
    assert_eq!(waiting.count(), 0, "it left with the synchronization");
    studio.sync(1, false).await;
    assert!(!studio.file(1, RUSH).exists());
    assert_eq!(studio.clip(1).await.note, "la bonne");

    // From one who has it to one who changes it, by the place of the proxy.
    let proxy = "Rushes/D01/CamA/Proxy/A001.mp4";
    assert!(studio.say(1, proxy, said(false, "")).await);
    let clip = studio.clip(0).await;
    assert_eq!((clip.good, &*clip.note), (false, ""));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_note_goes_without_the_folder_of_the_project() {
    let studio = Studio::open().await;
    studio.write(0, RUSH, b"rush");
    studio.sync(0, false).await;
    assert!(studio.say(1, RUSH, said(true, "vue d'ici")).await);
    assert!(!studio.volume(1).join("Film").exists());
    assert_eq!(studio.clip(0).await.note, "vue d'ici");
    let nobody = studio.volume(1).join("no.sock");
    let lost = find_or_here(&nobody, &studio.volume(1), "Film").await;
    assert!(lost.is_err(), "nothing here says what it is");
    studio.close().await;
}
