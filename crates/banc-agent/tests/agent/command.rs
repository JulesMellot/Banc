//! The `banc` command as a person or a script runs it, against a real server
//! and a real agent.

use std::process::{Output, Stdio};

use super::*;

const MUSIC: &str = "Audio/a.wav";

/// How a command ended, and what it wrote.
struct Said {
    code: i32,
    out: String,
    err: String,
}

impl Studio {
    /// Runs `banc` as Paul or Léa, without a terminal.
    async fn banc(&self, who: usize, args: &[&str]) -> Said {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_banc"));
        command
            .arg("--socket")
            .arg(&self.agents[who].socket)
            .args(args)
            .env("BANC_AGENT_BIN", env!("CARGO_BIN_EXE_banc-agent"))
            .env("BANC_SESSION_BIN", "no-such-program")
            .stdin(Stdio::null());
        let output: Output = tokio::task::spawn_blocking(move || command.output().unwrap())
            .await
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Said {
            code: output.status.code().unwrap(),
            out: text(output.stdout),
            err: text(output.stderr),
        }
    }

    async fn on_project(&self, who: usize, args: &[&str]) -> Said {
        let volume = self.volume(who);
        let mut all = vec!["--volume", volume.to_str().unwrap()];
        all.extend(args);
        self.banc(who, &all).await
    }

    /// Long enough ago for Banc to believe that nobody writes to it.
    fn write_old(&self, who: usize, path: &str, content: &[u8]) {
        self.write(who, path, content);
        let file = std::fs::File::options()
            .write(true)
            .open(self.file(who, path))
            .unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        file.set_modified(old).unwrap();
    }
}

impl Said {
    fn has(&self, code: i32, part: &str) {
        let Self {
            code: got,
            out,
            err,
        } = self;
        assert_eq!(*got, code, "{out}\n{err}");
        assert!(
            out.contains(part) || err.contains(part),
            "{part}: {out}\n{err}"
        );
    }

