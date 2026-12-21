//! A private system bus and a fake InputPlumber serving it.
//!
//! The fake implements the part of InputPlumber's D-Bus API the compositor
//! uses (ADR 0011, 0020): its bus name, an object manager, composite devices
//! with a writable `InterceptMode`, and D-Bus targets emitting `InputEvent`.
//! The manager has a writable `GamepadOrder`, which lists the composite
//! devices in the order they were plugged and which a write replaces, and
//! creates, attaches and stops debug targets, which carry the capabilities
//! of their reports and emit `InputReport`. Every mode and order write is
//! recorded, so scenarios observe what the compositor asked of InputPlumber.
//!
//! A controller's events reach its D-Bus target as InputPlumber's
//! [usage documentation](https://inputplumber.readthedocs.io/en/latest/usage/)
//! describes each intercept mode:
//!
//! - `0`: nothing is intercepted, so nothing reaches the target; a debug
//!   target receives the device's reports;
//! - `1`: only Guide events are intercepted, and a Guide event switches
//!   the device to mode `2` without any signal; a debug target receives the
//!   device's reports. The fake treats Quick the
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

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use zbus::blocking::Connection;
use zbus::blocking::MessageIterator;
use zbus::blocking::connection::Builder;
use zbus::fdo::{self, ObjectManager};
use zbus::object_server::ObjectServer;
use zbus::zvariant::Value;

use crate::harness::TIMEOUT;

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const MANAGER_PATH: &str = "/org/shadowblip/InputPlumber";
const MANAGER_OBJECT: &str = "/org/shadowblip/InputPlumber/Manager";
const MANAGER_INTERFACE: &str = "org.shadowblip.InputManager";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const DEBUG_DEVICE: &str = "org.shadowblip.Input.Debug";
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

/// A debug target the manager created.
struct DebugTarget {
    /// The device it is attached to, if it is.
    device: Option<u32>,
}

