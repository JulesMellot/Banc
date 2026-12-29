//! What the camera wrote in a clip reaches the team with a synchronization,
//! before the clip itself.

use super::*;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const CLIP: &[u8] = include_bytes!("export.mov");

impl Studio {
    /// The codecs that this workstation knows, for each clip.
    fn codecs(&self, who: usize) -> Vec<serde_json::Value> {
        let clips = std::fs::read(self.file(who, ".banc/clips.json")).unwrap_or_default();
        let clips: serde_json::Value = serde_json::from_slice(&clips).unwrap_or_default();
        let known = clips["known"].as_object().cloned().unwrap_or_default();
        known
            .values()
            .map(|clip| clip["facts"]["codec"].clone())
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_team_knows_a_clip_that_is_elsewhere() {
    let studio = Studio::open().await;
    studio.write(0, RUSH, CLIP);
    studio.write(0, "Rushes/D01/CamA/A002.mov", b"no movie at all");
    studio.write(0, "Exports/v1.mov", CLIP);
    let report = studio.sync(0, false).await;
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    let at_paul = studio.codecs(0);
    assert_eq!(at_paul.len(), 2, "the export is no rush: {at_paul:?}");
    assert_eq!(at_paul.iter().filter(|codec| codec.is_string()).count(), 1);

    studio.sync(1, false).await;
    assert!(!studio.file(1, RUSH).exists());
    assert_eq!(studio.codecs(1), at_paul);
    // Lost, it comes back.
    std::fs::remove_file(studio.file(1, ".banc/clips.json")).unwrap();
    studio.sync(1, false).await;
    assert_eq!(studio.codecs(1), at_paul);
    studio.close().await;
}
