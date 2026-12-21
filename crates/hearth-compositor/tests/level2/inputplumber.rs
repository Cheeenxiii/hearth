//! A private system bus and a fake InputPlumber serving it.
//!
//! The fake implements the part of InputPlumber's D-Bus API the compositor
//! uses (ADR 0011): its bus name, an object manager, composite devices with
//! a writable `InterceptMode`, and D-Bus targets emitting `InputEvent`.
//! Every mode write is recorded, so scenarios observe what the compositor
//! asked of InputPlumber.
//!
//! A controller's events reach its D-Bus target as InputPlumber's
//! [usage documentation](https://inputplumber.readthedocs.io/en/latest/usage/)
//! describes each intercept mode:
//!
//! - `0`: nothing is intercepted, so nothing reaches the target;
//! - `1`: only Guide events are intercepted, and a Guide event switches
//!   the device to mode `2` without any signal. The fake treats Quick the
//!   same way, as the image configures InputPlumber's intercept activation
//!   for it (ADR 0012; unverified until the image runs the Steam Deck
//!   controller twin);
//! - `2`: every event is intercepted;
//! - `3`: every gamepad event is intercepted.
//!
//! The fake's controllers are gamepads only, so modes `2` and `3` deliver
//! the same events. Unverified: that the Guide event which switches mode
//! `1` to `2` itself reaches the target (ADR 0011 relies on it), that a
//! Guide release in mode `1` switches the mode as a press does, and whether
//! mode `3` counts a gamepad's volume buttons as gamepad events. A device
//! starts in mode `0`, also unverified.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::fdo::ObjectManager;

use crate::harness::TIMEOUT;

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const MANAGER_PATH: &str = "/org/shadowblip/InputPlumber";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const POLL: Duration = Duration::from_millis(10);

/// A `dbus-daemon` standing in for the system bus, stopped when dropped.
pub struct SystemBus {
    daemon: Child,
    address: String,
}

impl SystemBus {
    /// Starts a bus listening in `dir`.
    pub fn start(dir: &Path) -> anyhow::Result<SystemBus> {
        let socket = dir.join("system_bus_socket");
        let config = dir.join("system-bus.conf");
        fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>system</type>
  <listen>unix:path={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow user="*"/>
    <allow own="*"/>
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
  </policy>
</busconfig>
"#,
                socket.display()
            ),
        )?;
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--nopidfile", "--print-address"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("cannot start dbus-daemon")?;
        let stdout = daemon.stdout.take().context("dbus-daemon has no stdout")?;
        let mut address = String::new();
        BufReader::new(stdout).read_line(&mut address)?;
        let address = address.trim().to_owned();
        if address.is_empty() {
            let _ = daemon.kill();
            bail!("dbus-daemon printed no address");
        }
        Ok(SystemBus { daemon, address })
    }

    /// The value for `DBUS_SYSTEM_BUS_ADDRESS`.
    pub fn address(&self) -> &str {
        &self.address
    }
}

impl Drop for SystemBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// The intercept mode of a device and every mode written to it.
#[derive(Default)]
struct ModeState {
    current: u32,
    writes: Vec<u32>,
}

impl ModeState {
    /// Whether an event reaches the D-Bus target in the current mode;
    /// applies the switch a Guide or Quick event causes in mode `1`.
    fn intercept(&mut self, event: &str) -> bool {
        match self.current {
            1 if event == "ui_guide" || event == "ui_quick" => {
                self.current = 2;
                true
            }
            2 | 3 => true,
            _ => false,
        }
    }
}

/// Intercept modes of every device, by device index.
type Modes = Arc<Mutex<BTreeMap<u32, ModeState>>>;

struct CompositeDevice {
    index: u32,
    modes: Modes,
}

#[zbus::interface(name = "org.shadowblip.Input.CompositeDevice")]
impl CompositeDevice {
    #[zbus(property)]
    fn name(&self) -> String {
        format!("Fake controller {}", self.index)
    }

    #[zbus(property)]
    fn dbus_devices(&self) -> Vec<String> {
        vec![target_path(self.index)]
    }

    #[zbus(property)]
    fn intercept_mode(&self) -> u32 {
        self.modes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&self.index)
            .map_or(0, |state| state.current)
    }

    #[zbus(property)]
    fn set_intercept_mode(&mut self, mode: u32) {
        let mut modes = self.modes.lock().unwrap_or_else(PoisonError::into_inner);
        let state = modes.entry(self.index).or_default();
        state.current = mode;
        state.writes.push(mode);
    }
}

struct DBusDevice {
    index: u32,
}

#[zbus::interface(name = "org.shadowblip.Input.DBusDevice")]
impl DBusDevice {
    #[zbus(property)]
    fn name(&self) -> String {
        format!("DBus target {}", self.index)
    }
}

fn composite_path(index: u32) -> String {
    format!("{MANAGER_PATH}/CompositeDevice{index}")
}

