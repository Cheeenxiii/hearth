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
use std::path::PathBuf;
use std::time::Duration;

use async_io::Timer;
use futures_util::StreamExt;
use futures_util::future::{self, Either};
use futures_util::stream::{self, FuturesUnordered};
use tracing::{error, info, warn};
use zbus::fdo::ObjectManagerProxy;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

use crate::bus::{self, CALL_TIMEOUT, RECONNECT_AFTER, within};
use crate::state::Input;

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

/// The interfaces of a udisks2 object that the shell reads.
#[derive(Debug, Default)]
struct Object {
    block: Option<Block>,
    drive: Option<DriveFacts>,
    filesystem: Option<Filesystem>,
}

#[derive(Debug)]
struct Block {
    /// The object of its drive.
    drive: String,
    label: String,
    ignored: bool,
}

#[derive(Debug)]
struct DriveFacts {
    removable: bool,
    size: u64,
}

#[derive(Debug)]
struct Filesystem {
    /// Where it was mounted when udisks2 told of it.
    mount_points: Vec<PathBuf>,
}

fn read<T: TryFrom<OwnedVariant>>(properties: &Properties, name: &str) -> Option<T> {
    let value = properties.get(name)?.try_clone().ok()?;
    T::try_from(value).ok()
}

impl Object {
    fn add(&mut self, interface: &str, properties: &Properties) {
        match interface {
            BLOCK => {
                self.block = read(properties, "Drive").map(|drive: OwnedObjectPath| Block {
                    drive: drive.to_string(),
                    label: read(properties, "IdLabel").unwrap_or_default(),
                    ignored: read(properties, "HintIgnore").unwrap_or_default(),
                });
            }
            DRIVE => {
                let bus: String = read(properties, "ConnectionBus").unwrap_or_default();
                self.drive = Some(DriveFacts {
                    removable: read(properties, "Removable").unwrap_or_default() || bus == "usb",
                    size: read(properties, "Size").unwrap_or_default(),
                });
            }
            FILESYSTEM => {
                self.filesystem = Some(Filesystem {
                    mount_points: read(properties, "MountPoints").map_or_else(Vec::new, paths),
                });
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
    Asked,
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
}

impl Devices {
    fn add<'a>(
        &mut self,
        path: String,
        interfaces: impl IntoIterator<Item = (&'a str, &'a Properties)>,
    ) {
        let object = self.objects.entry(path).or_default();
        for (interface, properties) in interfaces {
            object.add(interface, properties);
        }
    }

    fn remove<'a>(&mut self, path: &str, interfaces: impl IntoIterator<Item = &'a str>) {
        if let Some(object) = self.objects.get_mut(path) {
            for interface in interfaces {
                object.remove(interface);
            }
        }
        self.forget_gone();
    }

    /// Forgets what udisks2 told before it started again; the mounts it does
    /// not know any more are gone.
    fn forget_all(&mut self) {
        self.objects.clear();
        self.mounts.retain(|_, mount| *mount != Mount::Asked);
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
                    .is_some_and(|drive| drive.removable)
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

    /// Whether the system itself mounted one of `filesystems`.
    fn holds_the_system(&self, filesystems: &[String]) -> bool {
        filesystems
            .iter()
            .filter_map(|path| self.objects.get(path)?.filesystem.as_ref())
            .flat_map(|filesystem| &filesystem.mount_points)
            .any(|mount| !mount.starts_with(SESSION_MOUNTS))
    }

    fn drive(&self, path: &str) -> Option<&DriveFacts> {
        self.objects.get(path)?.drive.as_ref()
    }

    /// The file systems to mount: those of the drives, but for the mounts a
    /// previous shell left. They count as asked from now on.
    fn take_unmounted(&mut self) -> Vec<String> {
        let mut asked = Vec::new();
        for path in self.removable().into_values().flatten() {
            if self.mounts.contains_key(&path) {
                continue;
            }
            let left = self
                .objects
                .get(&path)
                .and_then(|object| object.filesystem.as_ref()?.mount_points.first());
            let mount = match left {
                Some(at) => Mount::At(at.clone()),
                None => {
                    asked.push(path.clone());
                    Mount::Asked
                }
            };
            self.mounts.insert(path, mount);
        }
        asked
    }

    /// A mount ended, unless the drive went meanwhile.
    fn mounted(&mut self, path: &str, at: Option<PathBuf>) {
        if let Some(mount) = self.mounts.get_mut(path) {
            *mount = at.map_or(Mount::Failed, Mount::At);
        }
    }

    /// The drives, in the order they were connected: those with a mounted
    /// file system, and those none of whose file systems could be mounted.
    /// `plugged_in` tells how those not known before came.
    fn drives(&mut self, plugged_in: bool) -> Vec<Drive> {
        let mut drives = Vec::new();
        for (path, filesystems) in self.removable() {
            let mut mounts = Vec::new();
            let mut label = None;
            let mut waits = false;
            for filesystem in &filesystems {
                match self.mounts.get(filesystem) {
                    Some(Mount::At(at)) => {
                        mounts.push(at.clone());
                        label = label.or_else(|| {
                            let block = self.objects.get(filesystem)?.block.as_ref()?;
                            Some(block.label.clone()).filter(|label| !label.is_empty())
                        });
                    }
                    Some(Mount::Asked) | None => waits = true,
                    Some(Mount::Failed) => {}
                }
            }
            if mounts.is_empty() && waits {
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

/// Reports the drives, now and at each change, for as long as the process
/// lives.
pub async fn follow(report: impl Fn(Input)) {
    let mut devices = Devices::default();
    let mut reported = Vec::new();
    let mut lost = false;
    loop {
        let result = match bus::system(MOUNT_TIMEOUT).await {
            Ok(bus) => watch(&bus, &mut devices, &mut reported, &report, || lost = false).await,
            Err(error) => Err(error),
        };
        if !std::mem::replace(&mut lost, true) {
            let error = result.err().map(|error| error.to_string());
            error!(error, "cannot follow USB drives");
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

enum Event {
    Added(String, HashMap<String, Properties>),
    Removed(String, Vec<String>),
    /// udisks2 started, or started again.
    Started,
}

/// Follows udisks2 until the bus connection ends; `following` runs once it
/// does.
async fn watch(
    bus: &Connection,
    devices: &mut Devices,
    reported: &mut Vec<Drive>,
    report: &impl Fn(Input),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let manager = ObjectManagerProxy::new(bus, DESTINATION, PATH).await?;
    let added = manager.receive_interfaces_added().await?;
    let removed = manager.receive_interfaces_removed().await?;
    let started = manager.inner().receive_owner_changed().await?;
    let mut events = stream::select(
        stream::select(
            added.filter_map(|signal| {
                let body = signal.message().body();
                let read = body.deserialize::<(OwnedObjectPath, _)>();
                future::ready(readable(
                    read.map(|(path, interfaces)| Event::Added(path.to_string(), interfaces)),
                ))
            }),
            removed.filter_map(|signal| {
                let body = signal.message().body();
                let read = body.deserialize::<(OwnedObjectPath, _)>();
                future::ready(readable(read.map(|(path, interfaces)| {
                    Event::Removed(path.to_string(), interfaces)
                })))
            }),
        ),
        started.filter_map(|owner| future::ready(owner.map(|_| Event::Started))),
    );
    list(&manager, devices).await?;
    following();
    let mut mounting = FuturesUnordered::new();
    let mut plugged_in = false;
    loop {
        mounting.extend(devices.take_unmounted().into_iter().map(|path| async {
            let result = mount(bus, &path).await;
            (path, result)
        }));
        let drives = devices.drives(plugged_in);
        if drives != *reported {
            info!(drives = drives.len(), "USB drives");
            reported.clone_from(&drives);
            report(Input::Drives(drives));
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
                plugged_in = true;
                let interfaces = interfaces
                    .iter()
                    .map(|(name, properties)| (name.as_str(), properties));
                devices.add(path, interfaces);
            }
            Either::Left((Some(Event::Removed(path, interfaces)), _)) => {
                devices.remove(&path, interfaces.iter().map(String::as_str));
            }
            Either::Left((Some(Event::Started), _)) => list(&manager, devices).await?,
            Either::Right(((path, result), _)) => {
                if let Err(error) = &result {
                    warn!(%path, %error, "a USB drive cannot be mounted");
                }
                devices.mounted(&path, result.ok());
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
    devices.forget_all();
    for (path, interfaces) in objects {
        let interfaces = interfaces
            .iter()
            .map(|(name, properties)| (name.as_str(), properties));
        devices.add(path.to_string(), interfaces);
    }
    devices.forget_gone();
    Ok(())
}

fn readable(event: zbus::Result<Event>) -> Option<Event> {
    event
        .inspect_err(|error| error!(%error, "a signal of udisks2 cannot be read"))
        .ok()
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

    /// Follows udisks2 on `bus` on a thread of its own; returns the reports.
    fn follow(bus: &SystemBus) -> zbus::Result<Receiver<Vec<Drive>>> {
        let bus = block_on(Builder::address(bus.address()).build())?;
        let (sender, reports) = mpsc::channel();
        thread::spawn(move || {
            block_on(async {
                // The test may have ended.
                let report = |input| {
                    if let Input::Drives(drives) = input {
                        let _ = sender.send(drives);
                    }
                };
                let mut devices = Devices::default();
                watch(&bus, &mut devices, &mut Vec::new(), &report, || ()).await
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

    /// The removable drives of a console with one, whose file systems are
    /// mounted at `mounts`.
    fn removable(mounts: &[Option<&str>], ignored: bool) -> usize {
        let mut devices = Devices::default();
        let drive = DriveFacts {
            removable: true,
            size: 0,
        };
        devices.objects.entry("/drive".into()).or_default().drive = Some(drive);
        for (index, mount) in mounts.iter().enumerate() {
            let object = Object {
                block: Some(Block {
                    drive: "/drive".into(),
                    label: String::new(),
                    ignored,
                }),
                drive: None,
                filesystem: Some(Filesystem {
                    mount_points: mount.map(PathBuf::from).into_iter().collect(),
                }),
            };
            devices.objects.insert(format!("/block/{index}"), object);
        }
        devices.removable().len()
    }

    #[test]
    fn the_drive_the_console_runs_from_does_not_count() {
        assert_eq!(removable(&[None], false), 1);
        assert_eq!(removable(&[None], true), 0);
        assert_eq!(removable(&[Some("/boot"), None], false), 0);
        assert_eq!(
            removable(&[Some("/run/media/games")], false),
            1,
            "a mount that an earlier shell left"
        );
    }
}
