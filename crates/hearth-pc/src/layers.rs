//! The layers a game runs over, as overlays in the engine's mount namespace:
//!
//! | Mounted at | Below | Above |
//! |---|---|---|
//! | [`MOUNT_POINT`] | the environment Proton prepared | the cache |
//! | its prefix, `pfx` | the environment's | the player's directory |
//! | the prefix's `C:\windows` and `C:\vrclient` | the environment's | the cache |
//! | the directory of the game's files | itself | the player's directory |
//!
//! A game that was installed has no directory of its own files: what its
//! installer wrote is a layer between the environment Proton prepared and the
//! player's directory. An installer runs over the environment too, with that
//! layer above.
//!
//! What goes to the cache is deleted when the game ends. The layers themselves
//! are hidden from the game.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, AsRawFd as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use rustix::fs::{CWD, FlockOperation, Mode, OFlags, flock, fsync, open, syncfs};
use rustix::mount::{
    FsMountFlags, FsOpenFlags, MountAttrFlags, MoveMountFlags, UnmountFlags, fsconfig_create,
    fsconfig_set_flag, fsconfig_set_string, fsmount, fsopen, move_mount, unmount,
};

use crate::environment::Environment;
use crate::proton::prefix;

/// Where every game sees its environment. It never changes: programs write
/// paths in their registry.
const MOUNT_POINT: &str = "/tmp/hearth-pc";

/// Directories of the environment's `C:` that belong to the system. Proton
/// copies its libraries there at every start.
const SYSTEM_DIRECTORIES: [&str; 2] = ["windows", "vrclient"];

/// The files of a game.
#[derive(Clone, Copy, Debug)]
pub enum Content<'a> {
    /// The directory the player brought.
    Files(&'a Path),
    /// The layer its installer wrote.
    Setup(&'a Path),
}

impl Content<'_> {
    fn directory(&self) -> &Path {
        match self {
            Content::Files(directory) | Content::Setup(directory) => directory,
        }
    }

    /// Where the running game sees its file `path`.
    pub fn seen(&self, path: &Path) -> PathBuf {
        match self {
            Content::Files(_) => path.to_owned(),
            Content::Setup(setup) => path.strip_prefix(setup).map_or_else(
                |_| path.to_owned(),
                |below| prefix(Path::new(MOUNT_POINT)).join(below),
            ),
        }
    }
}

/// A directory the engine reaches although it is hidden from the game.
#[derive(Debug)]
pub struct Directory(File);

impl Directory {
    pub fn open(path: &Path) -> anyhow::Result<Directory> {
        File::open(path)
            .map(Directory)
            .with_context(|| format!("cannot open {}", path.display()))
    }

    pub fn path(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.0.as_raw_fd()))
    }
}

/// The directory of one running game in the engine's cache, deleted with what
/// it holds when the game ends.
#[derive(Debug)]
pub struct Scratch {
    path: PathBuf,
    parent: Directory,
    name: String,
    /// Held while the engine runs.
    _lock: File,
}

