//! A private system bus and a fake InputPlumber serving it.
//!
//! The fake implements the part of InputPlumber's D-Bus API the compositor
//! uses (ADR 0011, 0020), as `src/` of InputPlumber 0.86.1 behaves:
//!
//! - its bus name, an object manager, and composite devices with a writable
//!   `InterceptMode` and the `TargetDevices` they have, which InputPlumber
//!   never announces as changed; a gamepad target is a separate object with
//!   `org.shadowblip.Input.Gamepad`, created before it is attached;
//! - D-Bus targets emitting `InputEvent`;
//! - the manager's `GamepadOrder`, which a write stores as given, filtered
//!   or not, and answers at once; the fake then suspends the listed devices
//!   (every target but the D-Bus one is stopped, debug targets included) and
//!   resumes them one by one in that order, creating their targets again, by
//!   type, at new paths. Only the attachment of a gamepad target changes the
//!   list the property holds otherwise, like InputPlumber's own;
//! - debug targets the manager creates, attaches and stops: their
//!   `InputCapabilityReport` is the empty header until, a moment after the
//!   attachment, the fake publishes the capabilities and announces them,
//!   as InputPlumber does from its polling loop; they emit `InputReport`.
//!
//! Every mode and order write is recorded, and so is the order the virtual
//! gamepads were created in, so scenarios observe what the compositor asked
//! of InputPlumber and what games would see.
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
use zbus::blocking::connection::Builder;
use zbus::fdo::{self, ObjectManager};
use zbus::object_server::ObjectServer;
use zbus::zvariant::{ObjectPath, Value};

use crate::harness::TIMEOUT;

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const MANAGER_PATH: &str = "/org/shadowblip/InputPlumber";
const MANAGER_OBJECT: &str = "/org/shadowblip/InputPlumber/Manager";
const MANAGER_INTERFACE: &str = "org.shadowblip.InputManager";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const DEBUG_DEVICE: &str = "org.shadowblip.Input.Debug";
const COMPOSITE_DEVICE: &str = "org.shadowblip.Input.CompositeDevice";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const POLL: Duration = Duration::from_millis(10);
/// How long a debug target takes to learn the capabilities of its device.
const PUBLISH_DELAY: Duration = Duration::from_millis(30);
/// Pause between the steps of a reordering; InputPlumber's are 100 ms.
const RESUME_STEP: Duration = Duration::from_millis(30);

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
    /// Its `InputCapabilityReport`: the empty header until published.
    report: Vec<u8>,
    /// Whether the capabilities were published and announced.
    published: bool,
}

/// The targets of a composite device that are not its D-Bus target, in the
/// order they were attached.
#[derive(Default)]
struct Targets {
    attached: Vec<String>,
    /// How many debug targets the device had when it was suspended.
    suspended_debug_targets: usize,
}

/// What the fake InputPlumber keeps, shared with the objects it serves.
#[derive(Default)]
struct State {
    /// Intercept modes of every device, by device index.
    modes: BTreeMap<u32, ModeState>,
    /// The targets of every device.
    targets: BTreeMap<u32, Targets>,
    /// The value of `GamepadOrder`: the devices with a gamepad target in the
    /// order they were attached, until a write stores its list as given.
    gamepad_order: Vec<String>,
    /// Every order written to `GamepadOrder`, oldest first, with the
    /// devices it names.
    order_writes: Vec<Vec<u32>>,
    /// The devices that got a virtual gamepad, in the order it was created.
    gamepad_creations: Vec<u32>,
    /// How many reorderings are under way.
    reorderings: u32,
    /// The debug targets, by object path.
    debug_targets: BTreeMap<String, DebugTarget>,
    /// The capability report new debug targets publish once attached.
    capabilities: Vec<u8>,
    next_debug_target: u32,
    next_gamepad: u32,
}

