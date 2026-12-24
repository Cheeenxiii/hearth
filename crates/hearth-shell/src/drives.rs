//! The USB drives connected to the console, through udisks2
//! (`docs/design/feedback.md`, "USB drives").
//!
//! udisks2 lists the block devices and the drives they belong to. The shell
//! asks it to mount each file system of a removable drive, always read-only,
//! so that a drive can be unplugged at any time; nothing unmounts one before.
//! [`follow`] reports the drives after each change, once their file systems
//! are mounted: what reads a drive, an import or an update, reads it from
//! there.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_io::Timer;
use futures_util::StreamExt;
use futures_util::future::{self, Either};
use futures_util::stream::{self, FuturesUnordered};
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
/// udisks2's error for a file system mounted meanwhile.
const ALREADY_MOUNTED: &str = "org.freedesktop.UDisks2.Error.AlreadyMounted";
const MOUNT_OPTIONS: &str = "ro,nosuid,nodev,noexec";
/// A large drive that was not unplugged cleanly takes a while to mount.
const MOUNT_TIMEOUT: Duration = Duration::from_secs(60);
/// Where the image links each disk that the installer may erase, by its name.
const INSTALLABLE: &str = "/dev/hearth/install";
/// The smallest disk the installer offers, in bytes: one sold as 32 GB holds
/// a little less.
const MINIMUM_INSTALLABLE: u64 = 30_000_000_000;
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

type Properties = HashMap<String, OwnedVariant>;
/// The interfaces of an object, with their properties.
type Interfaces = HashMap<OwnedInterfaceName, Properties>;

/// The interfaces of a udisks2 object that the shell reads.
#[derive(Debug, Default)]
struct Object {
    block: Option<Block>,
    drive: Option<DriveFacts>,
    filesystem: Option<Filesystem>,
}

#[derive(Debug, Default)]
struct Block {
    /// The object of its drive.
    drive: String,
    label: String,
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

impl Object {
    fn is_empty(&self) -> bool {
        self.block.is_none() && self.drive.is_none() && self.filesystem.is_none()
    }

