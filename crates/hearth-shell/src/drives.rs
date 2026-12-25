//! The USB drives connected to the console, through udisks2
//! (`docs/design/feedback.md`, "USB drives").
//!
//! udisks2 lists the block devices and the drives they belong to. The shell
//! asks it to mount each file system of a removable drive, read-only,
//! so that a drive can be unplugged at any time; nothing unmounts one before.
//! [`follow`] reports the drives after each change, once their file systems
//! are mounted: what reads a drive, an import or an update, reads it from
//! there.
//!
//! For the time of a copy to it, and no longer, [`write`] has the drive mounted
//! to be written instead (`docs/adr/0086-pictures-and-clips-of-games.md`). It
//! stays the same drive in the reports meanwhile, where it was.
//!
//! A drive that Hearth prepared for games is the exception
//! (`docs/adr/0057-games-on-a-second-drive.md`): it is written to, may be an
//! internal disk, and is unmounted when the player ejects it.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use async_io::Timer;
use futures_util::StreamExt;
use futures_util::future::{self, Either};
use futures_util::stream::{self, FuturesUnordered};
use hearth_library::{GamesDriveId, Interrupt};
use rustix::fs::{StatVfsMountFlags, statvfs};
use tracing::{error, info, warn};
use zbus::fdo::ObjectManagerProxy;
use zbus::names::{MemberName, OwnedInterfaceName};
use zbus::{
    Connection, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, Proxy, Variant,
    message,
};

use crate::installation::Disk;
use crate::state::Input;
use hearth_system::bus::{self, CALL_TIMEOUT, RECONNECT_AFTER, within};

const DESTINATION: &str = "org.freedesktop.UDisks2";
const PATH: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
/// udisks2's error for a file system mounted meanwhile.
const ALREADY_MOUNTED: &str = "org.freedesktop.UDisks2.Error.AlreadyMounted";
/// udisks2's error for a file system that something reads.
const BUSY: &str = "org.freedesktop.UDisks2.Error.DeviceBusy";
const READ_ONLY: &str = "ro,nosuid,nodev,noexec";
/// Those of a drive for the time of a copy to it.
const WRITABLE: &str = "rw,nosuid,nodev,noexec";
/// Those of a drive for games, which the image allows to no other
/// (`93-hearth-games-drive.rules`).
const FOR_GAMES: &str = "rw,nosuid,nodev,noatime";
/// The type of the partition of a drive for games (`drive.repart.d`).
const GAMES_PARTITION: &str = "e1f4600f-fa75-42a6-bcdd-747b984b9cff";
/// A large drive that was not unplugged cleanly takes a while to mount.
const MOUNT_TIMEOUT: Duration = Duration::from_secs(60);
/// How long an unmount waits for what reads the file system to end, and between two tries.
const IDLE_WITHIN: Duration = Duration::from_secs(10);
/// The same, after a copy to the drive: it stays writable otherwise.
const IDLE_AFTER_COPY_WITHIN: Duration = Duration::from_secs(60);
const BUSY_RETRY: Duration = Duration::from_millis(200);
/// Where the image links each disk that may be erased, by its name: all but
/// the one the system runs from.
const ERASABLE: &str = "/dev/hearth/install";
/// The smallest disk the installer offers, in bytes: one sold as 32 GB holds
/// a little less.
const MINIMUM_INSTALLABLE: u64 = 30_000_000_000;
/// Where udev links the device of each file system, by its UUID.
const BY_UUID: &str = "/dev/disk/by-uuid";
/// Where udisks2 mounts drives for a session.
const SESSION_MOUNTS: &str = "/run/media";

/// One connection of a drive: a drive plugged in again has another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DriveId(pub u32);

/// A drive whose file systems udisks2 has mounted, or could not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub id: DriveId,
    /// The name of its first mounted file system that has one.
    pub label: Option<String>,
    /// In bytes.
    pub size: u64,
    /// Where its file systems are mounted; none when it cannot be read.
    pub mounts: Vec<PathBuf>,
    /// Whether it was plugged in while the shell ran, rather than found.
    pub plugged_in: bool,
}

/// The drives that keep games, and those that could.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GamesDrives {
    pub partitions: Vec<GamesPartition>,
    /// Every disk that may be erased to keep games.
    pub disks: Vec<Disk>,
}

/// The partition of a drive for games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamesPartition {
    pub id: GamesDriveId,
    /// None while it is not mounted.
    pub at: Option<PathBuf>,
    /// Whether it could not be mounted.
    pub is_damaged: bool,
    /// The name of its disk.
    pub disk: String,
    /// Whether the player can take it away.
    pub is_removable: bool,
}

type Properties = HashMap<String, OwnedVariant>;
/// The interfaces of an object, with their properties.
type Interfaces = HashMap<OwnedInterfaceName, Properties>;

/// The interfaces of a udisks2 object that the shell reads.
#[derive(Debug, Default)]
struct Object {
    block: Option<Block>,
    drive: Option<DriveFacts>,
    filesystem: Option<Filesystem>,
    partition: Option<Partition>,
}

#[derive(Debug, Default)]
struct Block {
    /// The object of its drive.
    drive: String,
    label: String,
    /// Of its file system.
    uuid: String,
    /// In bytes.
    size: u64,
    ignored: bool,
    /// The other names of its device, in `/dev`.
    symlinks: Vec<PathBuf>,
}

#[derive(Debug, Default)]
struct DriveFacts {
    model: String,
    /// What it is connected through.
    bus: String,
    removable: bool,
    size: u64,
}

#[derive(Debug, Default)]
struct Partition {
    /// The GUID of its type.
    kind: String,
}

#[derive(Debug, Default)]
struct Filesystem {
    mount_points: Vec<PathBuf>,
    /// Whether it appeared while the shell ran, rather than was found.
    appeared: bool,
}

/// Sets `field` to the property `name`, if `properties` hold it.
fn read<T: TryFrom<OwnedVariant>>(properties: &Properties, name: &str, field: &mut T) {
    let value = properties.get(name).and_then(|value| {
        let value = value.try_clone().ok()?;
        T::try_from(value).ok()
    });
    if let Some(value) = value {
        *field = value;
    }
}

/// Sets `field` to the paths of the property `name`, if `properties` hold it.
fn read_paths(properties: &Properties, name: &str, field: &mut Vec<PathBuf>) {
    if properties.contains_key(name) {
        let mut raw = Vec::new();
        read(properties, name, &mut raw);
        *field = paths(raw);
    }
}

impl Block {
    fn update(&mut self, properties: &Properties) {
        let mut drive = OwnedObjectPath::default();
        read(properties, "Drive", &mut drive);
        if properties.contains_key("Drive") {
            self.drive = drive.to_string();
        }
        read(properties, "IdLabel", &mut self.label);
        read(properties, "IdUUID", &mut self.uuid);
        read(properties, "Size", &mut self.size);
        read(properties, "HintIgnore", &mut self.ignored);
        read_paths(properties, "Symlinks", &mut self.symlinks);
    }
}

impl DriveFacts {
    fn update(&mut self, properties: &Properties) {
        read(properties, "Model", &mut self.model);
        read(properties, "ConnectionBus", &mut self.bus);
        read(properties, "Removable", &mut self.removable);
        read(properties, "Size", &mut self.size);
    }

    /// Whether the player can take it away. A USB disk does not count as
    /// removable for udisks2: only its medium could.
    fn is_removable(&self) -> bool {
        self.removable || self.bus == "usb"
    }
}

impl Filesystem {
    fn update(&mut self, properties: &Properties) {
        read_paths(properties, "MountPoints", &mut self.mount_points);
    }
}

impl Partition {
    fn update(&mut self, properties: &Properties) {
        read(properties, "Type", &mut self.kind);
    }
}

impl Object {
    fn is_empty(&self) -> bool {
        self.block.is_none()
            && self.drive.is_none()
            && self.filesystem.is_none()
            && self.partition.is_none()
    }

    /// Whether it is the partition of a drive for games.
    fn keeps_games(&self) -> bool {
        self.partition
            .as_ref()
            .is_some_and(|partition| partition.kind.eq_ignore_ascii_case(GAMES_PARTITION))
    }

    fn add(&mut self, interface: &str, appeared: bool) {
        match interface {
            BLOCK => self.block = Some(Block::default()),
            DRIVE => self.drive = Some(DriveFacts::default()),
            PARTITION => self.partition = Some(Partition::default()),
            FILESYSTEM => {
                self.filesystem = Some(Filesystem {
                    appeared,
                    ..Filesystem::default()
                });
            }
            _ => {}
        }
    }

    fn update(&mut self, interface: &str, properties: &Properties) {
        match interface {
            BLOCK => {
                if let Some(block) = &mut self.block {
                    block.update(properties);
                }
            }
            DRIVE => {
                if let Some(drive) = &mut self.drive {
                    drive.update(properties);
                }
            }
            PARTITION => {
                if let Some(partition) = &mut self.partition {
                    partition.update(properties);
                }
            }
            FILESYSTEM => {
                if let Some(filesystem) = &mut self.filesystem {
                    filesystem.update(properties);
                }
            }
            _ => {}
        }
    }

