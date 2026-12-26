//! The numbered folders of a project, and the exports of an older one that
//! went to the folder next to theirs.

use banc_agent::project::refile;

use super::*;

const RUSH: &str = "01_RUSHES/D01/CAM_A/CARD_01/A001.mov";
const EXPORT: &str = "05_EXPORTS/v1.mov";
const MUSIC: &str = "02_AUDIO/MUSIC/theme.wav";

impl Studio {
    pub(super) async fn open_numbered() -> Self {
        let mut studio = Self::open().await;
        let db = studio.server.running.state.db();
        db.execute("UPDATE projects SET layout = 'numbered'", [])
            .unwrap();
        drop(db);
        studio.project.layout = Layout::Numbered;
        studio
    }

    /// The files that the team has, and those that are retired.
    fn paths(&self) -> Vec<(String, bool)> {
        let db = self.server.running.state.db();
        let mut query = db
            .prepare("SELECT path, retired_at IS NOT NULL FROM project_files ORDER BY path")
            .unwrap();
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_numbered_project_has_its_folders_and_the_same_rules() {
    let studio = Studio::open_numbered().await;
    studio.sync(0, false).await;
    for folder in Layout::Numbered.created() {
        assert!(studio.file(0, folder).is_dir(), "{folder}");
    }
    assert!(!studio.file(0, "Rushes").exists());
    assert!(studio.paths().is_empty(), "each machine makes its folders");
    for path in [RUSH, EXPORT, MUSIC] {
        studio.write(0, path, path.as_bytes());
    }
    studio.sync(0, false).await;
    studio.wait_depot(3).await;
    studio.sync(1, false).await;
    assert_eq!(studio.read(1, MUSIC), MUSIC.as_bytes());
    // On demand, as in every project.
    assert!(!studio.file(1, RUSH).exists() && !studio.file(1, EXPORT).exists());
    assert_eq!(studio.read(1, ".banc/layout"), b"numbered");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn misplaced_exports_go_to_the_folder_of_the_exports() {
    let studio = Studio::open().await;
    studio.write(0, "Export/v1.mov", b"first");
    studio.sync(0, false).await;
    studio.wait_depot(1).await;
    let paul = &studio.agents[0].socket;
    let moved = refile::refile(paul, &studio.volume(0), &studio.project)
        .await
        .unwrap();
    assert_eq!(moved.len(), 1);
    let expected = [("Export/v1.mov", true), ("Exports/v1.mov", false)];
    assert_eq!(
        studio.paths(),
        expected.map(|(path, retired)| (path.to_owned(), retired))
    );
    // Nothing of the disk went away, and a second time changes nothing.
    assert_eq!(studio.read(0, "Export/v1.mov"), b"first");
    studio.sync(0, false).await;
    let again = refile::refile(paul, &studio.volume(0), &studio.project).await;
    assert!(again.unwrap().is_empty());
    assert_eq!(studio.paths().len(), 2);
    studio.close().await;
}
