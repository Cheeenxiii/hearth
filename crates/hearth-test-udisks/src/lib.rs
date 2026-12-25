//! Test support: a fake udisks2, as the drive client of the shell sees it.
//!
//! Drives come and go as a test asks. A mount changes nothing on the
//! machine: it answers with the directory that the test gave. As udisks2
//! does, it shows a job on the bus while it mounts.

use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use async_io::block_on;
use zbus::connection::Builder;
use zbus::fdo::ObjectManager;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, ObjectPath, ObjectServer, OwnedObjectPath, OwnedVariant};

const NAME: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";

/// udisks2 on a system bus, until it is dropped.
pub struct FakeUdisks {
    bus: Connection,
}

/// A drive with one file system.
#[derive(Clone, Copy)]
pub struct FakeDrive<'a> {
    /// Tells it from the other drives, in the names of its objects.
    pub name: &'a str,
    /// What it is connected through, such as `usb`.
    pub bus: &'a str,
    pub label: &'a str,
    /// In bytes.
    pub size: u64,
    /// Where a mount puts its file system; none when it cannot be mounted.
    pub mounts_at: Option<&'a Path>,
    /// What tells a drive that Hearth prepared for games.
    pub for_games: Option<ForGames<'a>>,
}

#[derive(Clone, Copy)]
pub struct ForGames<'a> {
    /// The type of its partition.
    pub partition: &'a str,
    /// The UUID of its file system.
    pub uuid: &'a str,
    /// Another name of its disk in `/dev`.
    pub link: &'a Path,
}

impl FakeUdisks {
    /// Starts it on the bus at `address`.
    pub fn start(address: &str) -> zbus::Result<Self> {
        let bus = Builder::address(address)
            .serve_at(ROOT, ObjectManager)
            .name(NAME)
            .build();
        let bus = block_on(bus)?;
        Ok(Self { bus })
    }

    pub fn plug(&self, drive: &FakeDrive) -> zbus::Result<()> {
        let (path, block) = paths(drive.name)?;
        let facts = Drive {
            bus: drive.bus.into(),
            model: String::new(),
            size: drive.size,
        };
        let filesystem = Filesystem {
            mounts_at: drive.mounts_at.map(Path::to_owned),
            mounted: false,
            for_games: drive.for_games.is_some(),
            mounts: Vec::new(),
            refused: None,
            is_busy: false,
        };
        let device = Block {
            drive: path.clone(),
            label: drive.label.into(),
            uuid: drive.for_games.map_or("", |games| games.uuid).into(),
            size: drive.size,
            symlinks: Vec::new(),
        };
        let games = drive.for_games.map(|games| {
            let disk = Block {
                drive: path.clone(),
                label: String::new(),
                uuid: String::new(),
                size: drive.size,
                symlinks: vec![games.link.to_owned()],
            };
            (disk, games.partition.to_owned())
        });
        let server = self.bus.object_server();
        block_on(async {
            server.at(&path, facts).await?;
            if let Some((disk, kind)) = games {
                server.at(whole_disk(&block)?, disk).await?;
                server.at(&block, Partition { kind }).await?;
            }
            server.at(&block, device).await?;
            server.at(&block, filesystem).await?;
            Ok(())
        })
    }

    /// Connects a disk without a file system, which `/dev` also names `link`.
    pub fn connect(&self, name: &str, model: &str, size: u64, link: &Path) -> zbus::Result<()> {
        let (path, block) = paths(name)?;
        let facts = Drive {
            bus: String::new(),
            model: model.into(),
            size,
        };
        let device = Block {
            drive: path.clone(),
            label: String::new(),
            uuid: String::new(),
            size,
            symlinks: vec![link.to_owned()],
        };
        let server = self.bus.object_server();
        block_on(async {
            server.at(&path, facts).await?;
            server.at(&block, device).await?;
            Ok(())
        })
    }

    /// How the file system of the drive `name` was mounted so far: `ro` or `rw`.
    pub fn mounts(&self, name: &str) -> zbus::Result<Vec<&'static str>> {
        self.with_filesystem(name, |filesystem| filesystem.mounts.clone())
    }

    /// Makes the mounts of a drive with this `access`, `ro` or `rw`, fail from now on.
    pub fn refuse(&self, name: &str, access: Option<&'static str>) -> zbus::Result<()> {
        self.with_filesystem(name, |filesystem| filesystem.refused = access)
    }

    /// Whether something reads the drive `name`, which cannot be unmounted then.
    pub fn set_busy(&self, name: &str, is_busy: bool) -> zbus::Result<()> {
        self.with_filesystem(name, |filesystem| filesystem.is_busy = is_busy)
    }

    fn with_filesystem<T>(
        &self,
        name: &str,
        run: impl FnOnce(&mut Filesystem) -> T,
    ) -> zbus::Result<T> {
        let (_, block) = paths(name)?;
        let server = self.bus.object_server();
        block_on(async {
            let filesystem = server.interface::<_, Filesystem>(&block).await?;
            Ok(run(&mut *filesystem.get_mut().await))
        })
    }

    pub fn unplug(&self, name: &str) -> zbus::Result<()> {
        let (path, block) = paths(name)?;
        let server = self.bus.object_server();
        block_on(async {
            // A disk without partitions has none.
            if server.interface::<_, Filesystem>(&block).await.is_ok() {
                server.remove::<Filesystem, _>(&block).await?;
            }
            if server.interface::<_, Partition>(&block).await.is_ok() {
                server.remove::<Partition, _>(&block).await?;
                server.remove::<Block, _>(whole_disk(&block)?).await?;
            }
            server.remove::<Block, _>(&block).await?;
            server.remove::<Drive, _>(&path).await?;
            Ok(())
        })
    }
}

