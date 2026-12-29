//! What happened while nobody looked, told once by a notification of the
//! system: a render that ended, a file that two people changed, a card that
//! can be formatted, an export that was commented on.
//!
//! Nothing here looks for news by itself. The server calls this workstation,
//! the service repeats the call ([`Request::NextNews`]), and this asks what it
//! is about. What must not be told twice is written on the disk before it is
//! shown: a notification may be lost, and never comes back.
//!
//! A card is a special case. The server only knows that the depot seems to
//! have every file, and that is not enough to format it: `banc-agent ingest
//! --check --news` asks the depot for the proof.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use banc_platform::volume::is_present;
use banc_proto::local::{Position, Request, Response, WAIT_LIMIT};
use banc_proto::news::Event;
use banc_proto::project::{self, valid_name, INGESTS, INGEST_TOLD, LOCAL_DIR};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Notify};

use crate::consolidation::{read_json, write_json};
use crate::sync::{ask, Conflicts};
use crate::versions::is_synchronized;

/// `notifications.json`, for this user of this workstation.
const FILE: &str = "notifications.json";
/// After a refused or cut wait. An older agent refuses them all.
const WAIT_RETRY: Duration = Duration::from_secs(60);
/// A card nobody touched for this long is not looked at again.
const FORGOTTEN: Duration = Duration::from_secs(30 * 24 * 3600);

const RETRIES: &[Duration] = &[
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
];
/// How often a silent depot is asked again about the cards.
const MORE_LOOKS: u32 = 3;

/// Shorter in tests.
#[derive(Debug, Clone, Copy)]
pub struct Times {
    /// What happens within this time makes one notification.
    pub gather: Duration,
    /// Before asking again for news that could not be read.
    pub retries: &'static [Duration],
    /// Before looking at the cards, so that an open window goes first.
    pub settle: Duration,
    /// Between two looks at the cards. The depot may be called for each file
    /// of one.
    pub rest: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            gather: Duration::from_secs(3),
            retries: RETRIES,
            settle: Duration::from_secs(15),
            rest: Duration::from_secs(120),
        }
    }
}

/// Shows these events, which are never none.
pub type Say = Arc<dyn Fn(&[Event]) + Send + Sync>;

pub struct Settings {
    pub socket: PathBuf,
    pub volume: PathBuf,
    /// `banc-agent`.
    pub agent: PathBuf,
    /// Where this user's state is.
    pub dir: PathBuf,
    /// The tray icon keeps them until someone looks.
    pub conflicts: Conflicts,
    pub say: Say,
    pub times: Times,
}

/// For the rest of this program to say that something happened here.
#[derive(Debug, Clone)]
pub struct Teller(mpsc::UnboundedSender<Event>);

impl Teller {
    pub fn tell(&self, event: Event) {
        // Nobody listens any more: this program ends.
        let _ = self.0.send(event);
    }
}

pub fn channel() -> (Teller, mpsc::UnboundedReceiver<Event>) {
    let (send, receive) = mpsc::unbounded_channel();
    (Teller(send), receive)
}