    fn remove(&mut self, interface: &str) {
        match interface {
            BLOCK => self.block = None,
            DRIVE => self.drive = None,
            PARTITION => self.partition = None,
            FILESYSTEM => self.filesystem = None,
            _ => {}
        }
    }
}

/// Paths as udisks2 gives them: bytes that end with a zero.
fn paths(raw: Vec<Vec<u8>>) -> Vec<PathBuf> {
    raw.into_iter()
        .map(|mut bytes| {
            bytes.truncate(
                bytes
                    .iter()
                    .position(|&byte| byte == 0)
                    .unwrap_or(bytes.len()),
            );
            OsString::from_vec(bytes).into()
        })
        .collect()
}

/// The mount of a file system.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Mount {
    /// By this attempt, which tells it from one for an earlier connection.
    Asked(u32),
    At(PathBuf),
    Failed,
    /// Unmounted since, or about to be: it stays so until it is another file system.
    Ejected,
}

/// How a file system is to be mounted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    ReadOnly,
    /// In place of a mount that a shell cut short during a copy left writable.
    ReadOnlyAgain,
    ForGames,
}

/// A file system that a copy writes to.
#[derive(Debug)]
struct Lent {
    /// Tells it from one of an earlier connection.
    attempt: u32,
    /// Ends the copy.
    interrupt: Arc<Interrupt>,
    /// Closed once the file system is gone.
    _there: Sender<()>,
}

/// Everything udisks2 lists, and the mounts asked of it.
#[derive(Debug, Default)]
struct Devices {
    objects: BTreeMap<String, Object>,
    /// By the object of the file system.
    mounts: BTreeMap<String, Mount>,
    /// The drives reported, by their object, and whether they were plugged in
    /// while the shell ran.
    known: BTreeMap<String, (DriveId, bool)>,
    connections: u32,
    attempts: u32,
    /// The drives being erased, by their object, with who waits for their mounts to end.
    held: BTreeMap<String, Sender<()>>,
    /// By the object of the file system. Its mount stays the one it had before, whatever
    /// udisks2 tells, until it is given back.
    lent: BTreeMap<String, Lent>,
}

impl Devices {
    /// Adds what udisks2 has at `path`; `appeared` tells whether it just
    /// came. An object with nothing that the shell reads, such as a job, is
    /// left out.
    fn add(&mut self, path: String, interfaces: &Interfaces, appeared: bool) {
        let mut object = self.objects.remove(&path).unwrap_or_default();
        for (interface, properties) in interfaces {
            object.add(interface, appeared);
            object.update(interface, properties);
        }
        if !object.is_empty() {
            self.objects.insert(path, object);
        }
    }

    fn update(&mut self, path: &str, interface: &str, properties: &Properties) {
        let Some(object) = self.objects.get_mut(path) else {
            return;
        };
        let mounted = |object: &Object| {
            let filesystem = object.filesystem.as_ref();
            filesystem.is_some_and(|filesystem| !filesystem.mount_points.is_empty())
        };
        let uuid = |object: &Object| object.block.as_ref().map(|block| block.uuid.clone());
        let (was_mounted, uuid_before) = (mounted(object), uuid(object));
        object.update(interface, properties);
        if uuid(object) != uuid_before {
            self.mounts.remove(path);
        } else if was_mounted
            && !mounted(object)
            && !self.lent.contains_key(path)
            && let Some(mount @ Mount::At(_)) = self.mounts.get_mut(path)
        {
            *mount = Mount::Ejected;
        }
    }

