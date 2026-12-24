//! Which disk holds the Banc volume of this workstation, and whether it is
//! there.
//!
//! A person chooses the disk once, and the agent keeps it: the identifier
//! that the volume carries, and the disk in a form that a restart does not
//! change. From then on, whatever is found at the volume's place without
//! this identifier is not the volume: an empty mount point, another disk. It
//! is missing, and nothing is created in its place.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use banc_platform::volume::{self, preferred, Place, VolumeError};
use banc_proto::local::{Creation, Disk, VolumeState, VolumeStatus};
use banc_proto::machine::Storage;
use serde::{Deserialize, Serialize};

/// In the state folder of the service.
const FILE: &str = "volume.json";
/// Between two questions to the system about a disk that looks wrong, when
/// nobody waits for the answer.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

/// What the system does, replaced in tests. All of it blocks.
pub trait Station: Send + Sync {
    fn path(&self) -> &Path;
    /// See [`volume::look`].
    fn look(&self, thorough: bool) -> std::io::Result<Place>;
    fn disks(&self) -> std::io::Result<Vec<Disk>>;
    fn create(&self, disk: &str) -> Result<Disk, VolumeError>;
    fn mark(&self, id: &str) -> std::io::Result<()>;
    fn home(&self) -> Option<String>;
    fn attach(&self, id: Option<&str>, home: Option<&str>, asked: bool) -> std::io::Result<()>;
}

/// This workstation.
pub struct System;

impl Station for System {
    fn path(&self) -> &Path {
        volume::path()
    }

    fn look(&self, thorough: bool) -> std::io::Result<Place> {
        volume::look(thorough)
    }

    fn disks(&self) -> std::io::Result<Vec<Disk>> {
        volume::disks()
    }

    fn create(&self, disk: &str) -> Result<Disk, VolumeError> {
        volume::create(disk)
    }

    fn mark(&self, id: &str) -> std::io::Result<()> {
        volume::write_id(volume::path(), id)
    }

    fn home(&self) -> Option<String> {
        volume::home()
    }

    fn attach(&self, id: Option<&str>, home: Option<&str>, asked: bool) -> std::io::Result<()> {
        volume::attach(id, home, asked)
    }
}

/// A folder used as the volume, for tests and development. Never created.
pub struct Folder(pub PathBuf);

impl Station for Folder {
    fn path(&self) -> &Path {
        &self.0
    }

    fn look(&self, _thorough: bool) -> std::io::Result<Place> {
        Ok(if self.0.is_dir() {
            Place::Volume {
                id: volume::read_id(&self.0),
            }
        } else {
            Place::Free
        })
    }

    fn disks(&self) -> std::io::Result<Vec<Disk>> {
        Ok(Vec::new())
    }

    fn create(&self, _disk: &str) -> Result<Disk, VolumeError> {
        Err(VolumeError::UnknownDisk)
    }

    fn mark(&self, id: &str) -> std::io::Result<()> {
        volume::write_id(&self.0, id)
    }

    fn home(&self) -> Option<String> {
        None
    }

    fn attach(&self, _: Option<&str>, _: Option<&str>, _: bool) -> std::io::Result<()> {
        Ok(())
    }
}

/// The volume of this workstation, as the agent remembers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    /// What its marker says.
    id: String,
    /// Where it is, see [`volume::home`].
    #[serde(default)]
    home: Option<String>,
    /// The name of its disk, to ask a person for it. Unknown for a volume
    /// made before the choice of the disk.
    #[serde(default)]
    disk: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Standing {
    Ready,
    /// Made before Banc kept a record, or before it could write it.
    Adopt,
    /// Without an identifier. Ours only if the system finds the same disk.
    Unmarked,
    Missing,
    Taken,
    Absent,
}

/// What the volume's place means, next to what the agent remembers.
fn judge(record: Option<&Record>, place: &Place) -> Standing {
    match (record, place) {
        (Some(record), Place::Volume { id: Some(id) }) if *id == record.id => Standing::Ready,
        (Some(_), Place::Volume { id: None }) => Standing::Unmarked,
        // Another disk, or nothing at all: never a reason to create one.
        (Some(_), _) => Standing::Missing,
        (None, Place::Volume { .. }) => Standing::Adopt,
        (None, Place::Away) => Standing::Missing,
        (None, Place::Taken) => Standing::Taken,
        (None, Place::Free) => Standing::Absent,
    }
}

