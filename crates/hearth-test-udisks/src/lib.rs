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
        };
        let device = Block {
            drive: path.clone(),
            label: drive.label.into(),
            symlinks: Vec::new(),
        };
        let server = self.bus.object_server();
        block_on(async {
            server.at(&path, facts).await?;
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
            symlinks: vec![link.to_owned()],
        };
        let server = self.bus.object_server();
        block_on(async {
            server.at(&path, facts).await?;
            server.at(&block, device).await?;
            Ok(())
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

    #[zbus(property)]
    fn symlinks(&self) -> Vec<Vec<u8>> {
        self.symlinks.iter().map(|link| bytes(link)).collect()
    }

    #[zbus(property)]
    fn hint_ignore(&self) -> bool {
        false
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.UDisks2.Error")]
enum Refusal {
    #[zbus(error)]
    Bus(zbus::Error),
    Failed(String),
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
}

#[zbus::interface(name = "org.freedesktop.UDisks2.Filesystem")]
impl Filesystem {
    #[zbus(property)]
    fn mount_points(&self) -> Vec<Vec<u8>> {
        let mounted = self.mounts_at.as_ref().filter(|_| self.mounted);
        mounted.map(|at| bytes(at)).into_iter().collect()
    }

    /// Hearth never writes to a drive: only a read-only mount is accepted.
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
        let read_only = options
            .get("options")
            .and_then(|options| options.downcast_ref::<&str>().ok())
            .is_some_and(|options| options.split(',').any(|option| option == "ro"));
        match &self.mounts_at {
            Some(at) if read_only => {
                let at = at.display().to_string();
                self.mounted = true;
                self.mount_points_changed(&emitter).await?;
                Ok(at)
            }
            Some(_) => Err(Refusal::Failed("not mounted read-only".into())),
            None => Err(Refusal::Failed("wrong fs type".into())),
        }
    }
}