    fn add(&mut self, interface: &str, appeared: bool) {
        match interface {
            BLOCK => self.block = Some(Block::default()),
            DRIVE => self.drive = Some(DriveFacts::default()),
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
        if let Some(object) = self.objects.get_mut(path) {
            object.update(interface, properties);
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
        let known = &mut self.known;
        self.mounts.retain(|path, mount| match mount {
            // A mount may have failed because udisks2 stopped.
            Mount::Asked(_) | Mount::Failed => false,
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
        self.mounts.retain(|path, _| {
            objects
                .get(path)
                .is_some_and(|object| object.filesystem.is_some())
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

    /// The internal disks large enough for the system, but for the one it
    /// runs from.
    fn installable(&self) -> Vec<Disk> {
        self.objects
            .values()
            .filter_map(|object| {
                let block = object.block.as_ref()?;
                let link = block.symlinks.iter().find(|link| {
                    link.parent()
                        .is_some_and(|parent| parent == Path::new(INSTALLABLE))
                })?;
                let drive = self.drive(&block.drive)?;
                if drive.is_removable() || drive.size < MINIMUM_INSTALLABLE {
                    return None;
                }
                Some(Disk {
                    name: link.file_name()?.to_str()?.to_owned(),
                    model: Some(drive.model.trim().to_owned()).filter(|model| !model.is_empty()),
                    size: drive.size,
                })
            })
            .collect()
    }

    /// The file systems to mount, each with its attempt: those of the drives,
    /// but for those mounted already, by a previous shell or after the wait
    /// for their mount ended. They count as asked from now on.
    fn take_unmounted(&mut self) -> Vec<(String, u32)> {
        let mut asked = Vec::new();
        for path in self.removable().into_values().flatten() {
            if !matches!(self.mounts.get(&path), None | Some(Mount::Failed)) {
                continue;
            }
            let mounted = self
                .objects
                .get(&path)
                .and_then(|object| object.filesystem.as_ref()?.mount_points.first());
            if let Some(at) = mounted {
                self.mounts.insert(path, Mount::At(at.clone()));
            } else if !self.mounts.contains_key(&path) {
                self.attempts += 1;
                asked.push((path.clone(), self.attempts));
                self.mounts.insert(path, Mount::Asked(self.attempts));
            }
        }
        asked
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
                    Some(Mount::Failed) => {}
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

/// Mounts the file system `path` read-only; where it is.
async fn mount(bus: &Connection, path: &str) -> zbus::Result<PathBuf> {
    let filesystem = Proxy::new(bus, DESTINATION, path, FILESYSTEM).await?;
    let options = HashMap::from([
        ("options", Variant::from(MOUNT_OPTIONS)),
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

/// What the shell follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The USB drives, which it mounts.
    Usb,
    /// The disks that the installer may erase, left as they are.
    Installable,
}

impl Kind {
    fn read(self, devices: &mut Devices) -> Input {
        match self {
            Self::Usb => Input::Drives(devices.drives()),
            Self::Installable => Input::Disks(devices.installable()),
        }
    }
}

/// Reports the drives of `kind`, now and at each change, for as long as the
/// process lives.
pub async fn follow(kind: Kind, report: impl Fn(Input)) {
    let mut devices = Devices::default();
    let mut reported = kind.read(&mut devices);
    let mut lost = false;
    loop {
        let result = match bus::system_waiting(Some(MOUNT_TIMEOUT)).await {
            Ok(bus) => {
                let following = || lost = false;
                watch(&bus, kind, &mut devices, &mut reported, &report, following).await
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

enum Event {
    Added(OwnedObjectPath, Interfaces),
    Removed(OwnedObjectPath, Vec<String>),
    /// Properties of an interface of the object at the path changed.
    Changed(String, String, Properties),
    /// udisks2 started, or started again.
    Started,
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
    devices: &mut Devices,
    reported: &mut Input,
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
        started.filter_map(|owner| future::ready(owner.map(|_| Event::Started))),
    );
    list(&manager, devices).await?;
    following();
    let mut mounting = FuturesUnordered::new();
    loop {
        let unmounted = match kind {
            Kind::Usb => devices.take_unmounted(),
            Kind::Installable => Vec::new(),
        };
        let unmounted = unmounted.into_iter();
        mounting.extend(unmounted.map(|(path, attempt)| async move {
            let result = mount(bus, &path).await;
            (path, attempt, result)
        }));
        let drives = kind.read(devices);
        if *reported != drives {
            if let Input::Drives(usb) = &drives {
                info!(drives = usb.len(), "USB drives");
            } else {
                info!(?drives, "internal disks");
            }
            reported.clone_from(&drives);
            report(drives);
        }
        let mounted = async {
            match mounting.next().await {
                Some(mounted) => mounted,
                None => future::pending().await,
            }
        };
        match future::select(events.next(), Box::pin(mounted)).await {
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
            Either::Right(((path, attempt, result), _)) => {
                if let Err(error) = &result {
                    warn!(%path, %error, "a USB drive cannot be mounted");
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
mod tests {
    use std::path::Path;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;

    use async_io::block_on;
    use hearth_test_inputplumber::SystemBus;
    use hearth_test_udisks::{FakeDrive, FakeUdisks};
    use zbus::connection::Builder;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(10);
    const USB: FakeDrive = FakeDrive {
        name: "sda",
        bus: "usb",
        label: "GAMES",
        size: 64,
        mounts_at: None,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Follows the USB drives on `bus`; returns the reports.
    fn follow(bus: &SystemBus) -> zbus::Result<Receiver<Vec<Drive>>> {
        follow_kind(bus, Kind::Usb, |input| match input {
            Input::Drives(drives) => Some(drives),
            _ => None,
        })
    }

    /// Follows udisks2 on `bus` on a thread of its own; returns what `read`
    /// takes from the reports.
    fn follow_kind<T: Send + 'static>(
        bus: &SystemBus,
        kind: Kind,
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
                watch(&bus, kind, &mut devices, &mut reported, &report, || ()).await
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
    fn the_installer_offers_the_internal_disks_large_enough_and_mounts_nothing() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let udisks = FakeUdisks::start(bus.address())?;
        let link = |name: &str| Path::new(INSTALLABLE).join(name);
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
        };
        assert_eq!(disks.recv_timeout(TIMEOUT)?, std::slice::from_ref(&console));
        udisks.connect("unnamed", "", 31_268_536_320, &link("mmcblk1"))?;
        let unnamed = Disk {
            name: "mmcblk1".into(),
            model: None,
            size: 31_268_536_320,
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
                    ignored,
                    symlinks: Vec::new(),
                }),
                drive: None,
                filesystem: Some(Filesystem {
                    mount_points: mount.map(PathBuf::from).into_iter().collect(),
                    appeared: true,
                }),
            };
            devices.objects.insert(format!("/block/{index}"), object);
        }
        devices
    }

    #[test]
    fn a_drive_of_several_file_systems_is_reported_once_all_are_mounted() {
        let mut devices = devices(&[None, None], false);
        let asked = devices.take_unmounted();
        let [(first, one), (second, two)] = asked.as_slice() else {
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
