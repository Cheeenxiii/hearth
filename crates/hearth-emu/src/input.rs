//! Controllers: InputPlumber's virtual gamepads, read through evdev.
//!
//! Every `/dev/input/event*` node that reports `BTN_SOUTH` and `ABS_X` is a
//! gamepad; `/dev/input` is followed with inotify, since udev messages do not
//! reach the sandbox. Nothing here waits: [`Gamepads::poll`] is called once
//! per emulated frame and reads whatever the kernel has queued since. Force
//! feedback is the one thing written to a controller, and runs on a thread of
//! its own: see [`rumble`].

mod layout;
mod pad;
mod rumble;
mod slots;

use std::{
    ffi::OsStr,
    fs, io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use anyhow::Context;
use evdev::{
    AbsoluteAxisCode, EventType, InputEvent, KeyCode, SynchronizationCode, raw_stream::RawDevice,
};
use inotify::{EventMask, Inotify, WatchMask};
use tracing::{debug, info, warn};

pub use self::layout::{Button, Layout, Position, Side};
pub use self::pad::{Pad, Stick};
pub use self::rumble::Motor;
use self::{
    pad::{FaceCodes, Mapper},
    rumble::{Evdev, Rumble, supports_rumble},
    slots::Slots,
};

/// The directory the product reads controllers from.
const INPUT_DIR: &str = "/dev/input";

/// Room for a batch of inotify events.
const WATCH_BUFFER_LEN: usize = 4096;

/// What a player without a gamepad reads.
static NEUTRAL: Pad = Pad {
    buttons: 0,
    held: 0,
    left: Stick { x: 0, y: 0 },
    right: Stick { x: 0, y: 0 },
};

/// The gamepads present, in player order, and their state.
pub struct Gamepads {
    dir: PathBuf,
    layout: Layout,
    watch: Option<Inotify>,
    devices: Vec<Gamepad>,
    slots: Slots<u64>,
    rumble: Rumble<Evdev>,
    next_id: u64,
}

impl Gamepads {
    /// Opens every gamepad present and watches `/dev/input`. `vibration` is
    /// whether games may make controllers vibrate, `layout` where the game's
    /// buttons are on them.
    ///
    /// A missing or unreadable `/dev/input` is not an error: there are no
    /// gamepads, and the cause is logged once.
    pub fn open(vibration: bool, layout: Layout) -> anyhow::Result<Gamepads> {
        Self::open_dir(Path::new(INPUT_DIR), vibration, layout)
    }

    /// Same as [`Gamepads::open`], for the device directory `dir`.
    pub fn open_dir(dir: &Path, vibration: bool, layout: Layout) -> anyhow::Result<Gamepads> {
        let rumble = Rumble::spawn(vibration).context("starting the rumble thread")?;
        let mut gamepads = Gamepads {
            dir: dir.to_path_buf(),
            layout,
            watch: None,
            devices: Vec::new(),
            slots: Slots::new(),
            rumble,
            next_id: 0,
        };
        // Watching before scanning leaves no gap in which a node could appear unseen.
        match Self::watch(dir) {
            Ok(watch) => {
                gamepads.watch = Some(watch);
                gamepads.rescan();
            }
            Err(error) => info!("not reading controllers: {error:#}"),
        }
        Ok(gamepads)
    }

    /// Brings the gamepads and their state up to date.
    ///
    /// Gamepads that appeared are opened, gamepads that disappeared free their
    /// slot, and queued events are folded into the player states. A device
    /// whose queue overflowed while nobody read it is resynchronised from the
    /// kernel, so state is right after any pause.
    pub fn poll(&mut self) {
        self.follow_directory();
        let mut gone = Vec::new();
        for gamepad in &mut self.devices {
            if let Err(error) = gamepad.drain() {
                if error.raw_os_error() == Some(libc::ENODEV) {
                    debug!("{} is gone", gamepad.path.display());
                } else {
                    warn!("dropping {}: {error}", gamepad.path.display());
                }
                gone.push(gamepad.path.clone());
            }
        }
        for path in gone {
            self.remove(&path);
            // A node recreated under the same name before its removal was seen.
            self.add(&path);
        }
    }

    /// RetroPad state of player `port` (0-based); a neutral pad when no
    /// gamepad has that slot.
    pub fn pad(&self, port: usize) -> &Pad {
        self.slots
            .holder(port)
            .and_then(|id| self.devices.iter().find(|gamepad| gamepad.id == id))
            .map_or(&NEUTRAL, |gamepad| gamepad.mapper.pad())
    }

    /// The game sets one motor of player `port` (0-based). Returns whether
    /// that player's controller can vibrate.
    pub fn set_rumble(&mut self, port: usize, motor: Motor, strength: u16) -> bool {
        self.rumble.set(port, motor, strength)
    }

    /// Whether games may make controllers vibrate.
    pub fn vibration(&self) -> bool {
        self.rumble.enabled()
    }

    /// Lets games make controllers vibrate, or silences them all.
    pub fn set_vibration(&mut self, enabled: bool) {
        self.rumble.set_enabled(enabled);
    }

    /// Silences every controller while the game does not run; what the game
    /// asked for applies again when it does.
    pub fn set_rumble_held(&mut self, held: bool) {
        self.rumble.set_paused(held);
    }

    fn watch(dir: &Path) -> anyhow::Result<Inotify> {
        let inotify = Inotify::init().context("creating the inotify instance")?;
        inotify
            .watches()
            .add(
                dir,
                WatchMask::CREATE | WatchMask::DELETE | WatchMask::MOVE | WatchMask::ATTRIB,
            )
            .with_context(|| format!("watching {}", dir.display()))?;
        Ok(inotify)
    }

    /// Applies the directory changes queued since the last poll.
    fn follow_directory(&mut self) {
        let Some(mut watch) = self.watch.take() else {
            return;
        };
        let mut buffer = [0u8; WATCH_BUFFER_LEN];
        let mut changes = Vec::new();
        loop {
            match watch.read_events(&mut buffer) {
                Ok(events) => {
                    for event in events {
                        if event.mask.contains(EventMask::Q_OVERFLOW) {
                            changes.push(Change::Rescan);
                        } else if let Some(name) = event.name.filter(|name| is_event_node(name)) {
                            let path = self.dir.join(name);
                            let removed = event
                                .mask
                                .intersects(EventMask::DELETE | EventMask::MOVED_FROM);
                            changes.push(if removed {
                                Change::Remove(path)
                            } else {
                                Change::Add(path)
                            });
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    warn!("no longer following {}: {error}", self.dir.display());
                    for change in changes.drain(..) {
                        self.apply(change);
                    }
                    return;
                }
            }
        }
        self.watch = Some(watch);
        for change in changes {
            self.apply(change);
        }
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Add(path) => self.add(&path),
            Change::Remove(path) => self.remove(&path),
            Change::Rescan => self.rescan(),
        }
    }

    /// Reconciles the open gamepads with the directory.
    fn rescan(&mut self) {
        let nodes = match event_nodes(&self.dir) {
            Ok(nodes) => nodes,
            Err(error) => {
                info!("cannot list {}: {error}", self.dir.display());
                return;
            }
        };
        let stale: Vec<PathBuf> = self
            .devices
            .iter()
            .filter(|gamepad| !nodes.contains(&gamepad.path))
            .map(|gamepad| gamepad.path.clone())
            .collect();
        for path in stale {
            self.remove(&path);
        }
        for path in nodes {
            self.add(&path);
        }
    }

    fn add(&mut self, path: &Path) {
        if self.devices.iter().any(|gamepad| gamepad.path == path) {
            return;
        }
        let id = self.next_id;
        match Gamepad::open(id, path, self.layout) {
            Ok(Some(mut gamepad)) => {
                self.next_id += 1;
                let slot = self.slots.assign(id);
                info!("player {}: {} ({})", slot + 1, gamepad.name, path.display());
                self.rumble.join(slot, gamepad.motors.take());
                self.devices.push(gamepad);
            }
            Ok(None) => debug!("{} is not a gamepad", path.display()),
            // Nodes often appear before their permissions are set; the
            // attribute change that follows retries.
            Err(error) => debug!("cannot open {}: {error}", path.display()),
        }
    }

    fn remove(&mut self, path: &Path) {
        let Some(index) = self.devices.iter().position(|gamepad| gamepad.path == path) else {
            return;
        };
        let gamepad = self.devices.remove(index);
        if let Some(slot) = self.slots.release(gamepad.id) {
            self.rumble.leave(slot);
            info!("player {} left: {}", slot + 1, gamepad.name);
        }
    }
}

/// A change of the device directory.
enum Change {
    Add(PathBuf),
    Remove(PathBuf),
    Rescan,
}

/// One open gamepad.
struct Gamepad {
    id: u64,
    path: PathBuf,
    name: String,
    device: RawDevice,
    /// Handed to [`Rumble`] when the gamepad takes its slot.
    motors: Option<Evdev>,
    layout: Layout,
    mapper: Mapper,
    /// Set from `SYN_DROPPED` to the end of that event frame: the frame is
    /// incomplete and the kernel state is read instead.
    resyncing: bool,
    batch: Vec<InputEvent>,
}

impl Gamepad {
    /// Opens `path`; `None` when it is not a gamepad.
    fn open(id: u64, path: &Path, layout: Layout) -> io::Result<Option<Self>> {
        // Non-blocking: the engine must never wait on a controller. Writing
        // is needed for rumble only; a node that refuses it is still read.
        let mut options = fs::OpenOptions::new();
        options.read(true).custom_flags(libc::O_NONBLOCK);
        let (file, writable) = match options.clone().write(true).open(path) {
            Ok(file) => (file, true),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                (options.open(path)?, false)
            }
            Err(error) => return Err(error),
        };
        let device = RawDevice::from_fd(file.into())?;
        let is_gamepad = device
            .supported_keys()
            .is_some_and(|keys| keys.contains(KeyCode::BTN_SOUTH))
            && device
                .supported_absolute_axes()
                .is_some_and(|axes| axes.contains(AbsoluteAxisCode::ABS_X));
        if !is_gamepad {
            return Ok(None);
        }
        let mapper = snapshot(&device, layout)?;
        let name = device.name().unwrap_or("unnamed gamepad").to_owned();
        let motors = if !supports_rumble(&device) {
            None
        } else if writable {
            Some(Evdev::open(&device)?)
        } else {
            info!("{name}: {} is not writable, no rumble", path.display());
            None
        };
        Ok(Some(Self {
            id,
            path: path.to_path_buf(),
            name,
            device,
            motors,
            layout,
            mapper,
            resyncing: false,
            batch: Vec::new(),
        }))
    }

    /// Folds every queued event into the state.
    fn drain(&mut self) -> io::Result<()> {
        loop {
            match self.device.fetch_events() {
                Ok(events) => {
                    self.batch.clear();
                    self.batch.extend(events);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) => return Err(error),
            }
            for event in std::mem::take(&mut self.batch) {
                if event.event_type() != EventType::SYNCHRONIZATION {
                    if !self.resyncing {
                        self.mapper.apply(event);
                    }
                } else if event.code() == SynchronizationCode::SYN_DROPPED.0 {
                    self.resyncing = true;
                } else if event.code() == SynchronizationCode::SYN_REPORT.0 && self.resyncing {
                    self.resyncing = false;
                    self.mapper = snapshot(&self.device, self.layout)?;
                }
            }
        }
    }
}

/// Reads the device's current state from the kernel.
fn snapshot(device: &RawDevice, layout: Layout) -> io::Result<Mapper> {
    let keys = device.get_key_state()?;
    let axes: Vec<_> = device.get_absinfo()?.collect();
    let face_codes = FaceCodes::of_vendor(device.input_id().vendor());
    Ok(Mapper::from_snapshot(face_codes, layout, &keys, &axes))
}

/// Whether `name` is an evdev node name: `event` and a number.
fn is_event_node(name: &OsStr) -> bool {
    event_number(name).is_some()
}

fn event_number(name: &OsStr) -> Option<u32> {
    let digits = name.to_str()?.strip_prefix("event")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The evdev nodes of `dir`, oldest first: the kernel numbers them in the
/// order the devices appeared.
fn event_nodes(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut nodes: Vec<(u32, PathBuf)> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|entry| Some((event_number(&entry.file_name())?, entry.path())))
        .collect();
    nodes.sort_unstable();
    Ok(nodes.into_iter().map(|(_, path)| path).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_node_names() {
        assert_eq!(event_number(OsStr::new("event0")), Some(0));
        assert_eq!(event_number(OsStr::new("event12")), Some(12));
        for name in [
            "event", "eventx", "event1a", "mouse0", "js0", "by-id", "Event1",
        ] {
            assert_eq!(event_number(OsStr::new(name)), None, "{name}");
        }
    }

    #[test]
    fn nodes_are_listed_in_kernel_order() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        for name in ["event10", "event2", "event1", "mice", "js0"] {
            fs::write(dir.path().join(name), b"")?;
        }
        let names: Vec<_> = event_nodes(dir.path())?
            .iter()
            .filter_map(|path| path.file_name()?.to_str().map(str::to_owned))
            .collect();
        assert_eq!(names, ["event1", "event2", "event10"]);
        Ok(())
    }

    #[test]
    fn empty_directory_has_no_gamepads() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut gamepads = Gamepads::open_dir(dir.path(), true, Layout::default())?;
        gamepads.poll();
        assert_eq!(*gamepads.pad(0), Pad::default());
        assert_eq!(*gamepads.pad(7), Pad::default());
        Ok(())
    }

    #[test]
    fn missing_directory_is_not_an_error() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut gamepads = Gamepads::open_dir(&dir.path().join("absent"), true, Layout::default())?;
        gamepads.poll();
        assert_eq!(*gamepads.pad(0), Pad::default());
        Ok(())
    }

    #[test]
    fn non_evdev_files_are_skipped() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("event0"), b"not a device")?;
        fs::write(dir.path().join("notes.txt"), b"hello")?;
        let mut gamepads = Gamepads::open_dir(dir.path(), true, Layout::default())?;
        assert!(gamepads.devices.is_empty());

        fs::write(dir.path().join("event1"), b"still not a device")?;
        gamepads.poll();
        assert!(gamepads.devices.is_empty());
        assert_eq!(*gamepads.pad(0), Pad::default());
        Ok(())
    }
}