/// Never ends. `told` is what this workstation noticed itself, in projects
/// named after their folder.
pub async fn run(settings: Settings, mut told: mpsc::UnboundedReceiver<Event>) {
    let settings = Arc::new(settings);
    let (teller, events) = channel();
    let called = Notify::new();
    let here = async {
        while let Some(event) = told.recv().await {
            if let Some(event) = with_title(&settings.socket, event).await {
                teller.tell(event);
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::join!(
        gather(&settings, events),
        here,
        listen(&settings, &teller, &called),
        cards(&settings, &teller, &called),
    );
}

/// Makes one notification of what happens together.
async fn gather(settings: &Settings, mut events: mpsc::UnboundedReceiver<Event>) {
    while let Some(first) = events.recv().await {
        let mut batch = vec![first];
        let end = tokio::time::Instant::now() + settings.times.gather;
        while let Ok(Some(event)) = tokio::time::timeout_at(end, events.recv()).await {
            batch.push(event);
        }
        let say = Arc::clone(&settings.say);
        // The system starts a program for it.
        let _ = tokio::task::spawn_blocking(move || say(&batch)).await;
    }
}

/// Waits for the calls of the server.
async fn listen(settings: &Settings, teller: &Teller, called: &Notify) {
    let mut position = None;
    loop {
        let Some((seen, call)) = next_call(&settings.socket, position).await else {
            continue;
        };
        position = Some(seen);
        if !call {
            continue;
        }
        called.notify_one();
        let mut pauses = settings.times.retries.iter();
        while let Err(error) = read_news(settings, teller).await {
            tracing::debug!("reading the news: {error:#}");
            let Some(pause) = pauses.next() else {
                // The next call, or the next connection, brings them.
                break;
            };
            tokio::time::sleep(*pause).await;
        }
    }
}

/// `None` after a failure, once it is time to ask again.
async fn next_call(socket: &Path, after: Option<Position>) -> Option<(Position, bool)> {
    let request = Request::NextNews { after };
    let answer = tokio::time::timeout(WAIT_LIMIT * 2, ask(socket, &request)).await;
    if let Ok(Ok(Response::Changes { position, projects })) = answer {
        return Some((position, projects.is_none()));
    }
    tokio::time::sleep(WAIT_RETRY).await;
    None
}

// ---------------------------------------------------------------- the news

/// The last news seen, of this machine in this team.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    server: String,
    machine: i64,
    seen: i64,
}

async fn read_news(settings: &Settings, teller: &Teller) -> anyhow::Result<()> {
    let Response::Status(status) = ask(&settings.socket, &Request::Status).await? else {
        anyhow::bail!("no status");
    };
    let Some(team) = status.enrollment else {
        return Ok(());
    };
    let file = settings.dir.join(FILE);
    let kept: Kept = read_json(&file);
    let known = (&kept.server, kept.machine) == (&team.server, team.machine_id);
    // The first time, what happened before is no news.
    let after = if known { kept.seen } else { i64::MAX };
    let Response::News { latest, news } = ask(&settings.socket, &Request::News { after }).await?
    else {
        anyhow::bail!("no news");
    };
    if known && latest == kept.seen {
        return Ok(());
    }
    let kept = Kept {
        server: team.server,
        machine: team.machine_id,
        seen: latest,
    };
    write_json(&file, &kept)?;
    for one in news.into_iter().filter(|one| known && one.id > after) {
        if let Event::Conflict { path, .. } = &one.event {
            settings.conflicts.add(vec![path.clone()]);
        }
        if concerns(&settings.volume, &one.event) {
            teller.tell(one.event);
        }
    }
    Ok(())
}

/// The server only knows that some content of the project is here, which
/// another project may have too. With its disk unplugged, nothing says that
/// the project is not here.
fn concerns(volume: &Path, event: &Event) -> bool {
    let Event::Comments { folder, .. } = event else {
        return true;
    };
    valid_name(folder) && (!is_present(volume) || is_synchronized(&volume.join(folder)))
}

/// The project as people know it, instead of its folder. The folder will do
/// if the server does not answer. `None` for a card of a project whose content
/// the admin deleted: the depot no longer has it.
async fn with_title(socket: &Path, mut event: Event) -> Option<Event> {
    let is_card = matches!(event, Event::CardSafe { .. });
    let (Event::RenderDone { project, .. }
    | Event::ReviewShown { project, .. }
    | Event::RenderOnProxies { project, .. }
    | Event::OriginalsStopped { project }
    | Event::CardSafe { project, .. }) = &mut event
    else {
        return Some(event);
    };
    let mut after = 0;
    loop {
        let request = Request::Project {
            request: project::Request::List {
                after,
                numbered: true,
            },
        };
        let Ok(Response::Project {
            reply: project::Reply::Projects { projects, .. },
        }) = ask(socket, &request).await
        else {
            return Some(event);
        };
        if projects.first().is_none_or(|first| first.id <= after) {
            return Some(event);
        }
        for found in projects {
            after = after.max(found.id);
            if found.name == *project {
                if found.erased && is_card {
                    return None;
                }
                if let Some(title) = found.title {
                    *project = title;
                }
                return Some(event);
            }
        }
    }
}

// --------------------------------------------------------------- the cards

/// Looks at the cards after a call, and a few times more if the depot does
/// not answer.
async fn cards(settings: &Arc<Settings>, teller: &Teller, called: &Notify) {
    let Times { settle, rest, .. } = settings.times;
    loop {
        called.notified().await;
        tokio::time::sleep(settle).await;
        let mut looks = 0;
        loop {
            let here = Arc::clone(settings);
            let looked = tokio::task::spawn_blocking(move || look(&here)).await;
            let Looked { safe, waiting } = looked.unwrap_or_default();
            for event in safe {
                if let Some(event) = with_title(&settings.socket, event).await {
                    teller.tell(event);
                }
            }
            // The calls of this time are kept for the next look.
            tokio::time::sleep(rest).await;
            if !waiting || looks == MORE_LOOKS {
                break;
            }
            looks += 1;
            tokio::select! {
                () = tokio::time::sleep(rest * 2_u32.pow(looks)) => {}
                () = called.notified() => looks = 0,
            }
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Looked {
    safe: Vec<Event>,
    /// The depot did not prove yet that it has all of a published card.
    waiting: bool,
}

#[derive(Deserialize)]
struct Answer {
    ingests: Vec<Card>,
}

/// What `banc-agent ingest --check --news` says of a card.
#[derive(Deserialize)]
struct Card {
    state: String,
    day: u16,
    camera: String,
    source: String,
    files: usize,
}

/// Every project with a card that nobody was told about.
fn look(settings: &Settings) -> Looked {
    let mut looked = Looked::default();
    if !is_present(&settings.volume) {
        return looked;
    }
    let folders = fs::read_dir(&settings.volume).into_iter().flatten();
    for folder in folders.flatten().map(|entry| entry.path()) {
        let name = folder.file_name().and_then(|name| name.to_str());
        let Some(name) = name.filter(|name| valid_name(name)) else {
            continue;
        };
        if !has_untold(&folder.join(LOCAL_DIR).join(INGESTS)) {
            continue;
        }
        for card in check(settings, name).unwrap_or_default() {
            if card.state == "safe" {
                looked.safe.push(Event::CardSafe {
                    project: name.to_owned(),
                    day: card.day,
                    camera: card.camera,
                    source: card.source,
                    files: card.files,
                });
            } else {
                looked.waiting = true;
            }
        }
    }
    looked
}

/// Reads the end of each recent report, and nothing more.
fn has_untold(reports: &Path) -> bool {
    let entries = fs::read_dir(reports).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "jsonl"))
        .any(|entry| {
            let modified = entry.metadata().and_then(|found| found.modified());
            let age = modified.map(|at| SystemTime::now().duration_since(at).unwrap_or_default());
            age.is_ok_and(|age| age < FORGOTTEN) && !is_told(&entry.path()).unwrap_or(false)
        })
}

fn is_told(report: &Path) -> std::io::Result<bool> {
    let mut file = File::open(report)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(64)))?;
    let mut end = Vec::new();
    file.read_to_end(&mut end)?;
    let last = end.rsplit(|byte| *byte == b'\n').next();
    Ok(last.is_some_and(|line| line.starts_with(INGEST_TOLD.as_bytes())))
}

fn check(settings: &Settings, name: &str) -> Option<Vec<Card>> {
    let mut command = Command::new(&settings.agent);
    command
        .arg("--socket")
        .arg(&settings.socket)
        .args(["ingest", "--check", "--news", "--volume"])
        .arg(&settings.volume)
        .args(["--", name])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    banc_platform::process::without_console(&mut command);
    // Whether the depot answers or not, this takes a few seconds at most.
    let output = command.output().ok()?.stdout;
    let line = output
        .split(|byte| *byte == b'\n')
        .find(|l| !l.is_empty())?;
    Some(serde_json::from_slice::<Answer>(line).ok()?.ingests)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn done(timeline: &str) -> Event {
        Event::RenderDone {
            project: "Film".to_owned(),
            timeline: timeline.to_owned(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_happens_together_is_one_notification() {
        let said: Arc<Mutex<Vec<usize>>> = Arc::default();
        let heard = said.clone();
        let settings = Settings {
            socket: "nowhere".into(),
            volume: "nowhere".into(),
            agent: "nowhere".into(),
            dir: "nowhere".into(),
            conflicts: Conflicts::default(),
            say: Arc::new(move |events| heard.lock().unwrap().push(events.len())),
            times: Times::default(),
        };
        let (teller, events) = channel();
        for number in 0..40 {
            teller.tell(done(&number.to_string()));
        }
        let later = async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            teller.tell(done("later"));
            drop(teller);
        };
        tokio::join!(gather(&settings, events), later);
        assert_eq!(*said.lock().unwrap(), [40, 1]);
    }

    #[test]
    fn the_comments_of_a_project_that_is_not_here_are_not_told() {
        let dir = tempfile::tempdir().unwrap();
        let volume = dir.path().join("volume");
        let comments = |folder: &str| Event::Comments {
            project: "Film".to_owned(),
            folder: folder.to_owned(),
            link: "Pub".to_owned(),
            count: 2,
        };
        // Its disk is unplugged: nobody knows.
        assert!(concerns(&volume, &comments("Film")));
        fs::create_dir_all(volume.join("Film/.banc")).unwrap();
        assert!(!concerns(&volume, &comments("Film")));
        fs::write(volume.join("Film/.banc/index.json"), "{}").unwrap();
        assert!(concerns(&volume, &comments("Film")));
        assert!(!concerns(&volume, &comments("Pub")));
        assert!(!concerns(&volume, &comments("../Film")));
        assert!(concerns(&volume, &done("Cut")));
    }

    #[test]
    fn a_card_already_told_is_not_looked_at_again() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_untold(&dir.path().join("nothing")));
        let report = dir.path().join("1.jsonl");
        fs::write(&report, "\n{\"type\":\"complete\",\"at\":1}").unwrap();
        assert!(has_untold(dir.path()));
        fs::write(
            &report,
            "\n{\"type\":\"complete\",\"at\":1}\n{\"type\":\"told\",\"at\":2}",
        )
        .unwrap();
        assert!(!has_untold(dir.path()));
        fs::write(dir.path().join("2.jsonl"), "").unwrap();
        assert!(has_untold(dir.path()));
    }
}