fn target_path(index: u32) -> String {
    format!("{MANAGER_PATH}/devices/target/dbus{index}")
}

/// InputPlumber as the compositor sees it on the bus.
pub struct FakeInputPlumber {
    address: String,
    connection: Option<Connection>,
    devices: Vec<u32>,
    next_index: u32,
    modes: Modes,
}

impl FakeInputPlumber {
    /// Takes InputPlumber's name on `bus`, with no device.
    pub fn start(bus: &SystemBus) -> anyhow::Result<FakeInputPlumber> {
        let mut fake = FakeInputPlumber {
            address: bus.address().to_owned(),
            connection: None,
            devices: Vec::new(),
            next_index: 0,
            modes: Modes::default(),
        };
        fake.connect()?;
        Ok(fake)
    }

    fn connect(&mut self) -> anyhow::Result<()> {
        let connection = Builder::address(self.address.as_str())?
            .serve_at(MANAGER_PATH, ObjectManager)?
            .build()?;
        for &index in &self.devices {
            serve_device(&connection, index, &self.modes)?;
        }
        connection.request_name(BUS_NAME)?;
        self.connection = Some(connection);
        Ok(())
    }

    fn connection(&self) -> anyhow::Result<&Connection> {
        self.connection
            .as_ref()
            .context("the fake InputPlumber is stopped")
    }

    /// Plugs a controller; returns its index.
    pub fn add_device(&mut self) -> anyhow::Result<u32> {
        let index = self.next_index;
        self.next_index += 1;
        serve_device(self.connection()?, index, &self.modes)?;
        self.devices.push(index);
        Ok(index)
    }

    /// The controller sends `event` with `value`. It is emitted as
    /// `InputEvent(event, value)` from the controller's D-Bus target if its
    /// intercept mode intercepts it, and goes to the virtual gamepad
    /// otherwise, where nothing observes it.
    pub fn emit(&self, index: u32, event: &str, value: f64) -> anyhow::Result<()> {
        self.send(index, event, value).map(drop)
    }

    /// Like [`FakeInputPlumber::emit`], but fails unless the event reaches
    /// the D-Bus target, so that a scenario observes what the compositor
    /// does with it rather than what the fake's mode does.
    pub fn emit_intercepted(&self, index: u32, event: &str, value: f64) -> anyhow::Result<()> {
        if !self.send(index, event, value)? {
            bail!(
                "controller {index} in mode {} does not intercept {event}",
                self.mode(index)
            );
        }
        Ok(())
    }

    /// Emits `event` if the controller's mode intercepts it; returns
    /// whether it did.
    fn send(&self, index: u32, event: &str, value: f64) -> anyhow::Result<bool> {
        let connection = self.connection()?;
        let mut modes = self.modes.lock().unwrap_or_else(PoisonError::into_inner);
        let intercepted = modes.entry(index).or_default().intercept(event);
        if intercepted {
            connection.emit_signal(
                None::<()>,
                target_path(index),
                DBUS_DEVICE,
                "InputEvent",
                &(event, value),
            )?;
        }
        Ok(intercepted)
    }

    /// The controller's current intercept mode.
    pub fn mode(&self, index: u32) -> u32 {
        self.modes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&index)
            .map_or(0, |state| state.current)
    }

    /// Every mode written to the controller, oldest first.
    pub fn mode_writes(&self, index: u32) -> Vec<u32> {
        self.modes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&index)
            .map(|state| state.writes.clone())
            .unwrap_or_default()
    }

    /// Waits until the controller's last written mode is `mode`.
    pub fn wait_mode(&self, index: u32, mode: u32) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let writes = self.mode_writes(index);
            if writes.last() == Some(&mode) {
                return Ok(());
            }
            if Instant::now() > deadline {
                bail!("controller {index} never got mode {mode}; writes: {writes:?}");
            }
            thread::sleep(POLL);
        }
    }

    /// Waits until the controller has been written `count` modes in all.
    pub fn wait_writes(&self, index: u32, count: usize) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let writes = self.mode_writes(index);
            if writes.len() >= count {
                return Ok(());
            }
            if Instant::now() > deadline {
                bail!("controller {index} got {writes:?}, expected {count} writes");
            }
            thread::sleep(POLL);
        }
    }

    /// Stops and starts again with the same controllers, as when the
    /// service restarts. The new instance has a new unique bus name, and
    /// its controllers start in mode `0` again.
    pub fn restart(&mut self) -> anyhow::Result<()> {
        self.connection = None;
        for state in self
            .modes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values_mut()
        {
            state.current = 0;
        }
        self.connect()
    }
}

fn serve_device(connection: &Connection, index: u32, modes: &Modes) -> anyhow::Result<()> {
    let server = connection.object_server();
    server.at(target_path(index), DBusDevice { index })?;
    server.at(
        composite_path(index),
        CompositeDevice {
            index,
            modes: modes.clone(),
        },
    )?;
    Ok(())
}
