//! Directories stacked in the engine's mount namespace, so that what a program
//! writes goes to its player or to the cache and never to its own files, and
//! the directories they are made of.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, AsRawFd as _, OwnedFd};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use rustix::fs::{CWD, FlockOperation, Mode, OFlags, flock, fsync, open, syncfs};
use rustix::mount::{
    FsMountFlags, FsOpenFlags, MountAttrFlags, MoveMountFlags, OpenTreeFlags, UnmountFlags,
    fsconfig_create, fsconfig_set_flag, fsconfig_set_string, fsmount, fsopen, move_mount,
    open_tree, unmount,
};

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

    /// A layer that is deleted with the directory.
    pub fn layer(&self, name: &str) -> Layer {
        Layer::in_directory(&self.path, name)
    }

    pub fn remove(self) -> anyhow::Result<()> {
        remove_tree(&self.parent.path().join(&self.name))
    }
}

/// The player's directory of a program, with the layers the program writes.
#[derive(Debug)]
pub struct Saves {
    path: PathBuf,
    layers: &'static [&'static str],
    directory: Directory,
}

impl Saves {
    /// Opens the directory `path`, in which the program writes `layers`.
    pub fn open(path: &Path, layers: &'static [&'static str]) -> anyhow::Result<Saves> {
        let saves = Saves {
            path: path.to_owned(),
            layers,
            directory: Directory::open(path)?,
        };
        // Left by an engine that was killed.
        saves.remove_work()?;
        Ok(saves)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns once everything the game has written is on the storage. Only
    /// the player's files are waited for: the file system also holds the
    /// cache, and what the rest of the console writes.
    pub fn sync(&self) -> anyhow::Result<()> {
        for layer in self.layers {
            sync_tree(&self.directory.path().join(layer))
                .context("cannot sync the player's files")?;
        }
        sync(&self.directory.0).context("cannot sync the player's directory")
    }

    /// Deletes the work directories. The kernel leaves in them a directory
    /// nobody can open without privileges, which would keep the library from
    /// deleting the save.
    pub fn remove_work(&self) -> anyhow::Result<()> {
        for layer in self.layers {
            remove_tree(&self.directory.path().join(work_directory(layer)))?;
        }
        Ok(())
    }

    /// One of the layers the program writes.
    pub fn layer(&self, name: &str) -> Layer {
        Layer::in_directory(&self.path, name)
    }
}

/// A layer that changes are written to.
#[derive(Debug)]
pub struct Layer {
    path: PathBuf,
    /// The kernel's, on the same file system.
    work: PathBuf,
}

impl Layer {
    /// The layer `name` of `directory`, both created when they are mounted.
    pub fn in_directory(directory: &Path, name: &str) -> Layer {
        Layer {
            path: directory.join(name),
            work: directory.join(work_directory(name)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Deletes the work directory, once the layer is no longer mounted.
    pub fn remove_work(&self) -> anyhow::Result<()> {
        remove_tree(&self.work)
    }
}

fn work_directory(layer: &str) -> String {
    format!("{layer}.work")
}

/// What is mounted for a program, in the order of the mounts.
#[derive(Debug, Default)]
pub struct Mounts(Vec<PathBuf>);

impl Mounts {
    /// Mounts at `target` the directories `lower`, the first one on top, with
    /// every change going to `upper`.
    pub fn overlay(&mut self, lower: &[&Path], upper: &Layer, target: &Path) -> anyhow::Result<()> {
        for directory in [&upper.path, &upper.work] {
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
            fsconfig_set_string(&overlay, "upperdir", &upper.path)?;
            fsconfig_set_string(&overlay, "workdir", &upper.work)?;
            attach(&create(&overlay, MountAttrFlags::empty())?, target)
        };
        mount()
            .map_err(io::Error::from)
            .with_context(|| format!("cannot mount the layers of {}", target.display()))?;
        self.0.push(target.to_owned());
        Ok(())
    }

    /// Shows the directory `source` at `target` too, as it is mounted there.
    pub fn bind(&mut self, source: &Path, target: &Path) -> anyhow::Result<()> {
        let mount = || -> rustix::io::Result<()> {
            let flags = OpenTreeFlags::OPEN_TREE_CLONE | OpenTreeFlags::OPEN_TREE_CLOEXEC;
            attach(&open_tree(CWD, source, flags)?, target)
        };
        mount()
            .map_err(io::Error::from)
            .with_context(|| format!("cannot mount {}", target.display()))?;
        self.0.push(target.to_owned());
        Ok(())
    }

    /// Covers `directory` with an empty one.
    pub fn hide(&mut self, directory: &Path) -> anyhow::Result<()> {
        let mount = || -> rustix::io::Result<()> {
            let empty = fsopen("tmpfs", FsOpenFlags::FSOPEN_CLOEXEC)?;
            attach(
                &create(&empty, MountAttrFlags::MOUNT_ATTR_RDONLY)?,
                directory,
            )
        };
        mount()
            .map_err(io::Error::from)
            .with_context(|| format!("cannot hide {}", directory.display()))?;
        self.0.push(directory.to_owned());
        Ok(())
    }

    /// Takes the mounts apart. The kernel then syncs the whole file system of
    /// each upper directory, with what the rest of the console has pending on
    /// it.
    pub fn unmount(&mut self) -> anyhow::Result<()> {
        while let Some(mount) = self.0.pop() {
            unmount(&mount, UnmountFlags::DETACH)
                .map_err(io::Error::from)
                .with_context(|| format!("cannot unmount {}", mount.display()))?;
        }
        Ok(())
    }
}

fn create(file_system: &OwnedFd, attributes: MountAttrFlags) -> rustix::io::Result<OwnedFd> {
    fsconfig_create(file_system)?;
    fsmount(file_system, FsMountFlags::FSMOUNT_CLOEXEC, attributes)
}

fn attach(mount: &OwnedFd, target: &Path) -> rustix::io::Result<()> {
    move_mount(
        mount,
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
