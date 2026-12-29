//! `banc-session existing`: brings in a Resolve project that was begun
//! without Banc, from the `.drp` that a person exported. Creates the project
//! of the team, imports the file as a new project of the shared library and
//! links the two; then [`banc_session::existing`] takes care of its files.
//!
//! The first project is never opened, changed nor linked: Banc only has the
//! `.drp`, and works on its copy. Every step is written before it is taken,
//! so that the same command after a cut makes no second project.

use std::collections::BTreeMap;
use std::io::Read;

use banc_proto::folders::Layout;
use banc_session::existing::{self as files, Answer, Choice, Memory, Scene, Stage};
use banc_session::versions::Workstation;

use super::*;

/// Largest beginning of a `.drp`'s description to read.
const DESCRIPTION: u64 = 256 * 1024;
/// Largest choice on standard input.
const MAX_CHOICE: u64 = 64 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Start {
        file: PathBuf,
    },
    Look {
        search: Option<PathBuf>,
    },
    /// The choice comes on standard input.
    Bring,
    Continue,
    Status,
    Close,
}

// ------------------------------------------------------------------ the file

/// A `.drp` before anything is done with it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Drp {
    file: PathBuf,
    hash: Hash,
    /// The version of Resolve that exported it, if it says so.
    version: Option<String>,
}

impl Drp {
    /// A `.drp` is a zip as far as anyone knows. One that is another thing is
    /// left to Resolve, one that is a damaged zip is not.
    fn read(file: &Path) -> Result<Self, State> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let gone = || blocked_by("existing_no_file", name.clone());
        let damaged = || blocked_by("existing_damaged", name.clone());
        let mut opened = fs::File::open(file).map_err(|_| gone())?;
        let size = opened.metadata().map_err(|_| gone())?;
        if !size.is_file() {
            return Err(gone());
        }
        let mut start = Vec::new();
        let read = Read::by_ref(&mut opened).take(2).read_to_end(&mut start);
        if read.is_err() || start.is_empty() {
            return Err(damaged());
        }
        let version = if start == b"PK" {
            look_inside(file).map_err(|_| damaged())?
        } else {
            None
        };
        let hash = hash_of(file).map_err(|_| damaged())?;
        Ok(Self {
            file: file.to_owned(),
            hash,
            version,
        })
    }

    /// Resolve does not open the project of a later version.
    fn is_newer_than(&self, installed: &str) -> bool {
        let numbers = |version: &str| {
            let mut parts = version.split('.').map(|part| part.parse::<u32>().ok());
            Some((parts.next()??, parts.next().flatten().unwrap_or(0)))
        };
        let version = self.version.as_deref().and_then(numbers);
        version
            .zip(numbers(installed))
            .is_some_and(|(file, here)| file > here)
    }
}

fn hash_of(file: &Path) -> io::Result<Hash> {
    // A project without its media: a few megabytes.
    Ok(Hash::of(&fs::read(file)?))
}

/// Reads every part, which compares its checksum. Gives the version of
/// Resolve.
fn look_inside(file: &Path) -> zip::result::ZipResult<Option<String>> {
    let mut archive = zip::ZipArchive::new(fs::File::open(file)?)?;
    let mut version = None;
    for index in 0..archive.len() {
        let mut part = archive.by_index(index)?;
        if part.name()?.rsplit('/').next() == Some("project.xml") {
            let mut start = Vec::new();
            Read::by_ref(&mut part)
                .take(DESCRIPTION)
                .read_to_end(&mut start)?;
            version = version_in(&String::from_utf8_lossy(&start));
        }
        io::copy(&mut part, &mut io::sink())?;
    }
    Ok(version)
}

/// `<... DbAppVer="21.0.1" ...>`
fn version_in(description: &str) -> Option<String> {
    let (_, rest) = description.split_once("DbAppVer=\"")?;
    let (version, _) = rest.split_once('"')?;
    let is_version = version.starts_with(|c: char| c.is_ascii_digit())
        && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    is_version.then(|| version.to_owned())
}

/// The file being brought in, for [`enter`].
pub(super) struct Adopted {
    /// Of the project.
    folder: PathBuf,
    memory: Memory,
}

impl Adopted {
    fn save(&self) -> Result<(), State> {
        let saved = self.memory.save(&self.folder);
        saved.map_err(|_| blocked_by("error", "project_disk"))
    }