impl Scratch {
    /// Creates the directory of the game unit `name`, and deletes those of
    /// engines that were killed.
    pub fn create(cache: &Path, name: &str) -> anyhow::Result<Scratch> {
        let running = cache.join("running");
        fs::create_dir_all(&running)
            .with_context(|| format!("cannot create {}", running.display()))?;
        // One engine at a time: a directory just created is not locked yet.
        let parent = Directory::open(&running)?;
        lock(&parent.0, FlockOperation::LockExclusive)?;
        for entry in fs::read_dir(&running)? {
            let path = entry?.path();
            let stale = File::open(&path)
                .is_ok_and(|other| lock(&other, FlockOperation::NonBlockingLockExclusive).is_ok());
            if stale && let Err(error) = remove_tree(&path) {
                tracing::warn!("a game that was killed leaves files in the cache: {error:#}");
            }
        }
        let path = running.join(name);
        fs::create_dir(&path).with_context(|| format!("cannot create {}", path.display()))?;
        let directory = File::open(&path)?;
        lock(&directory, FlockOperation::NonBlockingLockExclusive)?;
        lock(&parent.0, FlockOperation::Unlock)?;
        Ok(Scratch {
            parent,
            path,
            name: name.to_owned(),
            _lock: directory,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn overlay(&self, name: &str, lower: &[&Path], target: &Path) -> anyhow::Result<()> {
        overlay(
            lower,
            &self.path.join(name),
            &self.path.join(work_directory(name)),
            target,
        )
    }

    pub fn remove(self) -> anyhow::Result<()> {
        remove_tree(&self.parent.path().join(&self.name))
    }
}

/// The player's directory of a game.
#[derive(Debug)]
pub struct Saves {
    path: PathBuf,
    directory: Directory,
}

/// The player's layers and the work directories the kernel asks for beside
/// them.
const PLAYER_LAYERS: [&str; 2] = ["environment", "game"];

/// The layer an installer writes, in the directory it is given.
const SETUP: &str = "setup";

fn work_directory(layer: &str) -> String {
    format!("{layer}.work")
}

impl Saves {
    pub fn open(path: &Path) -> anyhow::Result<Saves> {
        let saves = Saves {
            path: path.to_owned(),
            directory: Directory::open(path)?,
        };
        // Left by an engine that was killed.
        saves.remove_work()?;
        Ok(saves)
    }

    /// Returns once everything the game has written is on the storage. Only
    /// the player's files are waited for: the file system also holds what
    /// Proton copies to the cache at every start, and what the rest of the
    /// console writes.
    pub fn sync(&self) -> anyhow::Result<()> {
        for layer in PLAYER_LAYERS {
            sync_tree(&self.directory.path().join(layer))
                .context("cannot sync the player's files")?;
        }
        sync(&self.directory.0).context("cannot sync the player's directory")
    }

    /// Deletes the work directories. The kernel leaves in them a directory
    /// nobody can open without privileges, which would keep the library from
    /// deleting the save.
    pub fn remove_work(&self) -> anyhow::Result<()> {
        for layer in PLAYER_LAYERS {
            remove_tree(&self.directory.path().join(work_directory(layer)))?;
        }
        Ok(())
    }

    fn overlay(&self, layer: &str, lower: &[&Path], target: &Path) -> anyhow::Result<()> {
        overlay(
            lower,
            &self.path.join(layer),
            &self.path.join(work_directory(layer)),
            target,
        )
    }
}

/// The mounted layers of a running game.
#[derive(Debug)]
pub struct Layers {
    /// In the order of the mounts.
    mounts: Vec<PathBuf>,
}

impl Layers {
    /// Mounts the layers, then hides the directories they are made of.
    pub fn mount(
        environment: &Environment,
        content: Content<'_>,
        saves: &Saves,
        scratch: &Scratch,
        cache: &Path,
    ) -> anyhow::Result<Layers> {
        let mut layers = Layers::with_data(environment, scratch)?;
        let system = prefix(environment.path());
        let mut lower = vec![system.as_path()];
        if let Content::Setup(setup) = content {
            lower.insert(0, setup);
        }
        let prefix = prefix(layers.data());
        saves.overlay("environment", &lower, &prefix)?;
        layers.mounts.push(prefix.clone());
        for name in SYSTEM_DIRECTORIES {
            let below = Path::new("drive_c").join(name);
            let target = prefix.join(&below);
            let lower: Vec<_> = lower
                .iter()
                .map(|layer| layer.join(&below))
                .filter(|directory| directory.is_dir())
                .collect();
            let lower: Vec<_> = lower.iter().map(PathBuf::as_path).collect();
            scratch.overlay(name, &lower, &target)?;
            layers.mounts.push(target);
        }
        let directory = content.directory();
        match content {
            Content::Files(files) => {
                saves.overlay("game", &[files], files)?;
                layers.mounts.push(files.to_owned());
            }
            Content::Setup(_) => layers.hide(directory)?,
        }
        layers.hide(&saves.path)?;
        layers.hide(cache)?;
        Ok(layers)
    }

    /// Mounts the environment with `setup` in the directory `staging` above,
    /// for an installer to write to, then hides the directories.
    pub fn mount_setup(
        environment: &Environment,
        staging: &Path,
        scratch: &Scratch,
        cache: &Path,
    ) -> anyhow::Result<Layers> {
        let mut layers = Layers::with_data(environment, scratch)?;
        let target = prefix(layers.data());
        overlay(
            &[&prefix(environment.path())],
            &staging.join(SETUP),
            &staging.join(work_directory(SETUP)),
            &target,
        )?;
        layers.mounts.push(target);
        layers.hide(staging)?;
        layers.hide(cache)?;
        Ok(layers)
    }

    /// The directory Proton takes as its data, over which the others are.
    fn with_data(environment: &Environment, scratch: &Scratch) -> anyhow::Result<Layers> {
        let data = Path::new(MOUNT_POINT);
        fs::create_dir_all(data).with_context(|| format!("cannot create {}", data.display()))?;
        scratch.overlay("data", &[environment.path()], data)?;
        Ok(Layers {
            mounts: vec![data.to_owned()],
        })
    }

    fn hide(&mut self, directory: &Path) -> anyhow::Result<()> {
        hide(directory)?;
        self.mounts.push(directory.to_owned());
        Ok(())
    }

    /// The environment, as Proton takes it.
    pub fn data(&self) -> &Path {
        Path::new(MOUNT_POINT)
    }

    /// Takes the layers apart.
    pub fn unmount(self) -> anyhow::Result<()> {
        for mount in self.mounts.iter().rev() {
            unmount(mount, UnmountFlags::DETACH)
                .map_err(io::Error::from)
                .with_context(|| format!("cannot unmount {}", mount.display()))?;
        }
        Ok(())
    }
}

/// Deletes the work directory of the layer an installer wrote in `staging`,
/// and returns that layer.
pub fn finish_setup(staging: &Path) -> anyhow::Result<PathBuf> {
    remove_tree(&staging.join(work_directory(SETUP)))?;
    Ok(staging.join(SETUP))
}

/// Mounts at `target` the directories `lower`, the first one on top, with every
/// change going to `upper`. `work` is the kernel's, on the same file system as `upper`.
fn overlay(lower: &[&Path], upper: &Path, work: &Path, target: &Path) -> anyhow::Result<()> {
    for directory in [upper, work] {
        fs::create_dir_all(directory)
            .with_context(|| format!("cannot create {}", directory.display()))?;
    }
    let mount = || -> rustix::io::Result<()> {
        let overlay = fsopen("overlay", FsOpenFlags::FSOPEN_CLOEXEC)?;
        // Without privileges the kernel keeps its marks in the `user.`
        // attributes.
        fsconfig_set_flag(&overlay, "userxattr")?;
        for directory in lower {
            fsconfig_set_string(&overlay, "lowerdir+", *directory)?;
        }
        fsconfig_set_string(&overlay, "upperdir", upper)?;
        fsconfig_set_string(&overlay, "workdir", work)?;
        attach(overlay, MountAttrFlags::empty(), target)
    };
    mount()
        .map_err(io::Error::from)
        .with_context(|| format!("cannot mount the layers of {}", target.display()))
}

/// Covers `directory` with an empty one.
fn hide(directory: &Path) -> anyhow::Result<()> {
    let mount = || -> rustix::io::Result<()> {
        let empty = fsopen("tmpfs", FsOpenFlags::FSOPEN_CLOEXEC)?;
        attach(empty, MountAttrFlags::MOUNT_ATTR_RDONLY, directory)
    };
    mount()
        .map_err(io::Error::from)
        .with_context(|| format!("cannot hide {}", directory.display()))
}

fn attach(
    file_system: std::os::fd::OwnedFd,
    attributes: MountAttrFlags,
    target: &Path,
) -> rustix::io::Result<()> {
    fsconfig_create(&file_system)?;
    let mount = fsmount(&file_system, FsMountFlags::FSMOUNT_CLOEXEC, attributes)?;
    move_mount(
        &mount,
        "",
        CWD,
        target,
        MoveMountFlags::MOVE_MOUNT_F_EMPTY_PATH,
    )
}

fn lock(directory: &File, operation: FlockOperation) -> anyhow::Result<()> {
    flock(directory, operation)
        .map_err(io::Error::from)
        .context("cannot lock a directory of the cache")
}

/// Writes the files and directories under `directory`, which the game may be
/// changing, to the storage. Goes on after one that fails, and returns the
/// first error.
fn sync_tree(directory: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    let mut result = Ok(());
    for entry in entries {
        let entry = entry?;
        let kind = match entry.file_type() {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            kind => kind?,
        };
        let synced = if kind.is_dir() {
            sync_tree(&entry.path())
        } else if kind.is_file() {
            sync_path(&entry.path())
        } else {
            Ok(())
        };
        result = result.and(synced);
    }
    result.and(sync_path(directory))
}

/// Writes the file or directory at `path` to the storage, unless the game has
/// just deleted or replaced it.
fn sync_path(path: &Path) -> io::Result<()> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    match open(path, flags, Mode::empty()) {
        Ok(file) => sync(&file),
        Err(rustix::io::Errno::NOENT | rustix::io::Errno::LOOP) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn sync(file: &impl AsFd) -> io::Result<()> {
    fsync(file).map_err(io::Error::from)
}

/// Writes everything pending on the file system of `file` to the storage.
pub fn sync_file_system(file: &File) -> io::Result<()> {
    syncfs(file).map_err(io::Error::from)
}

/// Deletes a directory, if there is one.
pub fn remove_tree(path: &Path) -> anyhow::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot delete {}", path.display()))
        }
        _ => Ok(()),
    }
}