    fn json(&self) -> serde_json::Value {
        assert_eq!(self.code, 0, "{}\n{}", self.out, self.err);
        let last = self.out.lines().last().unwrap();
        serde_json::from_str(&self.out)
            .or_else(|_| serde_json::from_str(last))
            .unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_project_from_one_terminal_to_the_other() {
    let studio = Studio::open().await;
    let status = studio.banc(0, &["status"]).await;
    status.has(0, "connected to ");
    let status = studio.banc(0, &["status", "--json"]).await.json();
    assert_eq!(status["service"]["enrollment"]["connection"], "connected");

    studio
        .banc(0, &["new", "Pub"])
        .await
        .has(0, "\"Pub\" is created");
    studio
        .banc(0, &["new", "Pub"])
        .await
        .has(1, "already has this name");
    studio.banc(1, &["projects"]).await.has(0, "Pub");
    let projects = studio.banc(1, &["projects", "--json"]).await.json();
    assert_eq!(projects["projects"].as_array().unwrap().len(), 2);
    studio
        .banc(1, &["who"])
        .await
        .has(0, "Nobody has a project open");
    studio
        .on_project(1, &["sync", "Fil"])
        .await
        .has(1, "banc projects");

    studio.write_old(0, MUSIC, b"music");
    studio
        .on_project(0, &["media", "Film"])
        .await
        .has(0, "1 file to send");
    studio
        .on_project(0, &["sync", "Film"])
        .await
        .has(0, "1 file sent, 0 received");
    studio
        .on_project(1, &["sync", "Film"])
        .await
        .has(0, "0 files sent, 1 received");
    assert_eq!(studio.read(1, MUSIC), b"music");
    let media = studio
        .on_project(1, &["media", "Film", "--json"])
        .await
        .json();
    assert_eq!(media["media"]["groups"][0]["here"]["files"], 1);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn nothing_is_deleted_without_an_agreement() {
    let studio = Studio::open().await;
    studio.write_old(0, MUSIC, b"music");
    studio
        .on_project(0, &["sync", "Film"])
        .await
        .has(0, "1 file sent");
    studio.wait_depot(1).await;

    // Nobody is there to answer.
    for args in [&["free", "Film"][..], &["free", "Film", "--json"]] {
        let said = studio.on_project(0, args).await;
        said.has(3, "Add --yes to agree");
        said.has(3, MUSIC);
        assert_eq!(studio.read(0, MUSIC), b"music");
    }
    let said = studio.on_project(0, &["free", "Film", "--yes"]).await;
    // Refused while Resolve is open on the machine that runs the tests.
    if banc_platform::machine::resolve_state() == Some(false) {
        said.has(0, "1 file deleted here");
        assert!(!studio.file(0, MUSIC).exists());
        studio
            .on_project(0, &["free", "Film"])
            .await
            .has(0, "Nothing can be deleted here");
        studio
            .on_project(0, &["sync", "Film", "--freed"])
            .await
            .has(0, "1 received");
        assert_eq!(studio.read(0, MUSIC), b"music");
    }
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_card_until_it_can_be_formatted() {
    let studio = Studio::open().await;
    let card = studio.dir.path().join("card");
    std::fs::create_dir_all(card.join("CLIP")).unwrap();
    std::fs::write(card.join("CLIP/A001.mov"), b"a clip").unwrap();
    let card = card.to_str().unwrap();
    let ingest = ["ingest", "Film", card, "--day", "3", "--camera", "a"];

    studio
        .on_project(0, &["cards", "Film"])
        .await
        .has(0, "No card");
    let plan = studio
        .on_project(0, &[&ingest[..], &["--plan"]].concat())
        .await;
    plan.has(0, "This card goes to Rushes/D03/CamA/Carte01.");
    assert!(!studio.file(0, "Rushes/D03/CamA/Carte01").exists());
    studio
        .on_project(0, &ingest)
        .await
        .has(0, "copied and verified");
    assert_eq!(
        studio.read(0, "Rushes/D03/CamA/Carte01/CLIP/A001.mov"),
        b"a clip"
    );
    studio.wait_depot(1).await;
    let said = studio.on_project(0, &["cards", "Film"]).await;
    said.has(0, "SAFE, it can be formatted");
    studio
        .on_project(0, &ingest)
        .await
        .has(0, "seems to be in Rushes/D03/CamA/Carte01 already");
    let nowhere = [
        "ingest",
        "Film",
        "/no/such/card",
        "--day",
        "3",
        "--camera",
        "a",
    ];
    assert_eq!(studio.on_project(0, &nowhere).await.code, 1);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_folder_is_sorted_once_agreed() {
    let studio = Studio::open().await;
    let dropped = studio.dir.path().join("Jour 2");
    for (path, content) in [
        ("CamB/PRIVATE/M4ROOT/CLIP/C0001.MP4", &b"a clip"[..]),
        ("Musiques/theme.wav", b"music"),
        ("logo.png", b"image"),
        ("notes.xyz", b"unknown"),
    ] {
        let path = dropped.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let add = ["add", "Film", dropped.to_str().unwrap()];
    let clip = "Rushes/D02/CamB/Carte01/PRIVATE/M4ROOT/CLIP/C0001.MP4";
    let music = "Audio/Jour 2/Musiques/theme.wav";

    let said = studio
        .on_project(0, &[&add[..], &["--plan"]].concat())
        .await;
    said.has(0, "Rushes/D02/CamB/Carte01");
    said.has(0, "files that Banc does not know");
    // Nobody is there to answer.
    studio.on_project(0, &add).await.has(3, "--yes");
    assert!(!studio.file(0, clip).exists());
    assert!(!studio.file(0, music).exists());

    let agreed = [&add[..], &["--yes"]].concat();
    studio
        .on_project(0, &agreed)
        .await
        .has(0, "copied and verified");
    assert_eq!(studio.read(0, clip), b"a clip");
    assert_eq!(studio.read(0, music), b"music");
    assert_eq!(studio.read(0, "Graphics/Jour 2/logo.png"), b"image");
    // The other workstation gets what is not a rush by itself.
    studio.on_project(1, &["sync", "Film"]).await;
    assert_eq!(studio.read(1, music), b"music");
    studio.wait_depot(3).await;
    studio
        .on_project(0, &["cards", "Film"])
        .await
        .has(0, "SAFE, it can be formatted");

    // The same again writes nothing twice, and nothing is left to resume.
    studio.on_project(0, &agreed).await.has(0, "");
    assert!(!studio.file(0, "Rushes/D02/CamB/Carte02").exists());
    assert!(!studio.file(0, "Audio/Jour 2/Musiques/theme 2.wav").exists());
    assert_eq!(
        studio
            .on_project(0, &["add", "Film", "--resume"])
            .await
            .code,
        1
    );
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_machine_joins_and_reports() {
    let studio = Studio::open().await;
    let new = Agent::start(&studio.dir.path().join("new"));
    new.ask(&Request::Status).await;
    let invite = studio.server.invite_for(9, MachineRole::Workstation);
    // What an admin sends. `banc://` links stay tested by the other tests.
    let link = invite.page_link("https://example.github.io/Banc/");
    let socket = new.socket.to_str().unwrap().to_owned();
    // The last --socket wins.
    let banc = |args: &[&str]| {
        let args: Vec<String> = ["--socket", &socket]
            .iter()
            .chain(args)
            .map(|arg| (*arg).to_owned())
            .collect();
        let studio = &studio;
        async move {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            studio.banc(0, &args).await
        }
    };
    banc(&["status"]).await.has(0, "none yet");
    banc(&["doctor"]).await.has(1, "FAIL  Team");
    banc(&["enroll", "banc://join?nothing"])
        .await
        .has(1, "not a valid invitation");
    banc(&["enroll", &link, "--name", "PC-NEW"])
        .await
        .has(0, "joined the team as \"PC-NEW\"");
    banc(&["enroll", &link]).await.has(1, "already in a team");
    // This build of the tests has the version of no release.
    banc(&["update", "--yes"])
        .await
        .has(1, "does not update itself");

    let logs = studio.dir.path().join("logs");
    std::fs::create_dir(&logs).unwrap();
    let line = format!(
        "2026-12-24T10:00:00.000000Z  INFO banc_agent: got {link} {}\n",
        invite.link()
    );
    std::fs::write(logs.join("banc-agent.2026-12-24.log"), line).unwrap();
    let logs = logs.to_str().unwrap();
    banc(&["logs", "--log-dir", logs])
        .await
        .has(0, "service 2026-12-24T10");
    let report = studio.dir.path().join("report.txt");
    let ask = [
        "report",
        "--log-dir",
        logs,
        "--output",
        report.to_str().unwrap(),
    ];
    banc(&ask).await.has(0, "report.txt");
    let text = std::fs::read_to_string(&report).unwrap();
    for part in [
        "==== doctor",
        "\"PC-NEW\"",
        "banc_agent: got https://example.github.io/Banc/#[removed] banc://[removed]",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let token = InviteToken::from_bytes([9; 32]).to_string();
    assert!(!text.contains(&token[..8]), "{text}");
    banc(&ask).await.has(1, "creating");
    new.stop().await;
    studio.close().await;
}

#[test]
fn a_mistake_is_not_a_failure() {
    let run = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_banc"));
        command.args(args).stdin(Stdio::null()).output().unwrap()
    };
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["free"]).status.code(), Some(2));
    let help = run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("never makes another machine"));
    let nobody = ["--socket", "/no/such/socket"];
    for command in ["status", "who", "update"] {
        let output = run(&[&nobody[..], &[command]].concat());
        assert_eq!(output.status.code(), Some(1), "{command}");
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.contains("does not answer"), "{command}: {said}");
    }
    assert_eq!(
        run(&["bridge-check"]).status.code(),
        Some(3),
        "nobody agreed"
    );
}