/// The objects of the drive `name` and of its file system.
fn paths(name: &str) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)> {
    let object = |kind| ObjectPath::try_from(format!("{ROOT}/{kind}/{name}"));
    Ok((object("drives")?.into(), object("block_devices")?.into()))
}

/// The object of the disk that holds the partition `block`.
fn whole_disk(block: &OwnedObjectPath) -> zbus::Result<OwnedObjectPath> {
    Ok(ObjectPath::try_from(format!("{block}_disk"))?.into())
}

/// A path as udisks2 gives it: bytes that end with a zero.
fn bytes(path: &Path) -> Vec<u8> {
    [path.as_os_str().as_bytes(), b"\0"].concat()
}

struct Drive {
    bus: String,
    model: String,
    size: u64,
}

#[zbus::interface(name = "org.freedesktop.UDisks2.Drive")]
impl Drive {
    #[zbus(property)]
    fn connection_bus(&self) -> &str {
        &self.bus
    }

    #[zbus(property)]
    fn model(&self) -> &str {
        &self.model
    }

    /// False for a USB disk: only its medium could be.
    #[zbus(property)]
    fn removable(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn size(&self) -> u64 {
        self.size
    }
}

struct Block {
    drive: OwnedObjectPath,
    label: String,
    uuid: String,
    size: u64,
    symlinks: Vec<PathBuf>,
}

#[zbus::interface(name = "org.freedesktop.UDisks2.Block")]
impl Block {
    #[zbus(property)]
    fn drive(&self) -> OwnedObjectPath {
        self.drive.clone()
    }

    #[zbus(property)]
    fn id_label(&self) -> &str {
        &self.label
    }

    #[zbus(property, name = "IdUUID")]
    fn id_uuid(&self) -> &str {
        &self.uuid
    }

    #[zbus(property)]
    fn size(&self) -> u64 {
        self.size
    }

    #[zbus(property)]
    fn symlinks(&self) -> Vec<Vec<u8>> {
        self.symlinks.iter().map(|link| bytes(link)).collect()
    }

    #[zbus(property)]
    fn hint_ignore(&self) -> bool {
        false
    }
}

struct Partition {
    kind: String,
}

#[zbus::interface(name = "org.freedesktop.UDisks2.Partition")]
impl Partition {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> &str {
        &self.kind
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.UDisks2.Error")]
enum Refusal {
    #[zbus(error)]
    Bus(zbus::Error),
    AlreadyMounted(String),
    DeviceBusy(String),
    Failed(String),
    NotMounted(String),
    OptionNotPermitted(String),
}

/// A mount under way.
struct Job;

#[zbus::interface(name = "org.freedesktop.UDisks2.Job")]
impl Job {
    #[zbus(property)]
    fn operation(&self) -> &str {
        "filesystem-mount"
    }
}

struct Filesystem {
    mounts_at: Option<PathBuf>,
    mounted: bool,
    for_games: bool,
    /// The access of each mount so far.
    mounts: Vec<&'static str>,
    /// The access that fails.
    refused: Option<&'static str>,
    is_busy: bool,
}

impl Filesystem {
    /// The access that `options` ask for, if the image allows them: Hearth reads a drive, or
    /// writes to it, without running anything from it; those it prepared are for that.
    fn access(&self, options: &str) -> Option<&'static str> {
        match (options, self.for_games) {
            ("ro,nosuid,nodev,noexec", false) => Some("ro"),
            ("rw,nosuid,nodev,noexec", false) | ("rw,nosuid,nodev,noatime", true) => Some("rw"),
            _ => None,
        }
    }
}

#[zbus::interface(name = "org.freedesktop.UDisks2.Filesystem")]
impl Filesystem {
    #[zbus(property)]
    fn mount_points(&self) -> Vec<Vec<u8>> {
        let mounted = self.mounts_at.as_ref().filter(|_| self.mounted);
        mounted.map(|at| bytes(at)).into_iter().collect()
    }

    async fn mount(
        &mut self,
        options: HashMap<String, OwnedVariant>,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, Refusal> {
        let block = emitter.path().rsplit('/').next().unwrap_or_default();
        let job = format!("{ROOT}/jobs/{block}");
        server.at(job.as_str(), Job).await?;
        server.remove::<Job, _>(job.as_str()).await?;
        if self.mounted {
            return Err(Refusal::AlreadyMounted("it is mounted".into()));
        }
        let access = options
            .get("options")
            .and_then(|options| options.downcast_ref::<&str>().ok())
            .and_then(|options| self.access(options))
            .ok_or_else(|| Refusal::OptionNotPermitted("other options".into()))?;
        let at = match &self.mounts_at {
            Some(at) if self.refused != Some(access) => at.display().to_string(),
            Some(_) => return Err(Refusal::Failed("it cannot be mounted so".into())),
            None => return Err(Refusal::Failed("wrong fs type".into())),
        };
        self.mounted = true;
        self.mounts.push(access);
        self.mount_points_changed(&emitter).await?;
        Ok(at)
    }

    async fn unmount(
        &mut self,
        _options: HashMap<String, OwnedVariant>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Refusal> {
        if !self.mounted {
            return Err(Refusal::NotMounted("it is not mounted".into()));
        }
        if self.is_busy {
            return Err(Refusal::DeviceBusy("target is busy".into()));
        }
        self.mounted = false;
        Ok(self.mount_points_changed(&emitter).await?)
    }
}