/// The disk for a new volume.
fn choose(disks: &[Disk], wanted: Option<&str>, create: Creation) -> Result<String, VolumeFault> {
    match (wanted, create) {
        (_, Creation::Never) => return Err(VolumeFault::Missing),
        (Some(id), _) if disks.iter().any(|disk| disk.id == id) => return Ok(id.to_owned()),
        (Some(_), _) => return Err(VolumeFault::UnknownDisk),
        (None, Creation::OnlyDisk) if disks.len() > 1 => return Err(VolumeFault::Choice),
        (None, _) => {}
    }
    let disk = preferred(disks).ok_or(VolumeFault::NoDisk)?;
    Ok(disk.id.clone())
}

#[derive(Debug, thiserror::Error)]
pub enum VolumeFault {
    #[error("the disk of the Banc volume is not there")]
    Missing,
    #[error("{0} is already used by something else")]
    Occupied(PathBuf),
    #[error("this disk is not there any more, or cannot hold the volume")]
    UnknownDisk,
    #[error("no disk can hold the Banc volume")]
    NoDisk,
    #[error("a person has to choose the disk")]
    Choice,
    #[error("the Banc volume: {0}")]
    Io(#[from] std::io::Error),
}

impl VolumeFault {
    /// Stable: the window shows the French text of `error.<code>`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing => "volume_missing",
            Self::Occupied(_) => "volume_occupied",
            Self::UnknownDisk => "volume_unknown_disk",
            Self::NoDisk => "volume_no_disk",
            Self::Choice => "volume_choice",
            Self::Io(_) => "volume_failed",
        }
    }
}

impl From<VolumeError> for VolumeFault {
    fn from(error: VolumeError) -> Self {
        match error {
            VolumeError::Occupied(path) => Self::Occupied(path),
            VolumeError::UnknownDisk => Self::UnknownDisk,
            VolumeError::Io(error) => Self::Io(error),
        }
    }
}

/// Who asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// The window or the tray icon shows the state: no command, no change
    /// that a person did not decide.
    Status,
    /// The agent starts, or a synchronization that nobody asked for.
    Automatic,
    Person,
}

/// One per agent. Everything here blocks.
pub struct Keeper {
    station: Arc<dyn Station>,
    file: PathBuf,
    /// One look at a time. Holds when the system was last asked about a disk
    /// that looks wrong.
    looked: Mutex<Option<Instant>>,
}

impl Keeper {
    pub fn new(station: Arc<dyn Station>, state_dir: &Path) -> Self {
        Self {
            station,
            file: state_dir.join(FILE),
            looked: Mutex::new(None),
        }
    }

    pub fn path(&self) -> &Path {
        self.station.path()
    }

