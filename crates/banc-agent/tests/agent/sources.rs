//! One file from several machines, over real connections.

use super::*;
use banc_agent::files::{fetch, publish};

const SIZE: usize = 96 * 1024 * 1024 + 11;

/// Two sources and a reader. The file is on the first two.
struct Team {
    server: Server,
    dir: tempfile::TempDir,
    sources: Vec<Agent>,
    /// Taken to stop it.
    reader: Option<Agent>,
    hash: banc_blobs::Hash,
    data: Vec<u8>,
}

impl Team {
    async fn open(size: usize) -> Self {
        let server = Server::start().await;
        let dir = tempfile::tempdir().unwrap();
        let mut agents = Vec::new();
        for i in 0..3u8 {
            let agent = Agent::start(&dir.path().join(i.to_string()));
            let answer = agent.ask(&enroll_link(&server.invite(i + 1))).await;
            assert!(matches!(answer, Response::Status(_)), "{answer:?}");
            agent.wait_connection(Connection::Connected).await;
            agents.push(agent);
        }
        let reader = agents.pop();
        let data: Vec<u8> = (0..size).map(|i| (i * 31 + i / 997) as u8).collect();
        let file = dir.path().join("rush.mov");
        std::fs::write(&file, &data).unwrap();
        let mut hash = None;
        for source in &agents {
            hash = Some(publish(&source.socket, &file).await.unwrap());
        }
        Self {
            server,
            dir,
            sources: agents,
            reader,
            hash: hash.unwrap(),
            data,
        }
    }

    fn socket(&self) -> PathBuf {
        self.reader.as_ref().unwrap().socket.clone()
    }

    /// The unfinished download of the reader, once it is there.
    fn partial(&self) -> Option<PathBuf> {
        let identities = std::fs::read_dir(self.dir.path().join("2/state/identities")).ok()?;
        let name = format!("store/partial/{}.data", self.hash);
        identities
            .flatten()
            .map(|identity| identity.path().join(&name))
            .find(|path| path.exists())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_from_two_sources_survives_the_loss_of_one() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let mut team = Team::open(SIZE).await;
        let wanted = team.dir.path().join("received.mov");
        let download = tokio::spawn({
            let (socket, hash, wanted) = (team.socket(), team.hash, wanted.clone());
            async move { fetch(&socket, hash, &wanted).await }
        });
        // One source writes from the start and the other one from the
        // middle: a file long at once has both at work.
        while team.partial().map_or(0, |path| size_of(&path)) <= SIZE as u64 / 2 {
            assert!(!download.is_finished(), "too fast to lose a source");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        team.sources.pop().unwrap().stop().await;
        assert!(team.partial().is_some(), "lost after the end");
        download.await.unwrap().unwrap();
        assert!(std::fs::read(&wanted).unwrap() == team.data);

        for agent in team.sources {
            agent.stop().await;
        }
        team.reader.take().unwrap().stop().await;
        team.server.running.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

/// The reader stops in the middle, then only one source is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_download_from_two_sources_resumes_after_a_restart() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let mut team = Team::open(2 * SIZE).await;
        let wanted = team.dir.path().join("received.mov");
        let download = tokio::spawn({
            let (socket, hash, wanted) = (team.socket(), team.hash, wanted.clone());
            async move { fetch(&socket, hash, &wanted).await }
        });
        // Its progress is on the disk after 64 MB.
        while !team
            .partial()
            .is_some_and(|path| path.with_extension("json").exists())
        {
            assert!(!download.is_finished(), "too fast to be stopped");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        // Both sources first: an agent that stops leaves its requests two
        // seconds, enough to receive the rest.
        let (two, one) = (team.sources.pop().unwrap(), team.sources.pop().unwrap());
        tokio::join!(one.stop(), two.stop());
        team.reader.take().unwrap().stop().await;
        assert!(download.await.unwrap().is_err());
        assert!(team.partial().is_some(), "stopped after the end");

        let source = Agent::start(&team.dir.path().join("0"));
        source.wait_connection(Connection::Connected).await;
        let reader = Agent::start(&team.dir.path().join("2"));
        reader.wait_connection(Connection::Connected).await;
        fetch(&reader.socket, team.hash, &wanted).await.unwrap();
        assert!(std::fs::read(&wanted).unwrap() == team.data);

        source.stop().await;
        reader.stop().await;
        team.server.running.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}