    fn remove<'a>(&mut self, path: &str, interfaces: impl IntoIterator<Item = &'a str>) {
        if let Some(object) = self.objects.get_mut(path) {
            for interface in interfaces {
                object.remove(interface);
            }
            if object.is_empty() {
                self.objects.remove(path);
            }
        }
        self.forget_gone();
    }

    /// Takes `objects`, all that udisks2 has now that it started again, in
    /// place of what it told before. A drive whose mounts it does not know
    /// was unplugged meanwhile: it counts as another connection.
    fn replace<P: Into<String>>(&mut self, objects: impl IntoIterator<Item = (P, Interfaces)>) {
        let before = std::mem::take(&mut self.objects);
        for (path, interfaces) in objects {
            let path = path.into();
            let appeared = before
                .get(&path)
                .and_then(|object| object.filesystem.as_ref())
                .is_some_and(|filesystem| filesystem.appeared);
            self.add(path, &interfaces, appeared);
        }
        let objects = &self.objects;
        let (known, lent) = (&mut self.known, &self.lent);
        self.mounts.retain(|path, mount| match mount {
            _ if lent.contains_key(path) => true,
            // A mount may have failed because udisks2 stopped.
            Mount::Asked(_) | Mount::Failed | Mount::Ejected => false,
            Mount::At(at) => {
                let mounted = objects
                    .get(path)
                    .and_then(|object| object.filesystem.as_ref())
                    .is_some_and(|filesystem| filesystem.mount_points.contains(at));
                // The drive as it was: it may be back under another device name.
                if !mounted
                    && let Some(block) = before.get(path).and_then(|object| object.block.as_ref())
                {
                    known.remove(&block.drive);
                }
                mounted
            }
        });
        self.forget_gone();
    }

    fn forget_gone(&mut self) {
        let objects = &self.objects;
        let is_there = |path: &String| {
            let object = objects.get(path);
            object.is_some_and(|object| object.filesystem.is_some())
        };
        self.mounts.retain(|path, _| is_there(path));
        self.lent.retain(|path, lent| {
            let stays = is_there(path);
            if !stays {
                lent.interrupt.drive_removed();
            }
            stays
        });
        let drives = self.removable();
        self.known.retain(|path, _| drives.contains_key(path));
    }

    /// The file systems of each removable drive. The drive the console runs
    /// from may be a removable one: it is left out.
    fn removable(&self) -> BTreeMap<String, Vec<String>> {
        let mut drives: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (path, object) in &self.objects {
            if let (Some(block), Some(_)) = (&object.block, &object.filesystem)
                && !block.ignored
                && !object.keeps_games()
                && !self.held.contains_key(&block.drive)
                && !matches!(self.mounts.get(path), Some(Mount::Ejected))
                && self
                    .drive(&block.drive)
                    .is_some_and(DriveFacts::is_removable)
            {
                drives
                    .entry(block.drive.clone())
                    .or_default()
                    .push(path.clone());
            }
        }
        drives.retain(|_, filesystems| !self.holds_the_system(filesystems));
        drives
    }

    /// Whether the system itself mounted one of `filesystems`: neither this
    /// shell, nor one before it.
    fn holds_the_system(&self, filesystems: &[String]) -> bool {
        filesystems
            .iter()
            .filter(|path| !self.mounts.contains_key(*path))
            .filter_map(|path| self.objects.get(path)?.filesystem.as_ref())
            .flat_map(|filesystem| &filesystem.mount_points)
            .any(|mount| !mount.starts_with(SESSION_MOUNTS))
    }

    fn drive(&self, path: &str) -> Option<&DriveFacts> {
        self.objects.get(path)?.drive.as_ref()
    }

    /// Each disk that may be erased, with its drive. A reader without a card has none.
    fn erasable(&self) -> impl Iterator<Item = (Disk, &DriveFacts)> {
        self.objects.values().filter_map(|object| {
            let block = object.block.as_ref()?;
            let link = block.symlinks.iter().find(|link| {
                link.parent()
                    .is_some_and(|parent| parent == Path::new(ERASABLE))
            })?;
            let drive = self.drive(&block.drive).filter(|drive| drive.size > 0)?;
            let disk = Disk {
                name: link.file_name()?.to_str()?.to_owned(),
                model: Some(drive.model.trim().to_owned()).filter(|model| !model.is_empty()),
                size: drive.size,
                drive: block.drive.clone(),
            };
            Some((disk, drive))
        })
    }

    /// The internal disks large enough for the system, but for the one it
    /// runs from.
    fn installable(&self) -> Vec<Disk> {
        self.erasable()
            .filter(|(_, drive)| !drive.is_removable() && drive.size >= MINIMUM_INSTALLABLE)
            .map(|(disk, _)| disk)
            .collect()
    }

    /// The file systems of the drives for games.
    fn for_games(&self) -> impl Iterator<Item = (&String, &Block)> {
        self.objects.iter().filter_map(|(path, object)| {
            let block = object.block.as_ref()?;
            (object.filesystem.is_some() && object.keeps_games()).then_some((path, block))
        })
    }

    fn games_drives(&self) -> GamesDrives {
        let partitions = self.for_games().filter_map(|(path, block)| {
            let mut disks = self.erasable();
            let (disk, drive) = disks.find(|(disk, _)| disk.drive == block.drive)?;
            let mount = self.mounts.get(path);
            Some(GamesPartition {
                id: block.uuid.parse().ok()?,
                at: match mount {
                    Some(Mount::At(at)) => Some(at.clone()),
                    _ => None,
                },
                is_damaged: mount == Some(&Mount::Failed),
                disk: disk.name,
                is_removable: drive.is_removable(),
            })
        });
        GamesDrives {
            partitions: partitions.collect(),
            disks: self.erasable().map(|(disk, _)| disk).collect(),
        }
    }

    /// The file systems to mount, each with its attempt and how: those of the drives,
    /// but for those mounted already, by a previous shell or after the wait
    /// for their mount ended. They count as asked from now on.
    fn take_unmounted(&mut self) -> Vec<(String, u32, Access)> {
        self.take_unmounted_where(is_writable)
    }

    fn take_unmounted_where(
        &mut self,
        is_writable: impl Fn(&Path) -> bool,
    ) -> Vec<(String, u32, Access)> {
        let mut asked = Vec::new();
        let games: Vec<_> = self
            .for_games()
            .filter(|(_, block)| !self.held.contains_key(&block.drive))
            .map(|(path, _)| path.clone())
            .collect();
        for path in self.removable().into_values().flatten().chain(games) {
            if !matches!(self.mounts.get(&path), None | Some(Mount::Failed)) {
                continue;
            }
            let mounted = self
                .objects
                .get(&path)
                .and_then(|object| object.filesystem.as_ref()?.mount_points.first());
            let for_games = self.objects.get(&path).is_some_and(Object::keeps_games);
            let is_new = !self.mounts.contains_key(&path);
            let access = match mounted {
                Some(at) if !for_games && is_new && is_writable(at) => Access::ReadOnlyAgain,
                Some(at) => {
                    self.mounts.insert(path, Mount::At(at.clone()));
                    continue;
                }
                None if !is_new => continue,
                None if for_games => Access::ForGames,
                None => Access::ReadOnly,
            };
            self.attempts += 1;
            asked.push((path.clone(), self.attempts, access));
            self.mounts.insert(path, Mount::Asked(self.attempts));
        }
        asked
    }

    /// The file systems of a drive.
    fn filesystems_of(&self, drive: &str) -> Vec<String> {
        let of_drive = |object: &Object| {
            let block = object.block.as_ref();
            object.filesystem.is_some() && block.is_some_and(|block| block.drive == drive)
        };
        let objects = self.objects.iter();
        objects
            .filter(|(_, object)| of_drive(object))
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// Leaves the file systems of a drive to what erases it, or takes them back, or lends one
    /// to what copies to it.
    fn hold(&mut self, hold: Hold) -> Option<Loan> {
        match hold {
            Hold::Take { drive, quiet } => {
                for path in self.filesystems_of(&drive) {
                    if let Some(lent) = self.lent.get(&path) {
                        lent.interrupt.drive_removed();
                    } else if !matches!(self.mounts.get(&path), Some(Mount::Asked(_))) {
                        self.mounts.insert(path, Mount::Ejected);
                    }
                }
                self.held.insert(drive, quiet);
            }
            Hold::Release { drive, erased } => {
                self.held.remove(&drive);
                // Those there before an erasure wait until udisks2 reads what replaced them.
                if !erased {
                    for path in self.filesystems_of(&drive) {
                        self.mounts.remove(&path);
                    }
                }
            }
            Hold::Write {
                drive,
                interrupt,
                lent,
            } => match self.lend(drive, interrupt) {
                Ok((path, attempt, there)) => {
                    return Some(Loan {
                        path,
                        attempt,
                        there,
                        lent,
                        idle_within: IDLE_WITHIN,
                        idle_after_within: IDLE_AFTER_COPY_WITHIN,
                    });
                }
                Err(error) => {
                    // Who asked may have given up.
                    let _ = lent.try_send(Err(error));
                }
            },
        }
        None
    }

    /// Lends the largest file system of a drive that is mounted: its object, the attempt,
    /// and what closes once it is gone.
    fn lend(
        &mut self,
        drive: DriveId,
        interrupt: Arc<Interrupt>,
    ) -> Result<(String, u32, Receiver<()>), WriteError> {
        let filesystems = self
            .known
            .iter()
            .find(|(_, (id, _))| *id == drive)
            .and_then(|(path, _)| self.removable().remove(path))
            .ok_or(WriteError::Gone)?;
        if filesystems.iter().any(|path| self.lent.contains_key(path)) {
            return Err(WriteError::Busy);
        }
        let size = |path: &String| {
            let block = self
                .objects
                .get(path)
                .and_then(|object| object.block.as_ref());
            block.map(|block| block.size)
        };
        let path = filesystems
            .into_iter()
            .filter(|path| matches!(self.mounts.get(path), Some(Mount::At(_))))
            .max_by_key(size)
            .ok_or(WriteError::ReadOnly)?;
        self.attempts += 1;
        let (sender, there) = async_channel::bounded(1);
        let lent = Lent {
            attempt: self.attempts,
            interrupt,
            _there: sender,
        };
        self.lent.insert(path.clone(), lent);
        Ok((path, self.attempts, there))
    }

    /// The copy of `attempt` gave its file system back, with another `mount` if it has one.
    /// Its drive may have gone meanwhile, and come back.
    fn given_back(&mut self, path: &str, attempt: u32, mount: Option<Mount>) {
        if self
            .lent
            .get(path)
            .is_none_or(|lent| lent.attempt != attempt)
        {
            return;
        }
        self.lent.remove(path);
        let is_held = self
            .objects
            .get(path)
            .and_then(|object| object.block.as_ref())
            .is_some_and(|block| self.held.contains_key(&block.drive));
        let mount = if is_held { Some(Mount::Ejected) } else { mount };
        if let Some(mount) = mount {
            self.mounts.insert(path.to_owned(), mount);
        }
    }

    /// Tells that nothing mounts the drives held any more, once it is so.
    fn tell_quiet(&self) {
        for (drive, quiet) in &self.held {
            let mounting = self.filesystems_of(drive).iter().any(|path| {
                self.lent.contains_key(path)
                    || matches!(self.mounts.get(path), Some(Mount::Asked(_)))
            });
            if !mounting {
                // What waits hears the first; the others are of no use.
                let _ = quiet.try_send(());
            }
        }
    }

    /// The mount of `attempt` ended. Its drive may have gone meanwhile, and
    /// come back.
    fn mounted(&mut self, path: &str, attempt: u32, at: Option<PathBuf>) {
        if let Some(mount) = self.mounts.get_mut(path)
            && *mount == Mount::Asked(attempt)
        {
            *mount = at.map_or(Mount::Failed, Mount::At);
        }
    }

    /// The drives, in the order they were connected, each once the mount of
    /// all its file systems has ended.
    fn drives(&mut self) -> Vec<Drive> {
        let mut drives = Vec::new();
        for (path, filesystems) in self.removable() {
            let mut mounts = Vec::new();
            let mut label = None;
            let mut waits = false;
            let mut plugged_in = true;
            for filesystem in &filesystems {
                let object = self.objects.get(filesystem);
                plugged_in &= object
                    .and_then(|object| object.filesystem.as_ref())
                    .is_some_and(|filesystem| filesystem.appeared);
                match self.mounts.get(filesystem) {
                    Some(Mount::At(at)) => {
                        mounts.push(at.clone());
                        label = label.or_else(|| {
                            let block = object?.block.as_ref()?;
                            Some(block.label.clone()).filter(|label| !label.is_empty())
                        });
                    }
                    Some(Mount::Asked(_)) | None => waits = true,
                    Some(Mount::Failed | Mount::Ejected) => {}
                }
            }
            // One reported before stays, though another of its file systems
            // appeared.
            if waits && !self.known.contains_key(&path) {
                continue;
            }
            let size = self.drive(&path).map_or(0, |drive| drive.size);
            let (id, plugged_in) = *self.known.entry(path).or_insert_with(|| {
                self.connections += 1;
                (DriveId(self.connections), plugged_in)
            });
            drives.push(Drive {
                id,
                label,
                size,
                mounts,
                plugged_in,
            });
        }
        drives.sort_by_key(|drive| drive.id);
        drives
    }
}

/// Whether what is mounted at a path can be written to.
fn is_writable(at: &Path) -> bool {
    statvfs(at).is_ok_and(|stats| !stats.f_flag.contains(StatVfsMountFlags::RDONLY))
}

/// Mounts the file system `path` as `access` tells; where it is.
async fn mount_for(bus: &Connection, path: &str, access: Access) -> zbus::Result<PathBuf> {
    let options = match access {
        Access::ReadOnly => READ_ONLY,
        Access::ReadOnlyAgain => {
            let filesystem = Proxy::new(bus, DESTINATION, path, FILESYSTEM).await?;
            // One that something still reads is taken as it is.
            if let Err(error) = unmount_once_idle(&filesystem, IDLE_WITHIN).await {
                warn!(%path, %error, "a drive stays writable");
            }
            READ_ONLY
        }
        Access::ForGames => FOR_GAMES,
    };
    mount(bus, path, options).await
}