/// What the fake InputPlumber keeps, shared with the objects it serves.
#[derive(Default)]
struct State {
    /// Intercept modes of every device, by device index.
    modes: BTreeMap<u32, ModeState>,
    /// The devices that have a gamepad target, in the order their targets
    /// were attached.
    gamepad_order: Vec<u32>,
    /// Every order written to `GamepadOrder`, oldest first.
    order_writes: Vec<Vec<u32>>,
    /// Whether a write of the order waits until it is released.
    hold_order_writes: bool,
    /// Whether a write of the order is being served.
    order_writing: bool,
    /// Requests for a debug target that arrived while a write of the order was
    /// being served.
    targets_during_writes: u32,
    /// The debug targets, by object path.
    debug_targets: BTreeMap<String, DebugTarget>,
    /// The capability report new debug targets carry.
    capabilities: Vec<u8>,
    next_debug_target: u32,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<State>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct CompositeDevice {
    index: u32,
    shared: Shared,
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
    fn source_device_paths(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn intercept_mode(&self) -> u32 {
        self.shared
            .lock()
            .modes
            .get(&self.index)
            .map_or(0, |state| state.current)
    }

    #[zbus(property)]
    fn set_intercept_mode(&mut self, mode: u32) {
        let mut state = self.shared.lock();
        let state = state.modes.entry(self.index).or_default();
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

struct DebugObject {
    capabilities: Vec<u8>,
}

#[zbus::interface(name = "org.shadowblip.Input.Debug")]
impl DebugObject {
    #[zbus(property)]
    fn input_capability_report(&self) -> Vec<u8> {
        self.capabilities.clone()
    }
}

struct Manager {
    shared: Shared,
}

#[zbus::interface(name = "org.shadowblip.InputManager")]
impl Manager {
    #[zbus(property)]
    fn gamepad_order(&self) -> Vec<String> {
        gamepad_order_paths(&self.shared.lock().gamepad_order)
    }

    #[zbus(property)]
    async fn set_gamepad_order(&mut self, order: Vec<String>) {
        let order: Vec<u32> = order.iter().filter_map(|path| device_index(path)).collect();
        {
            let mut state = self.shared.lock();
            state.order_writes.push(order.clone());
            state.order_writing = true;
        }
        while self.shared.lock().hold_order_writes {
            async_io::Timer::after(POLL).await;
        }
        let mut state = self.shared.lock();
        state.gamepad_order = order;
        state.order_writing = false;
    }

    async fn create_target_device(
        &self,
        kind: String,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> fdo::Result<String> {
        if kind != "debug" {
            return Err(fdo::Error::InvalidArgs(format!("no target kind {kind}")));
        }
        let (path, capabilities) = {
            let mut state = self.shared.lock();
            let path = format!(
                "{MANAGER_PATH}/devices/target/debug{}",
                state.next_debug_target
            );
            state.next_debug_target += 1;
            state
                .debug_targets
                .insert(path.clone(), DebugTarget { device: None });
            (path, state.capabilities.clone())
        };
        server
            .at(path.as_str(), DebugObject { capabilities })
            .await?;
        Ok(path)
    }

    fn attach_target_device(&self, target: String, composite: String) -> fdo::Result<()> {
        let device = device_index(&composite)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no device {composite}")))?;
        self.shared
            .lock()
            .debug_targets
            .get_mut(&target)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no target {target}")))?
            .device = Some(device);
        Ok(())
    }

    async fn stop_target_device(
        &self,
        target: String,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> fdo::Result<()> {
        if self.shared.lock().debug_targets.remove(&target).is_none() {
            return Err(fdo::Error::InvalidArgs(format!("no target {target}")));
        }
        server.remove::<DebugObject, _>(target.as_str()).await?;
        Ok(())
    }
}

fn composite_path(index: u32) -> String {
    format!("{MANAGER_PATH}/CompositeDevice{index}")
}

fn target_path(index: u32) -> String {
    format!("{MANAGER_PATH}/devices/target/dbus{index}")
}

/// The index of the device at the object path `path`.
fn device_index(path: &str) -> Option<u32> {
    path.strip_prefix(&format!("{MANAGER_PATH}/CompositeDevice"))?
        .parse()
        .ok()
}

fn gamepad_order_paths(order: &[u32]) -> Vec<String> {
    order.iter().map(|&index| composite_path(index)).collect()
}

/// InputPlumber as the compositor sees it on the bus.
pub struct FakeInputPlumber {
    address: String,
    connection: Option<Connection>,
    devices: Vec<u32>,
    next_index: u32,
    shared: Shared,
}

impl FakeInputPlumber {
    /// Takes InputPlumber's name on `bus`, with no device.
    pub fn start(bus: &SystemBus) -> anyhow::Result<FakeInputPlumber> {
        let mut fake = FakeInputPlumber {
            address: bus.address().to_owned(),
            connection: None,
            devices: Vec::new(),
            next_index: 0,
            shared: Shared::default(),
        };
        fake.connect()?;
        Ok(fake)
    }

    fn connect(&mut self) -> anyhow::Result<()> {
        let connection = Builder::address(self.address.as_str())?
            .serve_at(MANAGER_PATH, ObjectManager)?
            .serve_at(
                MANAGER_OBJECT,
                Manager {
                    shared: self.shared.clone(),
                },
            )?
            .build()?;
        for &index in &self.devices {
            serve_device(&connection, index, &self.shared)?;
        }
        self.watch_requests(&connection);
        connection.request_name(BUS_NAME)?;
        self.connection = Some(connection);
        Ok(())
    }

    /// Counts the requests for a debug target that arrive while a write of
    /// the order is being served; the manager would answer them only after
    /// the write.
    fn watch_requests(&self, connection: &Connection) {
        let messages = MessageIterator::from(connection);
        let shared = self.shared.clone();
        thread::spawn(move || {
            for message in messages.flatten() {
                let header = message.header();
                let is_request = header.message_type() == zbus::message::Type::MethodCall
                    && header
                        .member()
                        .is_some_and(|m| m.as_str() == "CreateTargetDevice");
                if is_request {
                    let mut state = shared.lock();
                    if state.order_writing {
                        state.targets_during_writes += 1;
                    }
                }
            }
        });
    }

    fn connection(&self) -> anyhow::Result<&Connection> {
        self.connection
            .as_ref()
            .context("the fake InputPlumber is stopped")
    }

    /// Plugs a controller, whose gamepad target is attached at once, so
    /// that it joins the gamepad order; returns its index.
    pub fn add_device(&mut self) -> anyhow::Result<u32> {
        let index = self.next_index;
        self.next_index += 1;
        serve_device(self.connection()?, index, &self.shared)?;
        self.devices.push(index);
        self.shared.lock().gamepad_order.push(index);
        self.announce_gamepad_order()?;
        Ok(index)
    }

    /// Unplugs a controller.
    pub fn remove_device(&mut self, index: u32) -> anyhow::Result<()> {
        {
            let server = self.connection()?.object_server();
            server.remove::<CompositeDevice, _>(composite_path(index))?;
            server.remove::<DBusDevice, _>(target_path(index))?;
        }
        self.devices.retain(|&device| device != index);
        self.shared
            .lock()
            .gamepad_order
            .retain(|&device| device != index);
        self.announce_gamepad_order()
    }

    /// Announces a change of `GamepadOrder` the way the property does.
    fn announce_gamepad_order(&self) -> anyhow::Result<()> {
        let order = gamepad_order_paths(&self.shared.lock().gamepad_order);
        let changed = HashMap::from([("GamepadOrder", Value::from(order))]);
        self.connection()?.emit_signal(
            None::<()>,
            MANAGER_OBJECT,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(MANAGER_INTERFACE, changed, Vec::<&str>::new()),
        )?;
        Ok(())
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
        let mut state = self.shared.lock();
        let intercepted = state.modes.entry(index).or_default().intercept(event);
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

    /// The report of the controller's state, as its debug target emits it:
    /// a debug target attached to the controller receives it in the modes
    /// `0` and `1`, and fails the scenario in the others, where InputPlumber
    /// would intercept the events.
    pub fn emit_report(&self, index: u32, report: &[u8]) -> anyhow::Result<()> {
        let state = self.shared.lock();
        let mode = state.modes.get(&index).map_or(0, |state| state.current);
        if mode > 1 {
            bail!("controller {index} in mode {mode} sends no report to a debug target");
        }
        let (path, _) = state
            .debug_targets
            .iter()
            .find(|(_, target)| target.device == Some(index))
            .with_context(|| format!("no debug target is attached to controller {index}"))?;
        self.connection()?.emit_signal(
            None::<()>,
            path.as_str(),
            DEBUG_DEVICE,
            "InputReport",
            &report,
        )?;
        Ok(())
    }

    /// The capability report debug targets created from now on carry.
    pub fn set_debug_capabilities(&self, capabilities: Vec<u8>) {
        self.shared.lock().capabilities = capabilities;
    }

    /// Leaves a debug target behind, as a compositor that crashed does.
    pub fn leave_debug_target(&self) -> anyhow::Result<String> {
        let reply = self.connection()?.call_method(
            Some(BUS_NAME),
            MANAGER_OBJECT,
            Some(MANAGER_INTERFACE),
            "CreateTargetDevice",
            &("debug",),
        )?;
        Ok(reply.body().deserialize()?)
    }

    /// The debug targets that exist.
    pub fn debug_targets(&self) -> Vec<String> {
        self.shared.lock().debug_targets.keys().cloned().collect()
    }

    /// Waits until a debug target is attached to the controller.
    pub fn wait_debug_target(&self, index: u32) -> anyhow::Result<()> {
        self.wait_until(
            |state| {
                state
                    .debug_targets
                    .values()
                    .any(|target| target.device == Some(index))
            },
            &format!("a debug target on controller {index}"),
        )
    }

    /// Waits until no debug target exists.
    pub fn wait_no_debug_targets(&self) -> anyhow::Result<()> {
        self.wait_until(
            |state| state.debug_targets.is_empty(),
            "every debug target to be stopped",
        )
    }

    /// The controller's current intercept mode.
    pub fn mode(&self, index: u32) -> u32 {
        self.shared
            .lock()
            .modes
            .get(&index)
            .map_or(0, |state| state.current)
    }

    /// Every mode written to the controller, oldest first.
    pub fn mode_writes(&self, index: u32) -> Vec<u32> {
        self.shared
            .lock()
            .modes
            .get(&index)
            .map(|state| state.writes.clone())
            .unwrap_or_default()
    }

    /// Every order written to `GamepadOrder`, oldest first.
    pub fn order_writes(&self) -> Vec<Vec<u32>> {
        self.shared.lock().order_writes.clone()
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

    /// Waits until `count` orders have been written in all.
    pub fn wait_order_writes(&self, count: usize) -> anyhow::Result<()> {
        self.wait_until(
            |state| state.order_writes.len() >= count,
            &format!("{count} writes of the gamepad order"),
        )
    }

    /// Makes writes of the order wait, once they arrive, until released.
    pub fn hold_order_writes(&self, hold: bool) {
        self.shared.lock().hold_order_writes = hold;
    }

    /// How many debug targets were created while a write of the order was
    /// being served.
    pub fn targets_during_writes(&self) -> u32 {
        self.shared.lock().targets_during_writes
    }

    /// Waits until the last order written is `order`.
    pub fn wait_order(&self, order: &[u32]) -> anyhow::Result<()> {
        self.wait_until(
            |state| state.order_writes.last().is_some_and(|last| last == order),
            &format!("the gamepad order {order:?}"),
        )
    }

    fn wait_until(&self, condition: impl Fn(&State) -> bool, what: &str) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        while !condition(&self.shared.lock()) {
            if Instant::now() > deadline {
                bail!("the fake InputPlumber never saw {what}");
            }
            thread::sleep(POLL);
        }
        Ok(())
    }

    /// Stops and starts again with the same controllers, as when the
    /// service restarts. The new instance has a new unique bus name, its
    /// controllers start in mode `0` again, and no debug target survives.
    pub fn restart(&mut self) -> anyhow::Result<()> {
        self.connection = None;
        {
            let mut state = self.shared.lock();
            for mode in state.modes.values_mut() {
                mode.current = 0;
            }
            state.debug_targets.clear();
        }
        self.connect()
    }
}

fn serve_device(connection: &Connection, index: u32, shared: &Shared) -> anyhow::Result<()> {
    let server = connection.object_server();
    server.at(target_path(index), DBusDevice { index })?;
    server.at(
        composite_path(index),
        CompositeDevice {
            index,
            shared: shared.clone(),
        },
    )?;
    Ok(())
}