#[derive(Clone, Default)]
struct Shared {
    state: Arc<Mutex<State>>,
    /// Held while a reordering runs: the manager takes one at a time and
    /// queues the others.
    reordering: Arc<Mutex<()>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
    fn target_devices(&self) -> Vec<String> {
        self.shared
            .lock()
            .targets
            .get(&self.index)
            .map(|targets| targets.attached.clone())
            .unwrap_or_default()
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

struct GamepadTarget;

#[zbus::interface(name = "org.shadowblip.Input.Gamepad")]
impl GamepadTarget {
    #[zbus(property)]
    fn name(&self) -> String {
        "Fake gamepad".to_owned()
    }
}

struct DebugObject {
    path: String,
    shared: Shared,
}

#[zbus::interface(name = "org.shadowblip.Input.Debug")]
impl DebugObject {
    #[zbus(property)]
    fn input_capability_report(&self) -> Vec<u8> {
        self.shared
            .lock()
            .debug_targets
            .get(&self.path)
            .map(|target| target.report.clone())
            .unwrap_or_default()
    }
}

struct Manager {
    shared: Shared,
}

#[zbus::interface(name = "org.shadowblip.InputManager")]
impl Manager {
    #[zbus(property)]
    fn gamepad_order(&self) -> Vec<String> {
        self.shared.lock().gamepad_order.clone()
    }

    /// Stores the list as given and answers; the devices it names are then
    /// suspended and resumed in that order.
    #[zbus(property)]
    fn set_gamepad_order(
        &mut self,
        order: Vec<String>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) {
        {
            let mut state = self.shared.lock();
            state
                .order_writes
                .push(order.iter().filter_map(|path| device_index(path)).collect());
            state.gamepad_order = order.clone();
            state.reorderings += 1;
        }
        let connection = zbus::blocking::Connection::from(connection.clone());
        let shared = self.shared.clone();
        thread::spawn(move || {
            if let Err(error) = reorder(&connection, &shared, &order) {
                eprintln!("the fake InputPlumber cannot reorder: {error:#}");
            }
            shared.lock().reorderings -= 1;
        });
    }

    async fn create_target_device(
        &self,
        kind: String,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> fdo::Result<String> {
        if kind != "debug" {
            return Err(fdo::Error::InvalidArgs(format!("no target kind {kind}")));
        }
        let path = new_debug_target(&self.shared);
        server
            .at(
                path.as_str(),
                DebugObject {
                    path: path.clone(),
                    shared: self.shared.clone(),
                },
            )
            .await?;
        Ok(path)
    }

    fn attach_target_device(
        &self,
        target: String,
        composite: String,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> fdo::Result<()> {
        let device = device_index(&composite)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no device {composite}")))?;
        attach_debug_target(
            &zbus::blocking::Connection::from(connection.clone()),
            &self.shared,
            &target,
            device,
        )
        .map_err(|error| fdo::Error::InvalidArgs(error.to_string()))
    }

    async fn stop_target_device(
        &self,
        target: String,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> fdo::Result<()> {
        {
            let mut state = self.shared.lock();
            if state.debug_targets.remove(&target).is_none() {
                return Err(fdo::Error::InvalidArgs(format!("no target {target}")));
            }
            for targets in state.targets.values_mut() {
                targets.attached.retain(|attached| *attached != target);
            }
        }
        server.remove::<DebugObject, _>(target.as_str()).await?;
        Ok(())
    }
}

/// Registers a debug target in the state, which no object serves yet.
fn new_debug_target(shared: &Shared) -> String {
    let mut state = shared.lock();
    let path = format!(
        "{MANAGER_PATH}/devices/target/debug{}",
        state.next_debug_target
    );
    state.next_debug_target += 1;
    state.debug_targets.insert(
        path.clone(),
        DebugTarget {
            device: None,
            report: empty_report(),
            published: false,
        },
    );
    path
}

/// The capability report of a target that has seen no capabilities: the
/// header, with no capability.
fn empty_report() -> Vec<u8> {
    vec![1, 0, 1, 0]
}

/// Attaches the debug target to the device. A moment later its capability
/// report is published, as InputPlumber does once the target polls.
fn attach_debug_target(
    connection: &Connection,
    shared: &Shared,
    target: &str,
    device: u32,
) -> anyhow::Result<()> {
    {
        let mut state = shared.lock();
        let debug = state
            .debug_targets
            .get_mut(target)
            .with_context(|| format!("no target {target}"))?;
        debug.device = Some(device);
        state
            .targets
            .get_mut(&device)
            .with_context(|| format!("no device {device}"))?
            .attached
            .push(target.to_owned());
    }
    let (connection, shared, target) = (connection.clone(), shared.clone(), target.to_owned());
    thread::spawn(move || {
        thread::sleep(PUBLISH_DELAY);
        if let Err(error) = publish_capabilities(&connection, &shared, &target) {
            eprintln!("the fake InputPlumber cannot publish capabilities: {error:#}");
        }
    });
    Ok(())
}

fn publish_capabilities(
    connection: &Connection,
    shared: &Shared,
    target: &str,
) -> anyhow::Result<()> {
    let report = {
        let mut state = shared.lock();
        let capabilities = state.capabilities.clone();
        let Some(debug) = state.debug_targets.get_mut(target) else {
            return Ok(());
        };
        debug.report = capabilities.clone();
        capabilities
    };
    let changed = HashMap::from([("InputCapabilityReport", Value::from(report))]);
    connection.emit_signal(
        None::<()>,
        target,
        PROPERTIES,
        "PropertiesChanged",
        &(DEBUG_DEVICE, changed, Vec::<&str>::new()),
    )?;
    if let Some(debug) = shared.lock().debug_targets.get_mut(target) {
        debug.published = true;
    }
    Ok(())
}

/// Creates the virtual gamepad of a device and attaches it, which makes
/// the device a controller and appends it to the order the manager keeps.
fn attach_gamepad(connection: &Connection, shared: &Shared, device: u32) -> anyhow::Result<()> {
    let path = {
        let mut state = shared.lock();
        let path = format!(
            "{MANAGER_PATH}/devices/target/gamepad{}",
            state.next_gamepad
        );
        state.next_gamepad += 1;
        path
    };
    connection
        .object_server()
        .at(path.as_str(), GamepadTarget)?;
    let mut state = shared.lock();
    state.gamepad_creations.push(device);
    state
        .targets
        .get_mut(&device)
        .with_context(|| format!("no device {device}"))?
        .attached
        .push(path);
    Ok(())
}

/// Suspends the devices of `order` that exist, then resumes them one by one
/// in that order, as the manager does on a write of `GamepadOrder`.
fn reorder(connection: &Connection, shared: &Shared, order: &[String]) -> anyhow::Result<()> {
    let _turn = shared
        .reordering
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let devices: Vec<u32> = order
        .iter()
        .filter_map(|path| device_index(path))
        .filter(|index| shared.lock().targets.contains_key(index))
        .collect();
    for &device in &devices {
        suspend(connection, shared, device)?;
    }
    thread::sleep(RESUME_STEP);
    for &device in &devices {
        resume(connection, shared, device)?;
        thread::sleep(RESUME_STEP);
    }
    Ok(())
}

/// Stops every target of the device but its D-Bus one.
fn suspend(connection: &Connection, shared: &Shared, device: u32) -> anyhow::Result<()> {
    let stopped = {
        let mut state = shared.lock();
        let Some(targets) = state.targets.get_mut(&device) else {
            return Ok(());
        };
        let stopped = std::mem::take(&mut targets.attached);
        let debug = stopped
            .iter()
            .filter(|target| state.debug_targets.remove(*target).is_some())
            .count();
        if let Some(targets) = state.targets.get_mut(&device) {
            targets.suspended_debug_targets = debug;
        }
        stopped
    };
    let server = connection.object_server();
    for target in &stopped {
        if target.contains("/debug") {
            server.remove::<DebugObject, _>(target.as_str())?;
        } else {
            server.remove::<GamepadTarget, _>(target.as_str())?;
        }
    }
    Ok(())
}

/// Creates the targets the device had again, by type, at new paths.
fn resume(connection: &Connection, shared: &Shared, device: u32) -> anyhow::Result<()> {
    if !shared.lock().targets.contains_key(&device) {
        return Ok(());
    }
    attach_gamepad(connection, shared, device)?;
    let debug_targets = shared
        .lock()
        .targets
        .get(&device)
        .map_or(0, |targets| targets.suspended_debug_targets);
    for _ in 0..debug_targets {
        let path = new_debug_target(shared);
        connection.object_server().at(
            path.as_str(),
            DebugObject {
                path: path.clone(),
                shared: shared.clone(),
            },
        )?;
        attach_debug_target(connection, shared, &path, device)?;
    }
    Ok(())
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
        connection.request_name(BUS_NAME)?;
        self.connection = Some(connection);
        Ok(())
    }

    fn connection(&self) -> anyhow::Result<&Connection> {
        self.connection
            .as_ref()
            .context("the fake InputPlumber is stopped")
    }

    /// Plugs a controller, whose gamepad target is created and attached at
    /// once, so that it joins the gamepad order; returns its index.
    pub fn add_device(&mut self) -> anyhow::Result<u32> {
        let index = self.add_device_without_gamepad()?;
        self.attach_gamepad_to(index)?;
        Ok(index)
    }

    /// Plugs a device that has no gamepad target yet; returns its index.
    pub fn add_device_without_gamepad(&mut self) -> anyhow::Result<u32> {
        let index = self.next_index;
        self.next_index += 1;
        serve_device(self.connection()?, index, &self.shared)?;
        self.devices.push(index);
        Ok(index)
    }

    /// Creates the virtual gamepad of the device and attaches it, which
    /// appends the device to the gamepad order.
    pub fn attach_gamepad_to(&self, index: u32) -> anyhow::Result<()> {
        attach_gamepad(self.connection()?, &self.shared, index)?;
        self.shared.lock().gamepad_order.push(composite_path(index));
        self.announce_gamepad_order()
    }

    /// Announces the device again, as InterfacesAdded does, without having
    /// announced its removal.
    pub fn reannounce_device(&self, index: u32) -> anyhow::Result<()> {
        let properties = HashMap::from([
            ("Name", Value::from(format!("Fake controller {index}"))),
            ("SourceDevicePaths", Value::from(Vec::<String>::new())),
            ("TargetDevices", Value::from(Vec::<String>::new())),
        ]);
        let interfaces = HashMap::from([(COMPOSITE_DEVICE, properties)]);
        let path = ObjectPath::try_from(composite_path(index))?;
        self.connection()?.emit_signal(
            None::<()>,
            MANAGER_PATH,
            OBJECT_MANAGER,
            "InterfacesAdded",
            &(path, interfaces),
        )?;
        Ok(())
    }

    /// Unplugs a controller, whose targets go with it.
    pub fn remove_device(&mut self, index: u32) -> anyhow::Result<()> {
        let targets = self
            .shared
            .lock()
            .targets
            .remove(&index)
            .map(|targets| targets.attached)
            .unwrap_or_default();
        {
            let server = self.connection()?.object_server();
            server.remove::<CompositeDevice, _>(composite_path(index))?;
            server.remove::<DBusDevice, _>(target_path(index))?;
            for target in &targets {
                if target.contains("/debug") {
                    server.remove::<DebugObject, _>(target.as_str())?;
                } else {
                    server.remove::<GamepadTarget, _>(target.as_str())?;
                }
            }
        }
        self.devices.retain(|&device| device != index);
        let mut state = self.shared.lock();
        let path = composite_path(index);
        state.gamepad_order.retain(|device| *device != path);
        for target in &targets {
            state.debug_targets.remove(target);
        }
        drop(state);
        self.announce_gamepad_order()
    }

    /// Announces a change of `GamepadOrder` the way the property does.
    fn announce_gamepad_order(&self) -> anyhow::Result<()> {
        let order = self.shared.lock().gamepad_order.clone();
        let changed = HashMap::from([("GamepadOrder", Value::from(order))]);
        self.connection()?.emit_signal(
            None::<()>,
            MANAGER_OBJECT,
            PROPERTIES,
            "PropertiesChanged",
            &(MANAGER_INTERFACE, changed, Vec::<&str>::new()),
        )?;
        Ok(())
    }

    /// A client other than the compositor writes `GamepadOrder`.
    pub fn write_order(&self, order: &[u32]) -> anyhow::Result<()> {
        let order: Vec<String> = order.iter().map(|&index| composite_path(index)).collect();
        self.connection()?.call_method(
            Some(BUS_NAME),
            MANAGER_OBJECT,
            Some(PROPERTIES),
            "Set",
            &(MANAGER_INTERFACE, "GamepadOrder", Value::from(order)),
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
    /// would intercept the events. It is sent once the target's
    /// capabilities were announced, so that the compositor has them first.
    pub fn emit_report(&self, index: u32, report: &[u8]) -> anyhow::Result<()> {
        let path = self.wait_published_target(index)?;
        let mode = self.mode(index);
        if mode > 1 {
            bail!("controller {index} in mode {mode} sends no report to a debug target");
        }
        self.connection()?.emit_signal(
            None::<()>,
            path.as_str(),
            DEBUG_DEVICE,
            "InputReport",
            &report,
        )?;
        Ok(())
    }

    /// The capability report debug targets attached from now on publish.
    pub fn set_debug_capabilities(&self, capabilities: Vec<u8>) {
        self.shared.lock().capabilities = capabilities;
    }

    /// Leaves a debug target behind, as a compositor that crashed does.
    pub fn leave_debug_target(&self) -> anyhow::Result<String> {
        self.create_debug_target()
    }

    /// Attaches a debug target of another client to the controller.
    pub fn attach_foreign_debug_target(&self, index: u32) -> anyhow::Result<String> {
        let target = self.create_debug_target()?;
        self.connection()?.call_method(
            Some(BUS_NAME),
            MANAGER_OBJECT,
            Some(MANAGER_INTERFACE),
            "AttachTargetDevice",
            &(target.as_str(), composite_path(index)),
        )?;
        Ok(target)
    }

    fn create_debug_target(&self) -> anyhow::Result<String> {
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

    /// The debug targets attached to the controller.
    pub fn debug_targets_of(&self, index: u32) -> Vec<String> {
        self.shared
            .lock()
            .debug_targets
            .iter()
            .filter(|(_, target)| target.device == Some(index))
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// Waits until `count` debug targets exist, all attached to controller
    /// `index`.
    pub fn wait_debug_targets_on(&self, index: u32, count: usize) -> anyhow::Result<()> {
        self.wait_until(
            |state| {
                state.debug_targets.len() == count
                    && state
                        .debug_targets
                        .values()
                        .all(|target| target.device == Some(index))
            },
            &format!("{count} debug targets, all on controller {index}"),
        )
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

    /// Waits until a debug target attached to the controller has published
    /// its capabilities, and returns its path.
    fn wait_published_target(&self, index: u32) -> anyhow::Result<String> {
        let published = |state: &State| {
            state
                .debug_targets
                .iter()
                .find(|(_, target)| target.device == Some(index) && target.published)
                .map(|(path, _)| path.clone())
        };
        self.wait_until(
            |state| published(state).is_some(),
            &format!("published capabilities on controller {index}"),
        )?;
        published(&self.shared.lock())
            .with_context(|| format!("the debug target of controller {index} went"))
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

    /// The devices that got a virtual gamepad, in the order it was created:
    /// the order games meet them in.
    pub fn gamepad_creations(&self) -> Vec<u32> {
        self.shared.lock().gamepad_creations.clone()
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

    /// Waits until `count` orders have been written and the devices have
    /// been resumed.
    pub fn wait_orders_applied(&self, count: usize) -> anyhow::Result<()> {
        self.wait_until(
            |state| state.order_writes.len() >= count && state.reorderings == 0,
            &format!("{count} writes of the gamepad order, applied"),
        )
    }

    /// Waits until the last order written is `order` and the devices have
    /// been resumed.
    pub fn wait_order(&self, order: &[u32]) -> anyhow::Result<()> {
        self.wait_until(
            |state| state.order_writes.last().is_some_and(|last| last == order),
            &format!("the gamepad order {order:?}"),
        )?;
        self.wait_until(|state| state.reorderings == 0, "the devices to be resumed")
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
            for targets in state.targets.values_mut() {
                targets.attached.retain(|target| !target.contains("/debug"));
            }
        }
        self.connect()
    }
}

/// Serves a device, its D-Bus target and the gamepad target it has.
fn serve_device(connection: &Connection, index: u32, shared: &Shared) -> anyhow::Result<()> {
    let server = connection.object_server();
    server.at(target_path(index), DBusDevice { index })?;
    let attached = {
        let mut state = shared.lock();
        state.targets.entry(index).or_default().attached.clone()
    };
    for target in attached {
        server.at(target.as_str(), GamepadTarget)?;
    }
    server.at(
        composite_path(index),
        CompositeDevice {
            index,
            shared: shared.clone(),
        },
    )?;
    Ok(())
}