/// Mounts the file system `path`; where it is.
async fn mount(bus: &Connection, path: &str, options: &str) -> zbus::Result<PathBuf> {
    let filesystem = Proxy::new(bus, DESTINATION, path, FILESYSTEM).await?;
    let options = HashMap::from([
        ("options", Variant::from(options)),
        ("auth.no_user_interaction", Variant::from(true)),
    ]);
    match filesystem.call::<_, _, String>("Mount", &(options,)).await {
        Ok(at) => Ok(at.into()),
        Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == ALREADY_MOUNTED => {
            paths(filesystem.get_property("MountPoints").await?)
                .into_iter()
                .next()
                .ok_or(zbus::Error::InvalidReply)
        }
        Err(error) => Err(error),
    }
}

/// Unmounts every file system of `disk`, so that it can be erased or taken away.
pub async fn unmount(disk: &Disk) -> zbus::Result<()> {
    unmount_on(&bus::system_waiting(Some(MOUNT_TIMEOUT)).await?, disk).await
}

async fn unmount_on(bus: &Connection, disk: &Disk) -> zbus::Result<()> {
    let manager = ObjectManagerProxy::new(bus, DESTINATION, PATH).await?;
    let mut devices = Devices::default();
    list(&manager, &mut devices).await?;
    if !devices.erasable().any(|(found, _)| found == *disk) {
        return Err(zbus::Error::Failure(format!("no disk {}", disk.name)));
    }
    for (path, object) in &devices.objects {
        let of_disk = object
            .block
            .as_ref()
            .is_some_and(|block| block.drive == disk.drive);
        let mounted = object
            .filesystem
            .as_ref()
            .is_some_and(|filesystem| !filesystem.mount_points.is_empty());
        if of_disk && mounted {
            let filesystem = Proxy::new(bus, DESTINATION, path.as_str(), FILESYSTEM).await?;
            unmount_once_idle(&filesystem, IDLE_WITHIN).await?;
        }
    }
    Ok(())
}

/// What reads the file system, such as a scan or the deletion of a game, was told to end or
/// is about to.
async fn unmount_once_idle(filesystem: &Proxy<'_>, limit: Duration) -> zbus::Result<()> {
    let until = Instant::now() + limit;
    loop {
        let options = HashMap::from([("auth.no_user_interaction", Variant::from(true))]);
        match filesystem.call::<_, _, ()>("Unmount", &(options,)).await {
            Err(error) if is_busy(&error) && Instant::now() < until => {
                Timer::after(BUSY_RETRY).await;
            }
            result => return result,
        }
    }
}

fn is_busy(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(name, _, _) if name.as_str() == BUSY)
}

/// What is asked of the one that follows the drives, which alone mounts them.
#[derive(Debug, Clone)]
pub enum Hold {
    /// The drive of a disk, by its object, is about to be erased. It counts as unplugged, and
    /// is not mounted: `quiet` tells once no mount asked before is under way.
    Take { drive: String, quiet: Sender<()> },
    /// Its file systems are mounted again, or the new ones if it was `erased`.
    Release { drive: String, erased: bool },
    /// See [`write`].
    Write {
        drive: DriveId,
        interrupt: Arc<Interrupt>,
        lent: Sender<Result<Writable, WriteError>>,
    },
}

/// Why a drive cannot be written to. It stays as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("the drive is gone")]
    Gone,
    /// A scan, an import, an update or an app.
    #[error("something reads the drive")]
    Busy,
    /// Its lock, its file system or the state of that one does not let it be written.
    #[error("the drive can only be read")]
    ReadOnly,
    #[error("udisks2 failed")]
    Failed,
}

/// A drive mounted to be written, until it is given back or dropped.
#[derive(Debug)]
pub struct Writable {
    /// Where its largest file system is.
    pub at: PathBuf,
    /// Tells by its end that the copy is over.
    _copying: Sender<()>,
    given_back: Receiver<bool>,
}

impl Writable {
    /// Has the drive mounted read-only again, once nothing uses it. Whether it can be taken
    /// away: false when something kept it from being unmounted.
    pub async fn give_back(self) -> bool {
        let Self {
            _copying: copying,
            given_back,
            ..
        } = self;
        drop(copying);
        given_back.recv().await.unwrap_or(false)
    }
}

/// Mounts the largest file system of `drive` to be written, for the time of a copy. Waits for
/// what reads it to end, for a while. `interrupt` is set if the drive goes, or is about to be
/// erased.
///
/// Nothing may start to read the drive before it is given back: at both ends of the copy it is
/// not mounted for a moment, and a scan would find it empty.
pub async fn write(
    drive: DriveId,
    interrupt: Arc<Interrupt>,
    holds: &Sender<Hold>,
) -> Result<Writable, WriteError> {
    let (lent, is_lent) = async_channel::bounded(1);
    let request = Hold::Write {
        drive,
        interrupt,
        lent,
    };
    // Neither fails while the drives are followed.
    holds.send(request).await.map_err(|_| WriteError::Failed)?;
    is_lent.recv().await.unwrap_or(Err(WriteError::Failed))
}

/// A file system to lend.
struct Loan {
    path: String,
    attempt: u32,
    /// Closed once it is gone.
    there: Receiver<()>,
    lent: Sender<Result<Writable, WriteError>>,
    /// How long to wait for what reads it, before the copy and after it.
    idle_within: Duration,
    idle_after_within: Duration,
}

/// How a loan ended.
struct GivenBack {
    path: String,
    attempt: u32,
    /// None when it did not change.
    mount: Option<Mount>,
    answer: Answer,
}

/// What to tell the one that asked, once the end of the loan counts.
enum Answer {
    Refused(Sender<Result<Writable, WriteError>>, WriteError),
    /// Whether the drive can be taken away.
    GivenBack(Sender<bool>, bool),
}

impl Answer {
    /// Nothing happens if who asked has given up.
    fn send(self) {
        match self {
            Self::Refused(lent, error) => {
                let _ = lent.try_send(Err(error));
            }
            Self::GivenBack(given_back, can_be_removed) => {
                let _ = given_back.try_send(can_be_removed);
            }
        }
    }
}

/// Mounts a file system to be written, lends it, and mounts it read-only again whatever became
/// of the copy.
async fn lend(bus: &Connection, loan: Loan) -> GivenBack {
    let Loan {
        path,
        attempt,
        there,
        lent,
        idle_within,
        idle_after_within,
    } = loan;
    let end = |mount, answer| GivenBack {
        path: path.clone(),
        attempt,
        mount,
        answer,
    };
    let refuse = |error: &zbus::Error, refusal| {
        warn!(%path, %error, "a drive cannot be written to");
        let gone = there.is_closed();
        Answer::Refused(lent.clone(), if gone { WriteError::Gone } else { refusal })
    };
    let unmount = async |limit| {
        let filesystem = Proxy::new(bus, DESTINATION, path.as_str(), FILESYSTEM).await?;
        unmount_once_idle(&filesystem, limit).await
    };
    let mount_read_only = async || match mount(bus, &path, READ_ONLY).await {
        Ok(at) => Mount::At(at),
        Err(error) => {
            warn!(%path, %error, "a drive cannot be mounted again");
            Mount::Failed
        }
    };
    if let Err(error) = unmount(idle_within).await {
        let refusal = if is_busy(&error) {
            WriteError::Busy
        } else {
            WriteError::Failed
        };
        return end(None, refuse(&error, refusal));
    }
    let at = match mount(bus, &path, WRITABLE).await {
        Ok(at) => at,
        Err(error) => {
            let answer = refuse(&error, WriteError::ReadOnly);
            return end(Some(mount_read_only().await), answer);
        }
    };
    info!(%path, "a drive is mounted to be written");
    let (copying, copy) = async_channel::bounded(1);
    let (given_back, is_given_back) = async_channel::bounded(1);
    let writable = Writable {
        at: at.clone(),
        _copying: copying,
        given_back: is_given_back,
    };
    // One that nobody waits for any more is dropped, and given back so.
    let _ = lent.try_send(Ok(writable));
    drop(lent);
    // Nothing is sent: it ends with what it lent.
    let _ = copy.recv().await;
    // Another drive may be there by now.
    if there.is_closed() {
        return end(None, Answer::GivenBack(given_back, true));
    }
    if let Err(error) = unmount(idle_after_within).await {
        let gone = there.is_closed();
        if !gone {
            error!(%path, %error, "a drive stays writable");
        }
        return end(Some(Mount::At(at)), Answer::GivenBack(given_back, gone));
    }
    let mount = mount_read_only().await;
    info!(%path, "the drive is no longer written to");
    end(Some(mount), Answer::GivenBack(given_back, true))
}