    fn lock(&self) -> MutexGuard<'_, Option<Instant>> {
        crate::lock(&self.looked)
    }

    /// `None`: this workstation has no volume yet. A record that cannot be
    /// read is an error: without it, another disk could pass for the volume.
    fn record(&self) -> std::io::Result<Option<Record>> {
        match std::fs::read(&self.file) {
            Ok(json) => Ok(Some(serde_json::from_slice(&json)?)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether the files of the volume can be looked at. Cheap: a file that
    /// is not found means nothing while this is false.
    pub fn is_there(&self) -> bool {
        let look = || {
            let standing = judge(self.record()?.as_ref(), &self.station.look(false)?);
            std::io::Result::Ok(matches!(standing, Standing::Ready | Standing::Adopt))
        };
        look().unwrap_or(false)
    }

    /// The disk of the volume. `None`: no volume yet, or it cannot be read.
    pub fn storage(&self) -> Option<Storage> {
        if self.is_there() {
            let space = banc_platform::fs::disk_space(self.path()).ok()?;
            return Some(Storage {
                missing: false,
                available: space.available,
                total: space.total,
            });
        }
        self.record().ok()?.map(|_| Storage::MISSING)
    }

    /// Takes on the volume of an older version.
    pub fn start(&self) {
        let standing = self.settle(&mut self.lock(), Asked::Automatic);
        if let Err(error) = standing {
            tracing::warn!(name: "volume_failed", fault = "io", "looking at the Banc volume: {error}");
        }
    }

    pub fn status(&self) -> VolumeStatus {
        let standing = self.settle(&mut self.lock(), Asked::Status);
        let state = match standing {
            Ok(Standing::Ready) => VolumeState::Ready,
            Ok(Standing::Missing | Standing::Unmarked) => VolumeState::Missing,
            Ok(Standing::Absent | Standing::Taken | Standing::Adopt) => VolumeState::Absent,
            Err(_) => VolumeState::Unknown,
        };
        VolumeStatus {
            state,
            disk: self.record().ok().flatten().and_then(|record| record.disk),
        }
    }

    /// What there is to choose from. No disk once a volume exists.
    pub fn disks(&self) -> Result<(VolumeState, Vec<Disk>), VolumeFault> {
        match self.settle(&mut self.lock(), Asked::Person)? {
            Standing::Ready | Standing::Adopt => Ok((VolumeState::Ready, Vec::new())),
            Standing::Missing | Standing::Unmarked => Ok((VolumeState::Missing, Vec::new())),
            Standing::Taken => Err(self.occupied()),
            Standing::Absent => Ok((VolumeState::Absent, self.station.disks()?)),
        }
    }

    /// The volume, created if this workstation never had one and `create`
    /// allows it. `true` if it was.
    pub fn prepare(&self, disk: Option<&str>, create: Creation) -> Result<bool, VolumeFault> {
        let mut looked = self.lock();
        let asked = if create == Creation::Never {
            Asked::Automatic
        } else {
            Asked::Person
        };
        match self.settle(&mut looked, asked)? {
            Standing::Ready => return Ok(false),
            Standing::Absent => {}
            Standing::Taken => return Err(self.occupied()),
            Standing::Missing | Standing::Unmarked | Standing::Adopt => {
                return Err(VolumeFault::Missing)
            }
        }
        if create == Creation::Never {
            return Err(VolumeFault::Missing);
        }
        let chosen = choose(&self.station.disks()?, disk, create)?;
        let disk = self.station.create(&chosen)?;
        let Place::Volume { id } = self.station.look(false)? else {
            return Err(VolumeFault::Missing);
        };
        self.adopt(id, Some(disk.name))?;
        Ok(true)
    }

    fn occupied(&self) -> VolumeFault {
        VolumeFault::Occupied(self.path().to_owned())
    }

    /// Where the volume stands, once Banc did what it can by itself to find
    /// it again.
    fn settle(&self, looked: &mut Option<Instant>, asked: Asked) -> std::io::Result<Standing> {
        let record = self.record()?;
        let look = || {
            let place = self.station.look(asked != Asked::Status)?;
            std::io::Result::Ok((judge(record.as_ref(), &place), place))
        };
        let (mut standing, mut place) = look()?;
        if standing == Standing::Unmarked {
            // Someone deleted the marker, or this is not the volume.
            let recent = looked.is_some_and(|at| at.elapsed() < LOOK_AGAIN);
            if asked != Asked::Status || !recent {
                *looked = Some(Instant::now());
                let known = record
                    .as_ref()
                    .and_then(|record| Some((&record.id, record.home.as_ref()?)));
                if let Some((id, home)) = known {
                    if self.station.home().as_ref() == Some(home) {
                        self.station.mark(id)?;
                        return Ok(Standing::Ready);
                    }
                }
            }
            standing = Standing::Missing;
        }
        if standing == Standing::Missing {
            let (id, home) = record.as_ref().map_or((None, None), |record| {
                (Some(record.id.as_str()), record.home.as_deref())
            });
            // The disk may be there under another name. Not finding it is
            // the usual answer, and no reason to stop.
            let person = asked == Asked::Person;
            if let Err(error) = self.station.attach(id, home, person) {
                tracing::debug!(name: "volume_not_attached", "the Banc volume is not back: {error}");
            }
            (standing, place) = look()?;
        }
        match (standing, place) {
            (Standing::Adopt, Place::Volume { id }) if asked != Asked::Status => {
                self.adopt(id, None)?;
                Ok(Standing::Ready)
            }
            (standing, _) => Ok(standing),
        }
    }

    /// The volume at its place becomes the one of this workstation.
    fn adopt(&self, id: Option<String>, disk: Option<String>) -> std::io::Result<()> {
        let id = match id {
            Some(id) => id,
            None => {
                let id = volume::new_id()?;
                self.station.mark(&id)?;
                id
            }
        };
        let record = Record {
            id,
            home: self.station.home(),
            disk,
        };
        banc_platform::fs::write_private(&self.file, &serde_json::to_vec(&record)?)?;
        tracing::info!(name: "volume_ready", "Banc volume ready at {}", self.path().display());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::MutexGuard;

    use super::*;

    /// A workstation whose disks are folders.
    #[derive(Default)]
    struct World {
        disks: Vec<Disk>,
        place: Option<Place>,
        home: Option<String>,
        /// What a reconnected disk would show.
        elsewhere: Option<(Place, String)>,
        created: Vec<String>,
        attached: usize,
        commands: usize,
    }

    #[derive(Default)]
    struct Fake(Mutex<World>);

    impl Fake {
        fn world(&self) -> MutexGuard<'_, World> {
            self.0.lock().unwrap()
        }
    }

    impl Station for Fake {
        fn path(&self) -> &Path {
            Path::new("/Volumes/Banc")
        }

        fn look(&self, thorough: bool) -> std::io::Result<Place> {
            let mut world = self.world();
            world.commands += usize::from(thorough);
            Ok(world.place.clone().unwrap_or(Place::Free))
        }

        fn disks(&self) -> std::io::Result<Vec<Disk>> {
            Ok(self.world().disks.clone())
        }

        fn create(&self, id: &str) -> Result<Disk, VolumeError> {
            let mut world = self.world();
            let disk = world.disks.iter().find(|disk| disk.id == id).cloned();
            let disk = disk.ok_or(VolumeError::UnknownDisk)?;
            world.created.push(id.to_owned());
            world.place = Some(Place::Volume { id: None });
            world.home = Some(format!("home of {id}"));
            Ok(disk)
        }

        fn mark(&self, id: &str) -> std::io::Result<()> {
            self.world().place = Some(Place::Volume {
                id: Some(id.to_owned()),
            });
            Ok(())
        }

        fn home(&self) -> Option<String> {
            let mut world = self.world();
            world.commands += 1;
            world.home.clone()
        }

        fn attach(&self, id: Option<&str>, home: Option<&str>, _: bool) -> std::io::Result<()> {
            let mut world = self.world();
            world.attached += 1;
            let found = world.elsewhere.clone();
            if let Some((place, at)) = found {
                let same = matches!(&place, Place::Volume { id: Some(found) } if id == Some(found));
                if same && home == Some(&at) {
                    (world.place, world.home) = (Some(place), Some(at));
                }
            }
            Ok(())
        }
    }

    fn disk(id: &str, internal: bool, free: u64) -> Disk {
        Disk {
            id: id.to_owned(),
            name: format!("Disk {id}"),
            free,
            total: 1000,
            internal,
        }
    }

    struct Desk {
        fake: Arc<Fake>,
        keeper: Keeper,
        dir: tempfile::TempDir,
    }

    impl Desk {
        /// With a small system disk, a large one, and a larger external one.
        fn new() -> Self {
            let fake = Arc::new(Fake::default());
            fake.world().disks = vec![
                disk("system", true, 10),
                disk("data", true, 500),
                disk("usb", false, 900),
            ];
            let dir = tempfile::tempdir().unwrap();
            let keeper = Keeper::new(fake.clone(), dir.path());
            Self { fake, keeper, dir }
        }

        /// The agent started again.
        fn restart(&mut self) {
            self.keeper = Keeper::new(self.fake.clone(), self.dir.path());
            self.keeper.start();
        }

        fn prepare(&self, disk: Option<&str>, create: Creation) -> Result<bool, &'static str> {
            self.keeper
                .prepare(disk, create)
                .map_err(|fault| fault.code())
        }

        fn put(&self, place: Place) {
            self.fake.world().place = Some(place);
        }

        fn state(&self) -> VolumeState {
            self.keeper.status().state
        }
    }

    const EVERY: [Creation; 3] = [Creation::Preferred, Creation::OnlyDisk, Creation::Never];

    /// The most dangerous case. Whatever the unplugged disk leaves behind,
    /// the volume is missing, and nobody makes another one.
    #[test]
    fn an_unplugged_disk_is_missing_and_never_replaced() {
        let mut desk = Desk::new();
        assert_eq!(desk.prepare(Some("usb"), Creation::Preferred), Ok(true));
        let plugged = desk.fake.world().place.clone().unwrap();
        for left in [
            Place::Free,
            Place::Away,
            Place::Taken,
            // The empty mount point.
            Place::Volume { id: None },
            // Another disk of a team, at the same place.
            Place::Volume {
                id: Some("f".repeat(32)),
            },
        ] {
            desk.put(left.clone());
            desk.fake.world().home = Some("home of system".to_owned());
            for restarted in [false, true] {
                if restarted {
                    desk.restart();
                }
                assert!(!desk.keeper.is_there(), "{left:?}");
                assert_eq!(desk.state(), VolumeState::Missing, "{left:?}");
                for create in EVERY {
                    for disk in [None, Some("data"), Some("usb")] {
                        assert_eq!(desk.prepare(disk, create), Err("volume_missing"));
                    }
                }
                let (state, disks) = desk.keeper.disks().unwrap();
                assert_eq!((state, disks), (VolumeState::Missing, Vec::new()));
            }
            assert_eq!(desk.fake.world().created, ["usb"]);
            assert_eq!(desk.fake.world().place, Some(left), "left as it was");
        }
        assert_eq!(desk.keeper.status().disk.as_deref(), Some("Disk usb"));

        // Back, by itself: nobody asked for anything.
        desk.put(plugged);
        assert!(desk.keeper.is_there());
        assert_eq!(desk.state(), VolumeState::Ready);
        assert_eq!(desk.prepare(None, Creation::Never), Ok(false));
    }

    #[test]
    fn the_disk_of_the_volume_is_measured_or_missing() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("volume");
        let keeper = Keeper::new(Arc::new(Folder(folder.clone())), dir.path());
        assert_eq!(keeper.storage(), None, "no volume yet");
        std::fs::create_dir(&folder).unwrap();
        keeper.start();
        let storage = keeper.storage().unwrap();
        assert!(!storage.missing && storage.total > 0 && storage.available <= storage.total);
        // Its empty mount point is another disk: its space means nothing.
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(keeper.storage(), Some(Storage::MISSING));
    }

    #[test]
    fn a_disk_back_under_another_name_is_found_again() {
        let desk = Desk::new();
        desk.prepare(Some("data"), Creation::Preferred).unwrap();
        let volume = desk.fake.world().place.clone().unwrap();
        // Nothing at its place, or a disk that took its drive letter.
        for left in [Place::Away, Place::Volume { id: None }] {
            desk.put(left);
            desk.fake.world().home = Some("home of system".to_owned());
            // The same identifier on another disk is a copy, not the volume.
            desk.fake.world().elsewhere = Some((volume.clone(), "home of usb".to_owned()));
            assert_eq!(desk.state(), VolumeState::Missing);
            desk.fake.world().elsewhere = Some((volume.clone(), "home of data".to_owned()));
            assert_eq!(desk.state(), VolumeState::Ready);
            assert_eq!(desk.prepare(None, Creation::Never), Ok(false));
        }
    }

    #[test]
    fn a_volume_from_before_stays_where_it_is_and_nobody_is_asked() {
        for create in EVERY {
            let mut desk = Desk::new();
            desk.put(Place::Volume { id: None });
            desk.fake.world().home = Some("home of system".to_owned());
            // A status changes nothing.
            assert_eq!(desk.state(), VolumeState::Absent);
            assert_eq!(desk.fake.world().place, Some(Place::Volume { id: None }));
            assert!(desk.keeper.is_there());

            desk.restart();
            assert_eq!(desk.state(), VolumeState::Ready);
            assert_eq!(desk.prepare(Some("usb"), create), Ok(false));
            assert!(desk.keeper.disks().unwrap().1.is_empty());
            assert!(desk.fake.world().created.is_empty());
            // From now on, its empty mount point is told apart.
            desk.put(Place::Volume { id: None });
            desk.fake.world().home = Some("home of other".to_owned());
            assert_eq!(desk.state(), VolumeState::Missing);
        }
    }

    #[test]
    fn a_volume_of_before_that_is_unplugged_is_not_made_again() {
        let desk = Desk::new();
        desk.put(Place::Away);
        assert_eq!(desk.state(), VolumeState::Missing);
        for create in EVERY {
            assert_eq!(desk.prepare(None, create), Err("volume_missing"));
        }
        assert!(desk.fake.world().created.is_empty());
    }

    #[test]
    fn the_first_volume_goes_where_it_was_asked() {
        let desk = Desk::new();
        assert_eq!(desk.state(), VolumeState::Absent);
        let (state, disks) = desk.keeper.disks().unwrap();
        assert_eq!((state, disks.len()), (VolumeState::Absent, 3));
        // Nobody chose: not without a person, nor behind their back.
        assert_eq!(desk.prepare(None, Creation::Never), Err("volume_missing"));
        assert_eq!(
            desk.prepare(Some("usb"), Creation::Never),
            Err("volume_missing")
        );
        assert_eq!(desk.prepare(None, Creation::OnlyDisk), Err("volume_choice"));
        // An identifier the agent did not list.
        for wrong in ["", "/etc", "../data", r"D:\", "disk3"] {
            assert_eq!(
                desk.prepare(Some(wrong), Creation::Preferred),
                Err("volume_unknown_disk")
            );
        }
        assert!(desk.fake.world().created.is_empty());
        // An older window.
        assert_eq!(desk.prepare(None, Creation::Preferred), Ok(true));
        assert_eq!(desk.fake.world().created, ["data"]);
        // Asked twice, made once.
        assert_eq!(desk.prepare(Some("usb"), Creation::Preferred), Ok(false));
        assert_eq!(desk.fake.world().created, ["data"]);
    }

    #[test]
    fn a_disk_unplugged_since_the_list_is_refused() {
        let desk = Desk::new();
        desk.keeper.disks().unwrap();
        desk.fake.world().disks.pop();
        assert_eq!(
            desk.prepare(Some("usb"), Creation::Preferred),
            Err("volume_unknown_disk")
        );
        desk.fake.world().disks.clear();
        assert_eq!(
            desk.prepare(None, Creation::Preferred),
            Err("volume_no_disk")
        );
        desk.put(Place::Taken);
        assert_eq!(
            desk.prepare(None, Creation::Preferred),
            Err("volume_occupied")
        );
        assert_eq!(desk.keeper.disks().unwrap_err().code(), "volume_occupied");
    }

    #[test]
    fn a_single_disk_needs_no_question() {
        let desk = Desk::new();
        desk.fake.world().disks.truncate(1);
        assert_eq!(desk.prepare(None, Creation::OnlyDisk), Ok(true));
        assert_eq!(desk.fake.world().created, ["system"]);
    }

    #[test]
    fn a_deleted_marker_comes_back_on_the_same_disk_only() {
        let desk = Desk::new();
        desk.prepare(Some("data"), Creation::Preferred).unwrap();
        desk.put(Place::Volume { id: None });
        assert!(!desk.keeper.is_there());
        assert_eq!(desk.state(), VolumeState::Ready);
        assert!(desk.keeper.is_there());
    }

    /// The window asks every five seconds.
    #[test]
    fn a_status_costs_no_command() {
        let desk = Desk::new();
        let commands = || desk.fake.world().commands;
        desk.state();
        assert_eq!(commands(), 0);
        desk.prepare(Some("data"), Creation::Preferred).unwrap();
        let before = commands();
        for _ in 0..3 {
            desk.state();
        }
        assert_eq!(commands(), before);
        // A disk that looks wrong: once a minute.
        desk.put(Place::Volume { id: None });
        desk.fake.world().home = None;
        for _ in 0..3 {
            assert_eq!(desk.state(), VolumeState::Missing);
        }
        assert_eq!(commands(), before + 1);
    }

    #[test]
    fn a_damaged_record_is_not_a_new_workstation() {
        let desk = Desk::new();
        desk.prepare(Some("data"), Creation::Preferred).unwrap();
        std::fs::write(desk.dir.path().join(FILE), b"{").unwrap();
        assert_eq!(
            desk.prepare(None, Creation::Preferred),
            Err("volume_failed")
        );
        assert!(!desk.keeper.is_there());
        assert_eq!(desk.state(), VolumeState::Unknown);
    }
}