    /// Keeps the file in the project: the first one may be on a disk that
    /// leaves. Another file is only taken as long as no project came from the
    /// first one.
    fn keep(&mut self, drp: &Drp) -> Result<(), State> {
        if self.memory.drp == Some(drp.hash) {
            return Ok(());
        }
        if self.memory.imported || self.memory.stage != Stage::Importing {
            return Err(blocked_by("existing_other_file", &self.memory.file));
        }
        let disk = |_: io::Error| blocked_by("error", "project_disk");
        let kept = files::folder_of(&self.folder).join(files::ORIGINAL);
        let temporary = kept.with_extension("tmp");
        fs::copy(&drp.file, &temporary).map_err(disk)?;
        if hash_of(&temporary).map_err(disk)? != drp.hash {
            let _ = fs::remove_file(&temporary);
            return Err(disk(io::ErrorKind::InvalidData.into()));
        }
        fs::rename(&temporary, &kept).map_err(disk)?;
        self.memory.drp = Some(drp.hash);
        let name = drp.file.file_name().unwrap_or_default();
        self.memory.file = name.to_string_lossy().into_owned();
        self.save()
    }

    /// A new project of the library, under its provisional name. If one has
    /// this name already, an import that was cut made it.
    pub(super) fn import(
        &mut self,
        here: &mut impl Station,
        provisional: &str,
    ) -> Result<(), State> {
        // Written first: Resolve may do it, and this program not hear of it.
        self.memory.imported = true;
        self.save()?;
        let imported = here.bridge().import(&Import {
            library: library::wanted(),
            file: files::folder_of(&self.folder).join(files::ORIGINAL),
            names: vec![provisional.to_owned()],
        });
        let refused = match imported.map_err(|error| failed(&error))? {
            Imported::Imported { name } if name == provisional => return Ok(()),
            Imported::NoName => return Ok(()),
            Imported::OtherLibrary => blocked("library_not_selected"),
            // Under a name that Banc did not choose, it could not be found
            // again.
            Imported::Imported { name } => blocked_by("existing_other_name", name),
            Imported::NotImported => blocked_by("existing_not_imported", &self.memory.file),
        };
        self.memory.imported = false;
        self.save()?;
        Err(refused)
    }
}

// --------------------------------------------------------------- the project

/// The projects that this workstation is creating for a `.drp`, by name in
/// lower case. Without this, a cut before the first synchronization would
/// make a project of our own look like someone else's.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Wishes {
    #[serde(flatten)]
    all: BTreeMap<String, Wish>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Wish {
    /// Once the server answered.
    uid: Option<String>,
}

impl Wishes {
    fn load(file: &Path) -> Self {
        let json = fs::read(file).unwrap_or_default();
        serde_json::from_slice(&json).unwrap_or_default()
    }

    fn save(&self, file: &Path) -> Result<(), State> {
        let write = || {
            if let Some(dir) = file.parent() {
                fs::create_dir_all(dir)?;
            }
            let temporary = file.with_extension("tmp");
            fs::write(&temporary, serde_json::to_vec(self)?)?;
            fs::rename(temporary, file)
        };
        write().map_err(|_| blocked_by("error", "project_disk"))
    }

    /// Whether this project of the team is one that was being created here.
    /// If nobody heard the answer of the server, an empty one is: whose it is
    /// in Resolve is settled there.
    fn is_ours(&self, project: &Project) -> bool {
        self.all
            .get(&project.name.to_lowercase())
            .is_some_and(|wish| match &wish.uid {
                Some(uid) => *uid == project.uid,
                None => project.files == 0,
            })
    }
}