/// Keeps the file systems of `disk` from being mounted, until its release.
pub async fn hold(disk: &Disk, holds: &Sender<Hold>) -> zbus::Result<()> {
    let (quiet, is_quiet) = async_channel::bounded(1);
    let take = Hold::Take {
        drive: disk.drive.clone(),
        quiet,
    };
    let unfollowed = |_| zbus::Error::Failure("nothing follows the drives".to_owned());
    holds
        .send(take)
        .await
        .map_err(|error| unfollowed(error.to_string()))?;
    within(2 * MOUNT_TIMEOUT, async {
        is_quiet
            .recv()
            .await
            .map_err(|error| unfollowed(error.to_string()))
    })
    .await
}

/// The root directory of the drive for games `id`, which stays that of this drive once
/// open. Fails when another file system is at `path`.
pub fn open_root(id: &GamesDriveId, path: &Path) -> io::Result<File> {
    let root = File::open(path)?;
    let device = fs::metadata(Path::new(BY_UUID).join(id.to_string()))?;
    if root.metadata()?.dev() == device.rdev() {
        Ok(root)
    } else {
        Err(io::ErrorKind::NotFound.into())
    }
}

/// What the shell follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The USB drives and those for games, which it mounts.
    Player,
    /// The disks that the installer may erase, left as they are.
    Installable,
}

impl Kind {
    fn read(self, devices: &mut Devices) -> Vec<Input> {
        match self {
            Self::Player => vec![
                Input::Drives(devices.drives()),
                Input::GamesDrives(devices.games_drives()),
            ],
            Self::Installable => vec![Input::Disks(devices.installable())],
        }
    }
}

/// Reports the drives of `kind`, now and at each change, for as long as the
/// process lives. Leaves alone the disks that `holds` tells.
pub async fn follow(kind: Kind, holds: Receiver<Hold>, report: impl Fn(Input)) {
    let mut devices = Devices::default();
    let mut reported = kind.read(&mut devices);
    let mut lost = false;
    loop {
        let result = match bus::system_waiting(Some(MOUNT_TIMEOUT)).await {
            Ok(bus) => {
                let following = || lost = false;
                watch(
                    &bus,
                    kind,
                    &holds,
                    &mut devices,
                    &mut reported,
                    &report,
                    following,
                )
                .await
            }
            Err(error) => Err(error),
        };
        if !std::mem::replace(&mut lost, true) {
            let error = result.err().map(|error| error.to_string());
            error!(error, "cannot follow the drives");
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

/// What was asked of udisks2 and ended.
enum Ended {
    /// The mount of a file system, by its attempt.
    Mounted(String, u32, zbus::Result<PathBuf>),
    GivenBack(GivenBack),
}

enum Event {
    Added(OwnedObjectPath, Interfaces),
    Removed(OwnedObjectPath, Vec<String>),
    /// Properties of an interface of the object at the path changed.
    Changed(String, String, Properties),
    /// udisks2 started, or started again.
    Started,
    Held(Hold),
}

impl Event {
    /// What a signal of udisks2 tells; none for one the shell does not read.
    fn read(signal: &Message) -> zbus::Result<Option<Self>> {
        let header = signal.header();
        let body = signal.body();
        Ok(match header.member().map(MemberName::as_str) {
            Some("InterfacesAdded") => {
                let (path, interfaces) = body.deserialize()?;
                Some(Self::Added(path, interfaces))
            }
            Some("InterfacesRemoved") => {
                let (path, interfaces) = body.deserialize()?;
                Some(Self::Removed(path, interfaces))
            }
            Some("PropertiesChanged") => {
                let path = header.path().ok_or(zbus::Error::MissingField)?;
                let (interface, changed, _): (_, _, Vec<String>) = body.deserialize()?;
                Some(Self::Changed(path.to_string(), interface, changed))
            }
            _ => None,
        })
    }
}

/// Follows udisks2 until the bus connection ends; `following` runs once it
/// does.
async fn watch(
    bus: &Connection,
    kind: Kind,
    holds: &Receiver<Hold>,
    devices: &mut Devices,
    reported: &mut [Input],
    report: &impl Fn(Input),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let manager = ObjectManagerProxy::new(bus, DESTINATION, PATH).await?;
    // One stream for every signal: what a drive that comes back tells must
    // not overtake what it told as it went.
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(DESTINATION)
        .path_namespace(PATH)
        .build()?;
    let signals = MessageStream::for_match_rule(rule, bus, None).await?;
    let started = manager.inner().receive_owner_changed().await?;
    let mut events = stream::select(
        signals.filter_map(|signal| {
            let event = signal.and_then(|signal| Event::read(&signal));
            future::ready(
                event
                    .inspect_err(|error| error!(%error, "a signal of udisks2 cannot be read"))
                    .ok()
                    .flatten(),
            )
        }),
        stream::select(
            started.filter_map(|owner| future::ready(owner.map(|_| Event::Started))),
            // The one that sends them ends with the process.
            Box::pin(holds.clone()).map(Event::Held),
        ),
    );
    // Nobody gives back what was lent on a connection that ended.
    for path in std::mem::take(&mut devices.lent).into_keys() {
        devices.mounts.remove(&path);
    }
    list(&manager, devices).await?;
    following();
    let mut under_way: FuturesUnordered<Pin<Box<dyn Future<Output = Ended> + '_>>> =
        FuturesUnordered::new();
    let mut loan = None;
    loop {
        if let Some(loan) = loan.take() {
            under_way.push(Box::pin(
                async move { Ended::GivenBack(lend(bus, loan).await) },
            ));
        }
        let unmounted = match kind {
            Kind::Player => devices.take_unmounted(),
            Kind::Installable => Vec::new(),
        };
        devices.tell_quiet();
        for (path, attempt, access) in unmounted {
            under_way.push(Box::pin(async move {
                let result = mount_for(bus, &path, access).await;
                Ended::Mounted(path, attempt, result)
            }));
        }
        for (drives, reported) in kind.read(devices).into_iter().zip(reported.iter_mut()) {
            if *reported == drives {
                continue;
            }
            if let Input::Drives(usb) = &drives {
                info!(drives = usb.len(), "USB drives");
            } else {
                info!(?drives, "disks");
            }
            reported.clone_from(&drives);
            report(drives);
        }
        let ended = async {
            match under_way.next().await {
                Some(ended) => ended,
                None => future::pending().await,
            }
        };
        match future::select(events.next(), Box::pin(ended)).await {
            Either::Left((None, _)) => return Ok(()),
            Either::Left((Some(Event::Added(path, interfaces)), _)) => {
                devices.add(path.to_string(), &interfaces, true);
            }
            Either::Left((Some(Event::Changed(path, interface, properties)), _)) => {
                devices.update(&path, &interface, &properties);
            }
            Either::Left((Some(Event::Removed(path, interfaces)), _)) => {
                devices.remove(&path, interfaces.iter().map(String::as_str));
            }
            Either::Left((Some(Event::Started), _)) => list(&manager, devices).await?,
            Either::Left((Some(Event::Held(hold)), _)) => loan = devices.hold(hold),
            Either::Right((Ended::GivenBack(ended), _)) => {
                let GivenBack {
                    path,
                    attempt,
                    mount,
                    answer,
                } = ended;
                devices.given_back(&path, attempt, mount);
                answer.send();
            }
            Either::Right((Ended::Mounted(path, attempt, result), _)) => {
                if let Err(error) = &result {
                    warn!(%path, %error, "a drive cannot be mounted");
                }
                devices.mounted(&path, attempt, result.ok());
            }
        }
    }
}

/// Lists anew everything udisks2 has.
async fn list(manager: &ObjectManagerProxy<'_>, devices: &mut Devices) -> zbus::Result<()> {
    let objects = within(CALL_TIMEOUT, async {
        Ok(manager.get_managed_objects().await?)
    })
    .await?;
    devices.replace(
        objects
            .into_iter()
            .map(|(path, interfaces)| (path.to_string(), interfaces)),
    );
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;

    use async_io::block_on;
    use hearth_library::Interruption;
    use hearth_test_inputplumber::SystemBus;
    use hearth_test_udisks::{FakeDrive, FakeUdisks, ForGames};
    use zbus::connection::Builder;

    use super::*;

    pub(crate) const TIMEOUT: Duration = Duration::from_secs(10);
    pub(crate) const USB: FakeDrive = FakeDrive {
        name: "sda",
        bus: "usb",
        label: "GAMES",
        size: 64,
        mounts_at: None,
        for_games: None,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Follows the USB drives on `bus`; returns the reports.
    fn follow(bus: &SystemBus) -> zbus::Result<Receiver<Vec<Drive>>> {
        follow_and_hold(bus).map(|(reports, _)| reports)
    }

    /// Follows the USB drives on `bus`; returns the reports, and where to ask for more.
    pub(crate) fn follow_and_hold(
        bus: &SystemBus,
    ) -> zbus::Result<(Receiver<Vec<Drive>>, Sender<Hold>)> {
        let (holds, held) = async_channel::unbounded();
        let reports = follow_holding(bus, Kind::Player, held, |input| match input {
            Input::Drives(drives) => Some(drives),
            _ => None,
        })?;
        Ok((reports, holds))
    }

    /// Follows udisks2 on `bus` on a thread of its own; returns what `read`
    /// takes from the reports.
    fn follow_kind<T: Send + 'static>(
        bus: &SystemBus,
        kind: Kind,
        read: impl Fn(Input) -> Option<T> + Send + 'static,
    ) -> zbus::Result<Receiver<T>> {
        follow_holding(bus, kind, async_channel::unbounded().1, read)
    }

    fn follow_holding<T: Send + 'static>(
        bus: &SystemBus,
        kind: Kind,
        held: async_channel::Receiver<Hold>,
        read: impl Fn(Input) -> Option<T> + Send + 'static,
    ) -> zbus::Result<Receiver<T>> {
        let bus = block_on(Builder::address(bus.address()).build())?;
        let (sender, reports) = mpsc::channel();
        thread::spawn(move || {
            block_on(async {
                // The test may have ended.
                let report = |input| {
                    if let Some(drives) = read(input) {
                        let _ = sender.send(drives);
                    }
                };
                let mut devices = Devices::default();
                let mut reported = kind.read(&mut devices);
                watch(
                    &bus,
                    kind,
                    &held,
                    &mut devices,
                    &mut reported,
                    &report,
                    || (),
                )
                .await
            })
        });
        Ok(reports)
    }

    #[test]
    fn a_drive_is_reported_once_mounted_and_until_it_goes() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let udisks = FakeUdisks::start(bus.address())?;
        let usb = FakeDrive {
            mounts_at: Some(Path::new("/run/media/games")),
            ..USB
        };
        udisks.plug(&FakeDrive {
            name: "nvme0n1",
            bus: "",
            ..usb
        })?;
        udisks.plug(&usb)?;
        let reports = follow(&bus)?;
        let games = Drive {
            id: DriveId(1),
            label: Some("GAMES".into()),
            size: 64,
            mounts: vec!["/run/media/games".into()],
            plugged_in: false,
        };
        assert_eq!(reports.recv_timeout(TIMEOUT)?, std::slice::from_ref(&games));
        udisks.unplug(usb.name)?;
        assert_eq!(reports.recv_timeout(TIMEOUT)?, []);
        udisks.plug(&usb)?;
        let again = Drive {
            id: DriveId(2),
            plugged_in: true,
            ..games
        };
        assert_eq!(reports.recv_timeout(TIMEOUT)?, [again]);
        Ok(())
    }

    #[test]
    fn a_drive_for_games_is_mounted_to_write_and_stays_away_once_ejected() -> TestResult {
        const ID: &str = "0c2ff6b7-4b1c-4e1a-9d2e-1f0a5c3b7d90";
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let udisks = FakeUdisks::start(bus.address())?;
        let games = FakeDrive {
            name: "nvme1n1",
            bus: "",
            mounts_at: Some(Path::new("/media/hearth-games")),
            for_games: Some(ForGames {
                partition: GAMES_PARTITION,
                uuid: ID,
                link: &Path::new(ERASABLE).join("nvme1n1"),
            }),
            ..USB
        };
        udisks.plug(&games)?;
        let reports = follow_kind(&bus, Kind::Player, |input| match input {
            Input::GamesDrives(drives) => Some(drives.partitions),
            Input::Drives(drives) => panic!("{drives:?}"),
            _ => None,
        })?;
        let next = || {
            loop {
                let partitions = reports.recv_timeout(TIMEOUT)?;
                if partitions.iter().any(|partition| partition.at.is_some()) {
                    return Ok::<_, mpsc::RecvTimeoutError>(partitions);
                }
            }
        };
        let mounted = GamesPartition {
            id: ID.parse()?,
            at: Some("/media/hearth-games".into()),
            is_damaged: false,
            disk: "nvme1n1".into(),
            is_removable: false,
        };
        assert_eq!(next()?, std::slice::from_ref(&mounted));

        let client = block_on(Builder::address(bus.address()).build())?;
        let disk = Disk {
            name: "nvme1n1".into(),
            model: None,
            size: games.size,
            drive: "/org/freedesktop/UDisks2/drives/nvme1n1".into(),
        };
        let another = Disk {
            drive: "/org/freedesktop/UDisks2/drives/another".into(),
            ..disk.clone()
        };
        assert!(block_on(unmount_on(&client, &another)).is_err());
        block_on(unmount_on(&client, &disk))?;
        let ejected = GamesPartition {
            at: None,
            ..mounted.clone()
        };
        assert_eq!(reports.recv_timeout(TIMEOUT)?, [ejected]);
        udisks.unplug(games.name)?;
        udisks.plug(&games)?;
        assert_eq!(next()?, [mounted]);
        Ok(())
    }

    #[test]
    fn the_installer_offers_the_internal_disks_large_enough_and_mounts_nothing() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let udisks = FakeUdisks::start(bus.address())?;
        let link = |name: &str| Path::new(ERASABLE).join(name);
        udisks.plug(&USB)?;
        udisks.connect("small", "Small", 16_000_000_000, &link("mmcblk0"))?;
        udisks.connect(
            "system",
            "Medium",
            64_000_000_000,
            Path::new("/dev/disk/system"),
        )?;
        udisks.connect("console", "Disk 512 ", 512_110_190_592, &link("nvme0n1"))?;
        let disks = follow_kind(&bus, Kind::Installable, |input| match input {
            Input::Disks(disks) => Some(disks),
            _ => None,
        })?;
        let console = Disk {
            name: "nvme0n1".into(),
            model: Some("Disk 512".into()),
            size: 512_110_190_592,
            drive: "/org/freedesktop/UDisks2/drives/console".into(),
        };
        assert_eq!(disks.recv_timeout(TIMEOUT)?, std::slice::from_ref(&console));
        udisks.connect("unnamed", "", 31_268_536_320, &link("mmcblk1"))?;
        let unnamed = Disk {
            name: "mmcblk1".into(),
            model: None,
            size: 31_268_536_320,
            drive: "/org/freedesktop/UDisks2/drives/unnamed".into(),
        };
        assert_eq!(disks.recv_timeout(TIMEOUT)?, [console, unnamed]);
        Ok(())
    }

    #[test]
    fn a_drive_that_cannot_be_mounted_is_reported_without_a_mount() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let udisks = FakeUdisks::start(bus.address())?;
        udisks.plug(&USB)?;
        let drives = follow(&bus)?.recv_timeout(TIMEOUT)?;
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].mounts, Vec::<PathBuf>::new());
        Ok(())
    }

    /// A console with a removable drive, whose file systems, `/block/0` and
    /// so on, are mounted at `mounts`.
    fn devices(mounts: &[Option<&str>], ignored: bool) -> Devices {
        let mut devices = Devices::default();
        let drive = DriveFacts {
            removable: true,
            ..DriveFacts::default()
        };
        devices.objects.entry("/drive".into()).or_default().drive = Some(drive);
        for (index, mount) in mounts.iter().enumerate() {
            let object = Object {
                block: Some(Block {
                    drive: "/drive".into(),
                    label: String::new(),
                    uuid: String::new(),
                    size: 0,
                    ignored,
                    symlinks: Vec::new(),
                }),
                drive: None,
                filesystem: Some(Filesystem {
                    mount_points: mount.map(PathBuf::from).into_iter().collect(),
                    appeared: true,
                }),
                partition: None,
            };
            devices.objects.insert(format!("/block/{index}"), object);
        }
        devices
    }

    #[test]
    fn a_disk_to_erase_counts_as_unplugged_until_it_is_released() {
        let mut devices = devices(&[Some("/run/media/games")], false);
        let link = Path::new(ERASABLE).join("sda");
        for (path, size) in [("/drive", 64), ("/empty", 0)] {
            let drive = devices.objects.entry(path.into()).or_default();
            drive.drive.get_or_insert_default().size = size;
            let disk = devices.objects.entry(format!("{path}_disk")).or_default();
            disk.block = Some(Block {
                drive: path.into(),
                symlinks: vec![link.with_file_name(if size > 0 { "sda" } else { "sdb" })],
                ..Block::default()
            });
        }
        assert_eq!(
            devices.erasable().count(),
            1,
            "one without a card is no disk"
        );
        assert_eq!(devices.take_unmounted(), []);
        assert_eq!(devices.drives().len(), 1);
        let (quiet, is_quiet) = async_channel::bounded(1);
        let drive = "/drive".to_owned();
        devices.hold(Hold::Take { drive, quiet });
        devices.tell_quiet();
        assert_eq!(is_quiet.try_recv(), Ok(()));
        assert_eq!(devices.take_unmounted(), []);
        assert_eq!(devices.drives(), []);
        devices.hold(Hold::Release {
            drive: "/drive".into(),
            erased: false,
        });
        assert_eq!(devices.take_unmounted(), []);
        assert_eq!(devices.drives().len(), 1);
    }

    #[test]
    fn a_disk_is_erased_once_the_mount_under_way_ended_and_its_new_file_system_is_mounted() {
        let mut devices = devices(&[None], false);
        let asked = devices.take_unmounted();
        let [(path, attempt, _)] = asked.as_slice() else {
            unreachable!("{asked:?}")
        };
        let (quiet, is_quiet) = async_channel::bounded(1);
        let drive = "/drive".to_owned();
        devices.hold(Hold::Take { drive, quiet });
        devices.tell_quiet();
        assert!(is_quiet.try_recv().is_err());
        devices.mounted(path, *attempt, None);
        devices.tell_quiet();
        assert_eq!(is_quiet.try_recv(), Ok(()));

        let uuid = OwnedVariant::from(zbus::Str::from("new"));
        devices.update(path, BLOCK, &HashMap::from([("IdUUID".to_owned(), uuid)]));
        assert_eq!(devices.take_unmounted(), []);
        devices.hold(Hold::Release {
            drive: "/drive".into(),
            erased: true,
        });
        assert_eq!(devices.take_unmounted().len(), 1);
    }

    /// Asks `devices` to lend `drive`.
    fn ask(devices: &mut Devices, drive: DriveId) -> (Option<Loan>, Asked) {
        let (lent, is_lent) = async_channel::bounded(1);
        let interrupt = Arc::new(Interrupt::new());
        let loan = devices.hold(Hold::Write {
            drive,
            interrupt: Arc::clone(&interrupt),
            lent,
        });
        (loan, Asked { interrupt, is_lent })
    }

    /// What the one that asked for a drive holds.
    struct Asked {
        interrupt: Arc<Interrupt>,
        is_lent: async_channel::Receiver<Result<Writable, WriteError>>,
    }

    impl Asked {
        fn refusal(&self) -> Option<WriteError> {
            self.is_lent.try_recv().ok()?.err()
        }
    }

    #[test]
    fn the_largest_file_system_that_is_mounted_is_lent_once() -> TestResult {
        let at = [Some("/run/media/boot"), Some("/run/media/a"), None];
        let mut devices = devices(&at, false);
        for (path, size) in [("/block/0", 1), ("/block/1", 9), ("/block/2", 10)] {
            if let Some(object) = devices.objects.get_mut(path) {
                object.block.get_or_insert_default().size = size;
            }
        }
        let asked = devices.take_unmounted();
        devices.mounted("/block/2", asked[0].1, None);
        let before = devices.drives();
        let id = before[0].id;

        assert_eq!(
            ask(&mut devices, DriveId(9)).1.refusal(),
            Some(WriteError::Gone)
        );
        let (loan, asked) = ask(&mut devices, id);
        let loan = loan.map(|loan| (loan.path, loan.attempt, loan.there));
        let Some((path, attempt, there)) = loan else {
            unreachable!("{:?}", asked.refusal())
        };
        assert_eq!(path, "/block/1");
        assert_eq!(
            ask(&mut devices, id).1.refusal(),
            Some(WriteError::Busy),
            "it is lent"
        );
        let unmounted = Properties::from([(
            "MountPoints".to_owned(),
            Variant::from(Vec::<Vec<u8>>::new()).try_into_owned()?,
        )]);
        devices.update(&path, FILESYSTEM, &unmounted);
        assert_eq!(devices.take_unmounted(), []);
        assert_eq!(devices.drives(), before);

        devices.given_back(&path, attempt, Some(Mount::At("/run/media/a".into())));
        assert_eq!(devices.drives(), before);
        assert!(there.is_closed());
        assert_eq!(asked.interrupt.get(), None);
        assert!(ask(&mut devices, id).0.is_some());
        Ok(())
    }

    #[test]
    fn a_drive_without_a_mount_is_not_lent() {
        let mut devices = devices(&[None], false);
        let asked = devices.take_unmounted();
        devices.mounted("/block/0", asked[0].1, None);
        let id = devices.drives()[0].id;
        assert_eq!(
            ask(&mut devices, id).1.refusal(),
            Some(WriteError::ReadOnly)
        );
    }

    #[test]
    fn a_drive_that_goes_while_it_is_lent_ends_the_copy_and_comes_back_as_another() {
        let mut devices = devices(&[Some("/run/media/a")], false);
        devices.take_unmounted();
        let id = devices.drives()[0].id;
        let (loan, asked) = ask(&mut devices, id);
        let object = devices.objects.remove("/block/0").unwrap_or_default();
        devices.forget_gone();
        assert_eq!(asked.interrupt.get(), Some(Interruption::DriveRemoved));
        assert!(loan.as_ref().is_some_and(|loan| loan.there.is_closed()));
        assert_eq!(devices.drives(), []);

        devices.objects.insert("/block/0".into(), object);
        devices.take_unmounted();
        let back = devices.drives();
        assert_ne!(back[0].id, id);
        let attempt = loan.map_or(0, |loan| loan.attempt);
        devices.given_back("/block/0", attempt, Some(Mount::Failed));
        assert_eq!(devices.drives(), back, "it is not the drive that was lent");
    }

    #[test]
    fn a_disk_to_erase_is_waited_for_until_the_copy_to_it_ends() {
        let mut devices = devices(&[Some("/run/media/a")], false);
        devices.take_unmounted();
        let id = devices.drives()[0].id;
        let (loan, asked) = ask(&mut devices, id);
        let (quiet, is_quiet) = async_channel::bounded(1);
        let drive = "/drive".to_owned();
        devices.hold(Hold::Take { drive, quiet });
        devices.tell_quiet();
        assert_eq!(devices.drives(), []);
        assert_eq!(asked.interrupt.get(), Some(Interruption::DriveRemoved));
        assert!(is_quiet.try_recv().is_err());
        let attempt = loan.map_or(0, |loan| loan.attempt);
        devices.given_back("/block/0", attempt, Some(Mount::At("/run/media/a".into())));
        devices.tell_quiet();
        assert_eq!(is_quiet.try_recv(), Ok(()));
        assert_eq!(devices.drives(), []);
    }

    #[test]
    fn a_drive_that_a_shell_left_writable_is_mounted_again() -> TestResult {
        let mut devices = devices(&[Some("/run/media/a"), Some("/run/media/b")], false);
        let asked = devices.take_unmounted_where(|at| at == Path::new("/run/media/a"));
        let [(path, attempt, Access::ReadOnlyAgain)] = asked.as_slice() else {
            return Err(format!("{asked:?}").into());
        };
        assert_eq!(devices.drives(), []);
        devices.mounted(path, *attempt, Some("/run/media/a".into()));
        assert_eq!(devices.take_unmounted_where(|_| true), []);
        assert_eq!(devices.drives()[0].mounts.len(), 2);

        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let (udisks, client, loan, _) = loan(&bus, dir.path(), BUSY_RETRY)?;
        let at = block_on(mount_for(&client, &loan.path, Access::ReadOnlyAgain))?;
        assert_eq!(at, dir.path());
        assert_eq!(udisks.mounts(USB.name)?, ["ro", "ro"]);
        Ok(())
    }

    /// A drive mounted on a bus of its own, and a loan of it that waits for `idle_within` only.
    fn loan(
        bus: &SystemBus,
        dir: &Path,
        idle_within: Duration,
    ) -> Result<(FakeUdisks, Connection, Loan, Asked), Box<dyn std::error::Error>> {
        let udisks = FakeUdisks::start(bus.address())?;
        udisks.plug(&FakeDrive {
            mounts_at: Some(dir),
            ..USB
        })?;
        let client = block_on(Builder::address(bus.address()).build())?;
        let path = format!("/org/freedesktop/UDisks2/block_devices/{}", USB.name);
        block_on(mount(&client, &path, READ_ONLY))?;
        let (there, stays) = async_channel::bounded(1);
        // It never goes.
        std::mem::forget(there);
        let (lent, is_lent) = async_channel::bounded(1);
        let loan = Loan {
            path,
            attempt: 1,
            there: stays,
            lent,
            idle_within,
            idle_after_within: idle_within,
        };
        let interrupt = Arc::new(Interrupt::new());
        Ok((udisks, client, loan, Asked { interrupt, is_lent }))
    }

    #[test]
    fn a_drive_that_something_reads_is_busy_and_stays_as_it_is() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let (udisks, client, loan, asked) = loan(&bus, dir.path(), BUSY_RETRY)?;
        udisks.set_busy(USB.name, true)?;
        let ended = block_on(lend(&client, loan));
        assert_eq!(ended.mount, None);
        ended.answer.send();
        assert_eq!(asked.refusal(), Some(WriteError::Busy));
        assert_eq!(udisks.mounts(USB.name)?, ["ro"]);
        Ok(())
    }

    #[test]
    fn a_drive_that_is_read_at_the_end_of_a_copy_stays_writable_and_says_so() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let (udisks, client, loan, asked) = loan(&bus, dir.path(), BUSY_RETRY)?;
        let (ended, can_be_removed) = block_on(future::join(
            async {
                let ended = lend(&client, loan).await;
                let mount = ended.mount;
                ended.answer.send();
                mount
            },
            async {
                let writable = asked.is_lent.recv().await??;
                udisks.set_busy(USB.name, true)?;
                Ok::<_, Box<dyn std::error::Error>>(writable.give_back().await)
            },
        ));
        assert!(!can_be_removed?);
        assert_eq!(ended, Some(Mount::At(dir.path().into())));
        assert_eq!(udisks.mounts(USB.name)?, ["ro", "rw"]);
        Ok(())
    }

    #[test]
    fn a_drive_that_cannot_be_mounted_again_can_be_removed() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let udisks = FakeUdisks::start(bus.address())?;
        udisks.plug(&FakeDrive {
            mounts_at: Some(dir.path()),
            ..USB
        })?;
        let (reports, holds) = follow_and_hold(&bus)?;
        let id = reports.recv_timeout(TIMEOUT)?[0].id;
        let interrupt = Arc::new(Interrupt::new());
        let writable = block_on(write(id, Arc::clone(&interrupt), &holds))?;
        udisks.refuse(USB.name, Some("ro"))?;
        assert!(block_on(writable.give_back()));
        let drives = reports.recv_timeout(TIMEOUT)?;
        assert_eq!(drives[0].id, id);
        assert_eq!(drives[0].mounts, Vec::<PathBuf>::new(), "it cannot be read");
        assert_eq!(interrupt.get(), None);
        Ok(())
    }

    #[test]
    fn a_drive_of_several_file_systems_is_reported_once_all_are_mounted() {
        let mut devices = devices(&[None, None], false);
        let asked = devices.take_unmounted();
        let [(first, one, _), (second, two, _)] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        devices.mounted(first, *one, Some("/run/media/boot".into()));
        assert_eq!(devices.drives(), []);
        devices.mounted(second, *two, None);
        let drives = devices.drives();
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].mounts, [PathBuf::from("/run/media/boot")]);
        assert!(drives[0].plugged_in);
    }

    #[test]
    fn a_drive_reported_stays_while_another_file_system_mounts() {
        let mut devices = devices(&[None], false);
        let asked = devices.take_unmounted();
        devices.mounted("/block/0", asked[0].1, None);
        let id = devices.drives()[0].id;
        let first = devices.objects.remove("/block/0").unwrap_or_default();
        let second = Object {
            block: first.block.as_ref().map(|block| Block {
                drive: block.drive.clone(),
                ..Block::default()
            }),
            filesystem: Some(Filesystem::default()),
            ..Object::default()
        };
        devices.objects.insert("/block/0".into(), first);
        devices.objects.insert("/block/1".into(), second);
        let asked = devices.take_unmounted();
        assert_eq!(devices.drives()[0].id, id, "it is still there");
        devices.mounted("/block/1", asked[0].1, Some("/run/media/games".into()));
        let drives = devices.drives();
        assert_eq!(drives[0].id, id);
        assert_eq!(drives[0].mounts, [PathBuf::from("/run/media/games")]);
    }

    /// The interfaces of a USB drive whose file system, `block`, is mounted
    /// at `mount_point`, by the paths of `devices`.
    fn listed(
        block: &'static str,
        mount_point: Option<&str>,
    ) -> Result<[(&'static str, Interfaces); 2], zbus::Error> {
        let points: Vec<Vec<u8>> = mount_point
            .iter()
            .map(|at| at.as_bytes().to_vec())
            .collect();
        let points = Variant::from(points).try_into_owned()?;
        let drive = Variant::from(OwnedObjectPath::try_from("/drive")?).try_into_owned()?;
        let usb = Variant::from("usb").try_into_owned()?;
        let interface = |name: &'static str, property: &str, value| {
            Ok::<_, zbus::Error>((
                OwnedInterfaceName::try_from(name)?,
                Properties::from([(property.to_owned(), value)]),
            ))
        };
        Ok([
            (
                "/drive",
                HashMap::from([interface(DRIVE, "ConnectionBus", usb)?]),
            ),
            (
                block,
                HashMap::from([
                    interface(BLOCK, "Drive", drive)?,
                    interface(FILESYSTEM, "MountPoints", points)?,
                ]),
            ),
        ])
    }

    #[test]
    fn a_new_start_of_udisks2_keeps_the_drives_it_still_has_mounted() -> TestResult {
        const AT: &str = "/run/media/games";
        let mut devices = devices(&[None], false);
        let asked = devices.take_unmounted();
        devices.replace(listed("/block/0", None)?);
        let again = devices.take_unmounted();
        devices.mounted("/block/0", asked[0].1, None);
        devices.mounted("/block/0", again[0].1, Some(AT.into()));
        let before = devices.drives();
        assert!(before[0].plugged_in, "it was not announced yet");

        devices.replace(listed("/block/0", Some(AT))?);
        assert_eq!(devices.take_unmounted(), []);
        assert_eq!(devices.drives(), before);

        devices.replace(listed("/block/0", None)?);
        let asked = devices.take_unmounted();
        assert_eq!(devices.drives(), [], "it was unplugged meanwhile");
        devices.mounted("/block/0", asked[0].1, Some(AT.into()));
        assert_ne!(devices.drives()[0].id, before[0].id);
        Ok(())
    }

    #[test]
    fn a_drive_back_under_another_name_after_udisks2_restarts_is_another_connection() -> TestResult
    {
        let mut devices = devices(&[Some("/run/media/games")], false);
        devices.take_unmounted();
        let before = devices.drives();
        assert_eq!(before.len(), 1);

        devices.replace(listed("/block/1", None)?);
        let asked = devices.take_unmounted();
        assert_eq!(devices.drives(), [], "the drive reported is gone");
        devices.mounted("/block/1", asked[0].1, Some("/run/media/games1".into()));
        assert_ne!(devices.drives()[0].id, before[0].id);
        Ok(())
    }

    #[test]
    fn a_mount_that_failed_is_asked_again_after_udisks2_restarts() -> TestResult {
        let mut devices = devices(&[None], false);
        let asked = devices.take_unmounted();
        devices.mounted("/block/0", asked[0].1, None);
        assert_eq!(devices.take_unmounted(), []);
        devices.replace(listed("/block/0", None)?);
        assert_eq!(devices.take_unmounted().len(), 1);
        Ok(())
    }

    #[test]
    fn a_job_of_udisks2_leaves_nothing() -> TestResult {
        let mut devices = Devices::default();
        let job = OwnedInterfaceName::try_from("org.freedesktop.UDisks2.Job")?;
        let interfaces = HashMap::from([(job, Properties::new())]);
        devices.add("/jobs/1".into(), &interfaces, true);
        assert!(devices.objects.is_empty());
        Ok(())
    }

    #[test]
    fn a_mount_asked_before_the_drive_went_does_not_count_for_its_return() {
        let mut devices = devices(&[None], false);
        let before = devices.take_unmounted();
        let object = devices.objects.remove("/block/0").unwrap_or_default();
        devices.forget_gone();
        devices.objects.insert("/block/0".into(), object);
        let after = devices.take_unmounted();
        devices.mounted("/block/0", before[0].1, None);
        assert_eq!(devices.drives(), [], "the new mount has not ended");
        devices.mounted("/block/0", after[0].1, Some("/run/media/games".into()));
        assert_eq!(devices.drives().len(), 1);
    }

    #[test]
    fn a_drive_follows_what_udisks2_changes() -> TestResult {
        let mut devices = devices(&[None], false);
        let asked = devices.take_unmounted();
        devices.mounted("/block/0", asked[0].1, None);
        assert_eq!(devices.drives()[0].mounts, Vec::<PathBuf>::new());

        let property = |name: &str, value| Properties::from([(name.to_owned(), value)]);
        let size = property("Size", OwnedVariant::from(64u64));
        devices.update("/drive", DRIVE, &size);
        let mounted: Vec<Vec<u8>> = vec![b"/run/media/games\0".to_vec()];
        let value = Variant::from(mounted).try_into_owned()?;
        let mounted = property("MountPoints", value);
        devices.update("/block/0", FILESYSTEM, &mounted);
        assert_eq!(devices.take_unmounted(), [], "it is mounted after all");
        let drives = devices.drives();
        assert_eq!(drives[0].size, 64);
        assert_eq!(drives[0].mounts, [PathBuf::from("/run/media/games")]);
        Ok(())
    }

    #[test]
    fn the_drive_the_console_runs_from_does_not_count() {
        let removable = |mounts: &[_], ignored| devices(mounts, ignored).removable().len();
        assert_eq!(removable(&[None], false), 1);
        assert_eq!(removable(&[None], true), 0);
        assert_eq!(removable(&[Some("/boot"), None], false), 0);
        let mut mounted = devices(&[None], false);
        mounted.take_unmounted();
        if let Some(object) = mounted.objects.get_mut("/block/0")
            && let Some(filesystem) = &mut object.filesystem
        {
            filesystem.mount_points.push("/mnt/games".into());
        }
        assert_eq!(mounted.removable().len(), 1, "a mount of the shell's own");
        assert_eq!(
            removable(&[Some("/run/media/games")], false),
            1,
            "a mount that an earlier shell left"
        );
    }
}