/// The project of the team, created if a person gives a file for it. Resolve
/// is on the shared library before: nothing is created for a workstation that
/// cannot go on.
fn project_for(
    here: &mut impl Station,
    name: &str,
    drp: Option<&Drp>,
    wishes_file: &Path,
    agreed: bool,
    say: &mut dyn FnMut(State),
) -> Result<Project, State> {
    let found = here.find(name);
    let Some(drp) = drp else {
        return found.map_err(|code| blocked_by("error", code));
    };
    let status = gate(here)?;
    let installed = status.inventory.resolve.map(|found| found.version);
    if installed.is_some_and(|installed| drp.is_newer_than(&installed)) {
        let version = drp.version.clone().unwrap_or_default();
        return Err(blocked_by("existing_newer", version));
    }
    let mut wishes = Wishes::load(wishes_file);
    match found {
        Ok(project) if wishes.is_ours(&project) => return Ok(project),
        Ok(project) => return Err(blocked_by("existing_name_taken", project.name)),
        Err(code) if code == "project_unknown" => {}
        Err(code) => return Err(blocked_by("error", code)),
    }
    if !valid_name(name) {
        return Err(blocked_by("error", "bad_name"));
    }
    reach_library(here, agreed, say)?;
    let key = name.to_lowercase();
    wishes.all.insert(key.clone(), Wish::default());
    wishes.save(wishes_file)?;
    let request = project::Request::Create {
        name: name.to_owned(),
        template: None,
        layout: Layout::Numbered,
    };
    match here.server(request) {
        Ok(Reply::Created { project }) if valid_name(&project.name) => {
            let uid = Some(project.uid.clone());
            wishes.all.insert(key, Wish { uid });
            wishes.save(wishes_file)?;
            tracing::info!(name: "existing_project_started", number = project.id, "project {} created for a project begun without Banc", project.id);
            Ok(project)
        }
        Ok(_) => Err(blocked_by("error", "bad_request")),
        Err(code) if matches!(&*code, "project_name_taken" | "bad_name") => {
            // Someone was faster.
            wishes.all.remove(&key);
            wishes.save(wishes_file)?;
            Err(if code == "bad_name" {
                blocked_by("error", code)
            } else {
                blocked_by("existing_name_taken", name)
            })
        }
        Err(code) => Err(blocked_by("error", code)),
    }
}

/// The copy of the project, open in Resolve and linked, with its folder. The
/// error is what blocks.
pub(super) fn prepare(
    here: &mut impl Station,
    name: &str,
    file: Option<&Path>,
    wishes_file: &Path,
    agreed: bool,
    say: &mut dyn FnMut(State),
) -> Result<(PathBuf, String), State> {
    let drp = file.map(Drp::read).transpose()?;
    gate(here)?;
    let project = project_for(here, name, drp.as_ref(), wishes_file, agreed, say)?;
    let folder = synchronize(here, &project.name, false, say)?.folder;
    let mut adopted = Adopted {
        memory: Memory::load(&folder).unwrap_or_default(),
        folder: folder.clone(),
    };
    match &drp {
        Some(drp) => {
            fs::create_dir_all(files::folder_of(&folder))
                .map_err(|_| blocked_by("error", "project_disk"))?;
            adopted.keep(drp)?;
        }
        None if adopted.memory.drp.is_none() => return Err(blocked("existing_unknown")),
        None => {}
    }
    gate(here)?;
    reach_library(here, agreed, say)?;
    let is_new = adopted.memory.stage == Stage::Importing;
    let mine = is_new.then_some(&mut adopted);
    let state = enter(here, &project, &folder, mine, agreed, say)?;
    if let State::Opened { duplicate, .. } = state {
        if is_new {
            adopted.memory.duplicate = duplicate;
            adopted.memory.stage = Stage::Choosing;
            adopted.save()?;
        }
    }
    let mut wishes = Wishes::load(wishes_file);
    if wishes.all.remove(&project.name.to_lowercase()).is_some() {
        wishes.save(wishes_file)?;
    }
    let record = Record::load(&folder.join(LOCAL_DIR).join(RESOLVE_PROJECT));
    let record = record.ok_or_else(|| blocked_by("error", "project_disk"))?;
    Ok((folder, record.project.id))
}

// ----------------------------------------------------------------- for real

fn print(line: &impl Serialize) {
    if let Ok(line) = serde_json::to_string(line) {
        let mut stdout = io::stdout();
        // The window may be gone: that is no reason to stop half way.
        let _ = writeln!(stdout, "{line}").and_then(|()| stdout.flush());
    }
}

fn read_choice() -> anyhow::Result<Choice> {
    let mut json = Vec::new();
    io::stdin().take(MAX_CHOICE).read_to_end(&mut json)?;
    serde_json::from_slice(&json).context("reading the choice")
}

/// `banc-session existing`: one state per line of JSON, those of
/// [`super::run`] first.
pub fn run(
    name: &str,
    step: Step,
    agreed: bool,
    settings: PathBuf,
    events: capture::Receiver,
    socket: PathBuf,
    volume: Option<PathBuf>,
) -> anyhow::Result<()> {
    if matches!(step, Step::Status | Step::Close) {
        let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
        let folder = valid_name(name).then(|| volume.join(name));
        print(&match folder {
            Some(folder) if step == Step::Close => files::close(&folder),
            Some(folder) => files::known(&folder),
            None => files::blocked("existing_unknown"),
        });
        return Ok(());
    }
    // Before Resolve is disturbed.
    let choice = (step == Step::Bring).then(read_choice).transpose()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let wishes = paths::state_dir(Scope::User)?.join("existing.json");
    let ready = {
        // Let go before the copies, which may take hours.
        let lock = lock()?;
        if lock.try_lock().is_ok() {
            let request = |request: &Request| runtime.block_on(ask_agent(&socket, request));
            let mut here = Here {
                ask: &request,
                socket: &socket,
                volume,
                bridge: ScriptBridge::new()?,
                started: Instant::now(),
            };
            let file = match &step {
                Step::Start { file } => Some(file.as_path()),
                _ => None,
            };
            prepare(&mut here, name, file, &wishes, agreed, &mut |state| {
                print(&state)
            })
        } else {
            Err(blocked("already_opening"))
        }
    };
    match ready {
        Ok((folder, project)) => {
            let bridge = Box::new(ScriptBridge::new()?);
            let target = socket.clone();
            runtime.block_on(async {
                let mut station = Workstation::new(target, agent_program(), bridge);
                let work = move || {
                    let answer = bring_files(&mut station, folder, project, settings, step, choice);
                    print(&answer);
                };
                tokio::task::spawn_blocking(work).await
            })?;
        }
        Err(state) => {
            if let State::Blocked { reason, .. } = &state {
                tracing::info!(name: "existing_project_blocked", fault = reason, "a project begun without Banc is not brought in: {reason}");
            }
            print(&state);
        }
    }
    crate::report(&runtime, events, socket);
    Ok(())
}

fn bring_files(
    station: &mut Workstation,
    folder: PathBuf,
    project: String,
    settings: PathBuf,
    step: Step,
    choice: Option<Choice>,
) -> Answer {
    let _lock = match files::lock(&folder) {
        Ok(Some(lock)) => lock,
        Ok(None) => return files::blocked("existing_running"),
        Err(_) => return files::error("project_disk"),
    };
    let (Some(volume), Some(name)) = (folder.parent(), folder.file_name()) else {
        return files::error("project_disk");
    };
    let scene = Scene {
        volume: volume.to_owned(),
        name: name.to_string_lossy().into_owned(),
        project,
        settings,
    };
    let say = &mut |answer: Answer| print(&answer);
    match step {
        Step::Look { search } => files::look(station, &scene, search, say),
        Step::Bring | Step::Continue => files::bring(station, &scene, choice, say),
        Step::Start { .. } | Step::Status | Step::Close => files::look(station, &scene, None, say),
    }
}

#[cfg(test)]
mod tests {
    use zip::write::SimpleFileOptions;

    use super::*;

    fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, content) in parts {
            let options = SimpleFileOptions::default();
            archive.start_file(*name, options).unwrap();
            archive.write_all(content.as_bytes()).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    fn read(content: &[u8]) -> Result<Drp, State> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Montage.drp");
        fs::write(&file, content).unwrap();
        Drp::read(&file)
    }

    #[test]
    fn a_file_says_which_resolve_exported_it() {
        let description = r#"<SM_Project DbAppVer="21.1.2" DbPrjVer="17">"#;
        let drp = read(&zipped(&[("a.xml", "x"), ("project.xml", description)])).unwrap();
        assert_eq!(drp.version.as_deref(), Some("21.1.2"));
        for (installed, newer) in [
            ("21.1", false),
            ("21.0.3", true),
            ("20.3", true),
            ("22", false),
            ("?", false),
        ] {
            assert_eq!(drp.is_newer_than(installed), newer, "{installed}");
        }
        // Another format of a later version: Resolve says what it thinks.
        for content in [&zipped(&[("a", "b")])[..], b"another format"] {
            assert_eq!(read(content).unwrap().version, None);
        }
        assert_eq!(version_in(r#"DbAppVer="<21>""#), None);
    }

    #[test]
    fn a_damaged_file_is_refused_before_anything_is_created() {
        let whole = zipped(&[("project.xml", "a project that is long enough")]);
        let mut changed = whole.clone();
        let at = 40 + "project.xml".len();
        changed[at] ^= 0xff;
        let damaged = Err(blocked_by("existing_damaged", "Montage.drp"));
        for content in [&whole[..whole.len() / 2], &changed, b""] {
            assert_eq!(read(content), damaged);
        }
        let gone = Err(blocked_by("existing_no_file", "none.drp"));
        assert_eq!(Drp::read(Path::new("/none.drp")), gone);
        let dir = tempfile::tempdir().unwrap();
        assert!(Drp::read(dir.path()).is_err());
    }
}
