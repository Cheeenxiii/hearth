//! A private system bus, and a fake InputPlumber and a fake UPower serving
//! it, for the compositor's level 2 scenarios, the shell's tests and
//! `cargo xtask shell-screens`. Test support only: no product binary depends
//! on it.
//!
//! The fake InputPlumber implements the part of InputPlumber's D-Bus API the
//! compositor uses (ADR 0011, 0023), as `src/` of InputPlumber 0.86.1
//! behaves, except for one pinned fix:
//!
//! - its bus name, an object manager, and composite devices with a writable
//!   `InterceptMode` and the `TargetDevices` they list, which InputPlumber
//!   never announces as changed; a gamepad target is a separate object with
//!   `org.shadowblip.Input.Gamepad`, which exists before it is attached;
//! - the device profile of a composite device, which it starts with and which
//!   `LoadProfileFromYaml` replaces. The fake translates only the quick button
//!   by it: a scenario sends the other events as they come out of the profile;
//! - `StopTargetDevice` drops the target from its composite device, so that
//!   `TargetDevices` no longer lists it and the device's next suspension
//!   works. This is the behaviour of the InputPlumber Hearth pins in its
//!   image, not of 0.86.1, which leaves the dead target in the device's maps
//!   and fails the next suspension (ADR 0023). The manager answers the stop
//!   before the object leaves the bus, as the object goes with the target's
//!   task;
//! - D-Bus targets emitting `InputEvent`;
//! - on a composite device that can vibrate, `org.shadowblip.Output.ForceFeedback`,
//!   which InputPlumber adds apart from the device: its writable `Enabled` and
//!   `Stop`, which does nothing while `Enabled` is false;
//! - the manager's `GamepadOrder`. The manager keeps an internal list: it
//!   appends a device when a gamepad target is attached to a device the list
//!   lacks, and removes it when the device goes, and each change sets the
//!   property to the list and announces it. A write stores the list as
//!   given, filtered or not, in the property, and answers at once. The
//!   manager's list takes this order, with the devices left out of it last;
//!   the fake then suspends the listed devices in turn, stopping every
//!   target but the D-Bus one, debug targets included, 200 ms per target
//!   (scaled down), waits, and resumes the devices one by one in that order.
//!   Of the writes made meanwhile, only the last one follows. This is the
//!   manager of Hearth's image: that of 0.86.1 keeps the order in the
//!   property only, and carries out every write, in any order (ADR 0023). A
//!   resumed device stops the targets attached during its suspension whose
//!   type it did not have before, and creates its targets again, by type;
//! - debug targets the manager creates, attaches and stops: their
//!   `InputCapabilityReport` is the empty header until, a moment after the
//!   attachment, the fake publishes the capabilities and announces them,
//!   as InputPlumber does from its polling loop; they emit `InputReport`. A
//!   new target takes the lowest free path, that of a stopped one included.
//!   A stop of an unknown path is answered like any other.
//!
//! Every mode and order write is recorded, and so is the order the virtual
//! gamepads were created in, so scenarios observe what the compositor asked
//! of InputPlumber and what games would see.
//!
//! A controller's events reach its D-Bus target as in `src/` of InputPlumber,
//! by intercept mode:
//!
//! - `0`, in which a device starts: nothing is intercepted; a debug target
//!   receives the device's reports;
//! - `1`: only a Guide press is intercepted, and switches the device to mode
//!   `3` without any signal; a debug target receives the device's reports;
//! - `2`: every event is intercepted;
//! - `3`: every gamepad event is intercepted. The volume keys are keyboard
//!   events, which go to a virtual keyboard this fake does not have.
//!
//! Quick reaches the D-Bus target in every mode and changes none while the
//! device's profile maps the quick button to a D-Bus event, as the image's
//! default profile does (ADR 0012); it is a gamepad event otherwise. A switch to
//! mode `0` or `1` releases what the D-Bus target reported pressed, and the load
//! of a profile does not. The target reports changes only, so it does not report
//! the release that follows again.

mod debug_report;
mod upower;

use std::collections::{BTreeMap, BTreeSet, HashMap};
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

pub use crate::debug_report::{GamepadAxis, GamepadButton, capabilities, report};
pub use crate::upower::{DisplayDevice, FakeUPower};

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const MANAGER_PATH: &str = "/org/shadowblip/InputPlumber";
const MANAGER_OBJECT: &str = "/org/shadowblip/InputPlumber/Manager";
const MANAGER_INTERFACE: &str = "org.shadowblip.InputManager";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const DEBUG_DEVICE: &str = "org.shadowblip.Input.Debug";
const COMPOSITE_DEVICE: &str = "org.shadowblip.Input.CompositeDevice";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// Longest wait for a state of the fake.
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);
/// How long a debug target takes to learn the capabilities of its device.
const PUBLISH_DELAY: Duration = Duration::from_millis(30);
/// Pause between the steps of a reordering; InputPlumber's are 100 ms.
const RESUME_STEP: Duration = Duration::from_millis(10);
/// Pause after each target a suspension stops; InputPlumber's is 200 ms.
const STOP_STEP: Duration = Duration::from_millis(20);
/// How long the manager takes to stop a target and answer.
const STOP_REPLY_DELAY: Duration = Duration::from_millis(40);
/// How long the object of a stopped target stays on the bus after the answer.
const OBJECT_REMOVAL_DELAY: Duration = Duration::from_millis(20);
/// Pause between the creation of a target and its attachment.
const ATTACH_STEP: Duration = Duration::from_millis(5);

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

/// The event of the Guide button, the only one mode `1` intercepts.
const GUIDE: &str = "ui_guide";
/// The event of the quick button.
const QUICK: &str = "ui_quick";
/// The target of a profile's mapping that makes Quick a D-Bus event.
const QUICK_TARGET: &str = "- dbus: ui_quick";

/// The intercept mode of a device and every mode written to it.
#[derive(Default)]
struct ModeState {
    current: u32,
    writes: Vec<u32>,
    /// Whether the D-Bus target last reported each event pressed.
    reported: BTreeMap<String, bool>,
}

impl ModeState {
    /// Whether the D-Bus target reports an event in the current mode, under
    /// `profile`; applies the switch a Guide press causes in mode `1`.
    fn reports(&mut self, profile: &str, event: &str, value: f64) -> bool {
        let pressed = value != 0.0;
        let intercepted = match self.current {
            _ if event == QUICK && profile.contains(QUICK_TARGET) => true,
            1 if event == GUIDE && pressed => {
                self.current = 3;
                true
            }
            2 | 3 => true,
            _ => false,
        };
        intercepted && self.reported.insert(event.to_owned(), pressed) != Some(pressed)
    }

    /// Takes a mode written to the device; returns the events the D-Bus
    /// target releases.
    fn write(&mut self, mode: u32) -> Vec<String> {
        self.writes.push(mode);
        let switched = std::mem::replace(&mut self.current, mode) != mode;
        if !switched || mode > 1 {
            return Vec::new();
        }
        self.reported
            .iter_mut()
            .filter_map(|(event, pressed)| std::mem::take(pressed).then(|| event.clone()))
            .collect()
    }

    /// The device starts again, with nothing held.
    fn reset(&mut self) {
        self.current = 0;
        self.reported.clear();
    }
}

/// Emits `event` from the D-Bus target of the device.
fn emit_input_event(
    connection: &Connection,
    index: u32,
    event: &str,
    value: f64,
) -> zbus::Result<()> {
    connection.emit_signal(
        None::<()>,
        target_path(index),
        DBUS_DEVICE,
        "InputEvent",
        &(event, value),
    )
}

/// Sends an event of the device where its mode and profile route it; returns
/// whether its D-Bus target reports it.
fn send(
    connection: &Connection,
    index: u32,
    state: &mut State,
    event: &str,
    value: f64,
) -> anyhow::Result<bool> {
    let profile = state
        .profiles
        .get(&index)
        .map_or(DEFAULT_PROFILE, String::as_str);
    let mode = state.modes.entry(index).or_default();
    let reported = mode.reports(profile, event, value);
    if reported {
        emit_input_event(connection, index, event, value)?;
    }
    Ok(reported)
}

/// The device profile a device starts with: two mappings of the image's default
/// profile.
pub const DEFAULT_PROFILE: &str = "\
version: 1
kind: DeviceProfile
name: Default
mapping:
- name: LeftTop
  source_event:
    gamepad:
      button: LeftTop
  target_events:
  - gamepad:
      button: LeftPaddle1
- name: QuickAccess
  source_event:
    gamepad:
      button: QuickAccess
  target_events:
  - dbus: ui_quick
";

/// A profile loaded into a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileLoad {
    pub yaml: String,
    /// The device's intercept mode when it was loaded.
    pub mode: u32,
}

/// The motors of a device, which a game turned on.
struct Motors {
    enabled: bool,
    turning: bool,
}

/// A debug target the manager created.
struct DebugTarget {
    /// Tells it from the targets that had the same path before it.
    serial: u32,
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
    /// What `TargetDevices` lists.
    attached: Vec<String>,
    /// Whether the device is suspended.
    suspended: bool,
    /// How many debug targets the device had when it was suspended.
    suspended_debug_targets: usize,
}

/// What the fake InputPlumber keeps, shared with the objects it serves.
#[derive(Default)]
struct State {
    /// Intercept modes of every device, by device index.
    modes: BTreeMap<u32, ModeState>,
    /// The profile of every device that has another than
    /// [`DEFAULT_PROFILE`].
    profiles: BTreeMap<u32, String>,
    /// Every profile loaded into a device, by device index, oldest first.
    profile_loads: BTreeMap<u32, Vec<ProfileLoad>>,
    /// The targets of every device.
    targets: BTreeMap<u32, Targets>,
    /// The motors of the devices that can vibrate.
    motors: BTreeMap<u32, Motors>,
    /// How many of the next writes of `Enabled` fail.
    failing_vibration_writes: u32,
    /// The manager's own list: the devices that had a gamepad target
    /// attached, in the order last written, then that of attachment.
    internal_order: Vec<String>,
    /// The value of `GamepadOrder`: the internal list after each change of
    /// it, the list as written until the manager has taken a write.
    order_property: Vec<String>,
    /// Whether the resumption of suspended devices waits.
    resume_held: bool,
    /// Whether the reply to the device listing waits, in the read of the
    /// first device's source devices.
    listing_held: bool,
    /// How many listings have waited for the release since the last start.
    listings_held: u32,
    /// How many of the next reads of `GamepadOrder` fail.
    failing_order_reads: u32,
    /// How many of the next writes of an intercept mode fail.
    failing_mode_writes: u32,
    /// How many of the next loads of a device profile fail.
    failing_profile_loads: u32,
    /// Whether the replies to the creation of debug targets wait.
    creation_replies_held: bool,
    /// Every order written to `GamepadOrder`, oldest first, with the
    /// devices it names.
    order_writes: Vec<Vec<u32>>,
    /// How many debug targets existed when each order was written.
    debug_targets_at_order_writes: Vec<usize>,
    /// The devices that got a virtual gamepad, in the order it was created.
    gamepad_creations: Vec<u32>,
    /// How many reorderings are under way.
    reorderings: u32,
    /// The debug targets, by object path.
    debug_targets: BTreeMap<String, DebugTarget>,
    /// The paths of stopped debug targets whose object is still on the bus,
    /// which no new target takes.
    leaving_debug_targets: BTreeSet<String>,
    /// The capability report new debug targets publish once attached.
    capabilities: Vec<u8>,
    /// How many debug targets have been created: the serial of the next one.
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

    /// Waits while the listing is held, as the reply to a listing is built.
    async fn pass_listing_hold(&self) {
        {
            let mut state = self.lock();
            if !state.listing_held {
                return;
            }
            state.listings_held += 1;
        }
        while self.lock().listing_held {
            async_io::Timer::after(POLL).await;
        }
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
    async fn source_device_paths(&self) -> Vec<String> {
        self.shared.pass_listing_hold().await;
        Vec::new()
    }

    #[zbus(property)]
    fn profile_name(&self) -> String {
        self.get_profile_yaml()
            .lines()
            .find_map(|line| line.strip_prefix("name: "))
            .unwrap_or_default()
            .to_owned()
    }

    fn get_profile_yaml(&self) -> String {
        self.shared
            .lock()
            .profiles
            .get(&self.index)
            .map_or_else(|| DEFAULT_PROFILE.to_owned(), String::clone)
    }

    fn load_profile_from_yaml(&self, profile: String) -> fdo::Result<()> {
        let mut state = self.shared.lock();
        if state.failing_profile_loads > 0 {
            state.failing_profile_loads -= 1;
            return Err(fdo::Error::Failed("profile not loaded".to_owned()));
        }
        let mode = state.modes.entry(self.index).or_default().current;
        state.profiles.insert(self.index, profile.clone());
        state
            .profile_loads
            .entry(self.index)
            .or_default()
            .push(ProfileLoad {
                yaml: profile,
                mode,
            });
        Ok(())
    }

    #[zbus(property)]
    fn intercept_mode(&self) -> u32 {
        self.shared
            .lock()
            .modes
            .get(&self.index)
            .map_or(0, |state| state.current)
    }

    /// Takes the device shared: a held listing reads its properties
    /// meanwhile, and a write that waited for it would stop the next one.
    #[zbus(property)]
    fn set_intercept_mode(
        &self,
        mode: u32,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> zbus::Result<()> {
        let connection = Connection::from(connection.clone());
        let mut state = self.shared.lock();
        if state.failing_mode_writes > 0 {
            state.failing_mode_writes -= 1;
            return Err(zbus::Error::Failure("not authorized".to_owned()));
        }
        for event in state.modes.entry(self.index).or_default().write(mode) {
            emit_input_event(&connection, self.index, &event, 0.0)?;
        }
        Ok(())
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

struct ForceFeedback {
    index: u32,
    shared: Shared,
}

#[zbus::interface(name = "org.shadowblip.Output.ForceFeedback")]
impl ForceFeedback {
    #[zbus(property)]
    fn enabled(&self) -> bool {
        self.shared
            .lock()
            .motors
            .get(&self.index)
            .is_none_or(|motors| motors.enabled)
    }

    #[zbus(property)]
    fn set_enabled(&self, enabled: bool) -> zbus::Result<()> {
        let mut state = self.shared.lock();
        if state.failing_vibration_writes > 0 {
            state.failing_vibration_writes -= 1;
            return Err(zbus::Error::Failure("not authorized".to_owned()));
        }
        if let Some(motors) = state.motors.get_mut(&self.index) {
            motors.enabled = enabled;
        }
        Ok(())
    }

    fn stop(&self) {
        if let Some(motors) = self.shared.lock().motors.get_mut(&self.index)
            && motors.enabled
        {
            motors.turning = false;
        }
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
    fn gamepad_order(&self) -> fdo::Result<Vec<String>> {
        let mut state = self.shared.lock();
        if state.failing_order_reads > 0 {
            state.failing_order_reads -= 1;
            return Err(fdo::Error::AccessDenied("not authorized".to_owned()));
        }
        Ok(state.order_property.clone())
    }

    /// Stores the list as given and answers; the devices it names are then
    /// suspended and resumed in that order.
    #[zbus(property)]
    fn set_gamepad_order(
        &mut self,
        order: Vec<String>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) {
        let write = {
            let mut state = self.shared.lock();
            state
                .order_writes
                .push(order.iter().filter_map(|path| device_index(path)).collect());
            state.order_property = order.clone();
            let debug_targets = state.debug_targets.len();
            state.debug_targets_at_order_writes.push(debug_targets);
            state.reorderings += 1;
            state.order_writes.len()
        };
        let connection = zbus::blocking::Connection::from(connection.clone());
        let shared = self.shared.clone();
        thread::spawn(move || {
            if let Err(error) = reorder(&connection, &shared, write, &order) {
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
        let path = new_debug_target(&self.shared)
            .map_err(|error| fdo::Error::Failed(error.to_string()))?;
        server
            .at(
                path.as_str(),
                DebugObject {
                    path: path.clone(),
                    shared: self.shared.clone(),
                },
            )
            .await?;
        while self.shared.lock().creation_replies_held {
            async_io::Timer::after(POLL).await;
        }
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
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> fdo::Result<()> {
        async_io::Timer::after(STOP_REPLY_DELAY).await;
        {
            let mut state = self.shared.lock();
            if state.debug_targets.remove(&target).is_none() {
                return Ok(());
            }
            state.leaving_debug_targets.insert(target.clone());
            for targets in state.targets.values_mut() {
                targets.attached.retain(|attached| *attached != target);
            }
        }
        let connection = zbus::blocking::Connection::from(connection.clone());
        let shared = self.shared.clone();
        thread::spawn(move || {
            thread::sleep(OBJECT_REMOVAL_DELAY);
            if let Err(error) = connection
                .object_server()
                .remove::<DebugObject, _>(target.as_str())
            {
                eprintln!("the fake InputPlumber cannot remove {target}: {error}");
            }
            shared.lock().leaving_debug_targets.remove(&target);
        });
        Ok(())
    }
}

/// Registers a debug target in the state, which no object serves yet, at the
/// lowest path that is free, as the manager does.
fn new_debug_target(shared: &Shared) -> anyhow::Result<String> {
    let mut state = shared.lock();
    let path = (0u32..)
        .map(|index| format!("{MANAGER_PATH}/devices/target/debug{index}"))
        .find(|path| {
            !state.debug_targets.contains_key(path) && !state.leaving_debug_targets.contains(path)
        })
        .context("no path is left for a debug target")?;
    let serial = state.next_debug_target;
    state.next_debug_target += 1;
    state.debug_targets.insert(
        path.clone(),
        DebugTarget {
            serial,
            device: None,
            report: empty_report(),
            published: false,
        },
    );
    Ok(path)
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

/// Names a new virtual gamepad of a device.
fn new_gamepad(state: &mut State, device: u32) -> String {
    let path = format!(
        "{MANAGER_PATH}/devices/target/gamepad{}",
        state.next_gamepad
    );
    state.next_gamepad += 1;
    state.gamepad_creations.push(device);
    path
}

/// Creates the virtual gamepad of a device, which no device lists yet.
fn create_gamepad(connection: &Connection, shared: &Shared, device: u32) -> anyhow::Result<String> {
    let path = new_gamepad(&mut shared.lock(), device);
    connection
        .object_server()
        .at(path.as_str(), GamepadTarget)?;
    Ok(path)
}

/// Makes the device list a gamepad target. As the manager does, the device
/// is appended to its list only if the list lacks it; the new list, if any,
/// is to be announced.
fn list_gamepad(
    state: &mut State,
    device: u32,
    path: String,
) -> anyhow::Result<Option<Vec<String>>> {
    state
        .targets
        .get_mut(&device)
        .with_context(|| format!("no device {device}"))?
        .attached
        .push(path);
    let composite = composite_path(device);
    if state.internal_order.contains(&composite) {
        return Ok(None);
    }
    state.internal_order.push(composite);
    state.order_property = state.internal_order.clone();
    Ok(Some(state.internal_order.clone()))
}

/// Attaches a gamepad target to a device.
fn attach_gamepad(
    connection: &Connection,
    shared: &Shared,
    device: u32,
    path: String,
) -> anyhow::Result<()> {
    let changed = list_gamepad(&mut shared.lock(), device, path)?;
    changed.map_or(Ok(()), |order| announce_gamepad_order(connection, order))
}

/// Announces a change of `GamepadOrder` the way the property does.
fn announce_gamepad_order(connection: &Connection, order: Vec<String>) -> anyhow::Result<()> {
    let changed = HashMap::from([("GamepadOrder", Value::from(order))]);
    connection.emit_signal(
        None::<()>,
        MANAGER_OBJECT,
        PROPERTIES,
        "PropertiesChanged",
        &(MANAGER_INTERFACE, changed, Vec::<&str>::new()),
    )?;
    Ok(())
}

/// Puts the manager's list in the order written, the devices left out last,
/// and returns it.
fn keep_order(state: &mut State, order: &[String]) -> Vec<String> {
    state.internal_order.sort_by_key(|device| {
        order
            .iter()
            .position(|other| other == device)
            .unwrap_or(order.len())
    });
    state.order_property = state.internal_order.clone();
    state.internal_order.clone()
}

/// Suspends the devices of `order` that exist, then resumes them one by one
/// in that order, as the manager does on a write of `GamepadOrder`, the
/// `write`th. Nothing is done if another write came while this one waited.
fn reorder(
    connection: &Connection,
    shared: &Shared,
    write: usize,
    order: &[String],
) -> anyhow::Result<()> {
    let _turn = shared
        .reordering
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let listed = {
        let mut state = shared.lock();
        if state.order_writes.len() != write {
            return Ok(());
        }
        keep_order(&mut state, order)
    };
    announce_gamepad_order(connection, listed)?;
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
        while shared.lock().resume_held {
            thread::sleep(POLL);
        }
        resume(connection, shared, device)?;
        thread::sleep(RESUME_STEP);
    }
    Ok(())
}

/// Stops every target of the device but its D-Bus one, one after the other,
/// and empties `TargetDevices`.
fn suspend(connection: &Connection, shared: &Shared, device: u32) -> anyhow::Result<()> {
    let stopped = {
        let mut state = shared.lock();
        let Some(targets) = state.targets.get_mut(&device) else {
            return Ok(());
        };
        targets.suspended = true;
        let listed = std::mem::take(&mut targets.attached);
        let debug = listed
            .iter()
            .filter(|target| state.debug_targets.contains_key(*target))
            .count();
        if let Some(targets) = state.targets.get_mut(&device) {
            targets.suspended_debug_targets = debug;
        }
        listed
    };
    for target in &stopped {
        if remove_target(connection, shared, target)? {
            thread::sleep(STOP_STEP);
        }
    }
    Ok(())
}

/// Removes the object of a target that is still served; returns whether it
/// was. A target the manager stopped earlier is gone already.
fn remove_target(connection: &Connection, shared: &Shared, target: &str) -> anyhow::Result<bool> {
    let server = connection.object_server();
    if !target.contains("/debug") {
        return Ok(server.remove::<GamepadTarget, _>(target)?);
    }
    let removed = server.remove::<DebugObject, _>(target)?;
    shared.lock().debug_targets.remove(target);
    Ok(removed)
}

/// Sets the targets the device had before it was suspended: the targets
/// attached meanwhile are stopped, unless their type is one it had, and
/// the others are created again, by type.
fn resume(connection: &Connection, shared: &Shared, device: u32) -> anyhow::Result<()> {
    let (attached, suspended_debug_targets) = {
        let mut state = shared.lock();
        let Some(targets) = state.targets.get_mut(&device) else {
            return Ok(());
        };
        targets.suspended = false;
        let suspended_debug_targets = targets.suspended_debug_targets;
        let attached = if suspended_debug_targets > 0 {
            Vec::new()
        } else {
            std::mem::take(&mut targets.attached)
        };
        (attached, suspended_debug_targets)
    };
    for target in &attached {
        remove_target(connection, shared, target)?;
    }
    let path = new_gamepad(&mut shared.lock(), device);
    connection
        .object_server()
        .at(path.as_str(), GamepadTarget)?;
    thread::sleep(ATTACH_STEP);
    let changed = list_gamepad(&mut shared.lock(), device, path)?;
    if let Some(order) = changed {
        announce_gamepad_order(connection, order)?;
    }
    let running_debug_targets = shared.lock().targets.get(&device).map_or(0, |targets| {
        targets
            .attached
            .iter()
            .filter(|target| target.contains("/debug"))
            .count()
    });
    if running_debug_targets == 0 {
        for _ in 0..suspended_debug_targets {
            let path = new_debug_target(shared)?;
            connection.object_server().at(
                path.as_str(),
                DebugObject {
                    path: path.clone(),
                    shared: shared.clone(),
                },
            )?;
            thread::sleep(ATTACH_STEP);
            attach_debug_target(connection, shared, &path, device)?;
        }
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
        fake.connect(false)?;
        Ok(fake)
    }

    /// Serves the devices and takes the bus name; the listing waits for
    /// [`FakeInputPlumber::release_listing`] if `hold_listing`.
    fn connect(&mut self, hold_listing: bool) -> anyhow::Result<()> {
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
        {
            let mut state = self.shared.lock();
            state.listing_held = hold_listing;
            state.listings_held = 0;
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
    /// appends the device to the manager's list.
    pub fn attach_gamepad_to(&self, index: u32) -> anyhow::Result<()> {
        let path = self.create_gamepad(index)?;
        self.attach_gamepad(index, path)
    }

    /// Creates the virtual gamepad of the device without attaching it;
    /// returns its path.
    pub fn create_gamepad(&self, index: u32) -> anyhow::Result<String> {
        create_gamepad(self.connection()?, &self.shared, index)
    }

    /// Attaches the gamepad target at `path` to the device.
    pub fn attach_gamepad(&self, index: u32, path: String) -> anyhow::Result<()> {
        attach_gamepad(self.connection()?, &self.shared, index, path)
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

    /// Announces that the controller went and came back, at the same path and
    /// with a gamepad target, without changing what is served.
    pub fn announce_replug(&self, index: u32) -> anyhow::Result<()> {
        let path = ObjectPath::try_from(composite_path(index))?;
        self.connection()?.emit_signal(
            None::<()>,
            MANAGER_PATH,
            OBJECT_MANAGER,
            "InterfacesRemoved",
            &(path, vec![COMPOSITE_DEVICE]),
        )?;
        self.reannounce_device(index)?;
        let order = self.shared.lock().order_property.clone();
        announce_gamepad_order(self.connection()?, order)
    }

    /// Announces a controller that a held listing does not hold, as
    /// InterfacesAdded does, and lists it in `GamepadOrder`; returns its
    /// index. The controller is not served.
    pub fn announce_device_missing_from_listing(&mut self) -> anyhow::Result<u32> {
        let index = self.next_index;
        self.next_index += 1;
        {
            let mut state = self.shared.lock();
            state.internal_order.push(composite_path(index));
            state.order_property = state.internal_order.clone();
        }
        self.reannounce_device(index)?;
        Ok(index)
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
        let order = {
            let mut state = self.shared.lock();
            let path = composite_path(index);
            state.internal_order.retain(|device| *device != path);
            state.order_property = state.internal_order.clone();
            for target in &targets {
                state.debug_targets.remove(target);
            }
            state.internal_order.clone()
        };
        announce_gamepad_order(self.connection()?, order)
    }

    /// Gives the controller motors, as InputPlumber finds them apart from the
    /// device; they are turning.
    pub fn add_motors(&self, index: u32) -> anyhow::Result<()> {
        self.shared.lock().motors.insert(
            index,
            Motors {
                enabled: true,
                turning: true,
            },
        );
        serve_motors(self.connection()?, index, &self.shared)
    }

    /// A game turns the motors of the controller on, if games may use them.
    pub fn turn_motors_on(&self, index: u32) {
        if let Some(motors) = self.shared.lock().motors.get_mut(&index) {
            motors.turning |= motors.enabled;
        }
    }

    /// Makes the next write that lets games use the motors, or not, fail.
    pub fn fail_vibration_write(&self) {
        self.shared.lock().failing_vibration_writes = 1;
    }

    /// Waits until games may make the controller vibrate, or may not.
    pub fn wait_vibration(&self, index: u32, enabled: bool) -> anyhow::Result<()> {
        self.wait_until(
            |state| {
                state
                    .motors
                    .get(&index)
                    .is_some_and(|motors| motors.enabled == enabled)
            },
            &format!("the vibration of controller {index} to be {enabled}"),
        )
    }

    /// Waits until the motors of the controller are off.
    pub fn wait_motors_off(&self, index: u32) -> anyhow::Result<()> {
        self.wait_until(
            |state| {
                state
                    .motors
                    .get(&index)
                    .is_some_and(|motors| !motors.turning)
            },
            &format!("the motors of controller {index} to stop"),
        )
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

    /// The controller sends `event` with `value`: `1.0` pressed, `0.0`
    /// released. It is emitted as `InputEvent(event, value)` from the
    /// controller's D-Bus target if that is where its intercept mode routes
    /// it and the target has not reported it already. Nothing observes it
    /// otherwise.
    pub fn emit(&self, index: u32, event: &str, value: f64) -> anyhow::Result<()> {
        let connection = self.connection()?;
        let mut state = self.shared.lock();
        send(connection, index, &mut state, event, value).map(drop)
    }

    /// Like [`FakeInputPlumber::emit`], but fails unless the D-Bus target
    /// reports the event, so that a scenario observes what the compositor
    /// does with it rather than what the fake's mode does.
    pub fn emit_intercepted(&self, index: u32, event: &str, value: f64) -> anyhow::Result<()> {
        self.emit_sequence(index, &[(event, value)]).map(drop)
    }

    /// Like [`FakeInputPlumber::emit_intercepted`] for several events, with
    /// no mode written between them; returns the mode they leave.
    pub fn emit_sequence(&self, index: u32, events: &[(&str, f64)]) -> anyhow::Result<u32> {
        let connection = self.connection()?;
        let mut state = self.shared.lock();
        for &(event, value) in events {
            if !send(connection, index, &mut state, event, value)? {
                bail!(
                    "controller {index} in mode {} does not report {event} {value}",
                    state.modes.entry(index).or_default().current
                );
            }
        }
        Ok(state.modes.entry(index).or_default().current)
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

    /// Holds the resumption of suspended devices until
    /// [`FakeInputPlumber::release_resume`], so that a scenario acts while
    /// they are suspended.
    pub fn hold_resume(&self) {
        self.shared.lock().resume_held = true;
    }

    /// Lets the suspended devices resume.
    pub fn release_resume(&self) {
        self.shared.lock().resume_held = false;
    }

    /// Waits until `count` debug targets have been created, stopped or not.
    pub fn wait_debug_targets_created(&self, count: u32) -> anyhow::Result<()> {
        self.wait_until(
            |state| state.next_debug_target >= count,
            &format!("{count} debug targets to be created"),
        )
    }

    /// Makes a client that lists the objects fail to read `GamepadOrder`:
    /// the listing, which reads every property, leaves it out, and the next
    /// read fails.
    pub fn fail_order_read(&self) {
        self.shared.lock().failing_order_reads = 2;
    }

    /// Holds the replies to the creation of debug targets, which exist
    /// meanwhile, until [`FakeInputPlumber::release_creation_replies`].
    pub fn hold_creation_replies(&self) {
        self.shared.lock().creation_replies_held = true;
    }

    /// Lets the held replies go.
    pub fn release_creation_replies(&self) {
        self.shared.lock().creation_replies_held = false;
    }

    /// Waits until the device is suspended.
    pub fn wait_suspended(&self, index: u32) -> anyhow::Result<()> {
        self.wait_until(
            |state| {
                state
                    .targets
                    .get(&index)
                    .is_some_and(|targets| targets.suspended)
            },
            &format!("controller {index} to be suspended"),
        )
    }

    /// The paths `TargetDevices` of the controller lists.
    pub fn target_devices(&self, index: u32) -> Vec<String> {
        self.shared
            .lock()
            .targets
            .get(&index)
            .map(|targets| targets.attached.clone())
            .unwrap_or_default()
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

    /// The serials of the debug targets attached to the controller, which no
    /// two targets share, unlike their paths.
    pub fn debug_targets_of(&self, index: u32) -> Vec<u32> {
        self.shared
            .lock()
            .debug_targets
            .values()
            .filter(|target| target.device == Some(index))
            .map(|target| target.serial)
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

    /// Waits until a debug target that is not one of `replaced` is attached
    /// to the controller.
    pub fn wait_replaced_debug_target(&self, index: u32, replaced: &[u32]) -> anyhow::Result<()> {
        self.wait_until(
            |state| {
                state.debug_targets.values().any(|target| {
                    target.device == Some(index) && !replaced.contains(&target.serial)
                })
            },
            &format!("a new debug target on controller {index}"),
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

    /// Makes the next `count` writes of an intercept mode fail. They change
    /// nothing and are not recorded.
    pub fn fail_mode_writes(&self, count: u32) {
        self.shared.lock().failing_mode_writes = count;
    }

    /// Makes the next load of a device profile fail.
    pub fn fail_profile_load(&self) {
        self.shared.lock().failing_profile_loads = 1;
    }

    /// Every profile loaded into the controller, oldest first.
    pub fn profile_loads(&self, index: u32) -> Vec<ProfileLoad> {
        self.shared
            .lock()
            .profile_loads
            .get(&index)
            .cloned()
            .unwrap_or_default()
    }

    /// Waits until `count` profiles have been loaded into the controller in
    /// all, and returns the last one.
    pub fn wait_profile_load(&self, index: u32, count: usize) -> anyhow::Result<ProfileLoad> {
        self.wait_until(
            |state| {
                state
                    .profile_loads
                    .get(&index)
                    .is_some_and(|loads| loads.len() >= count)
            },
            &format!("{count} profiles loaded into controller {index}"),
        )?;
        self.profile_loads(index)
            .pop()
            .context("no profile was loaded")
    }

    /// Every order written to `GamepadOrder`, oldest first.
    pub fn order_writes(&self) -> Vec<Vec<u32>> {
        self.shared.lock().order_writes.clone()
    }

    /// How many debug targets existed when each order was written, oldest
    /// write first.
    pub fn debug_targets_at_order_writes(&self) -> Vec<usize> {
        self.shared.lock().debug_targets_at_order_writes.clone()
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
        self.stop();
        self.connect(false)
    }

    /// Like [`FakeInputPlumber::restart`], but the reply to the first device
    /// listing waits for [`FakeInputPlumber::release_listing`], so that a
    /// scenario sends signals before it, as the signals of the devices
    /// InputPlumber creates after taking its bus name are.
    pub fn restart_holding_listing(&mut self) -> anyhow::Result<()> {
        self.stop();
        self.connect(true)
    }

    /// Waits until `count` listings have been asked for since the restart and
    /// held.
    pub fn wait_listings_held(&self, count: u32) -> anyhow::Result<()> {
        self.wait_until(
            |state| state.listings_held >= count,
            &format!("{count} held device listings"),
        )
    }

    /// Lets the held listing be answered.
    pub fn release_listing(&self) {
        self.shared.lock().listing_held = false;
    }

    /// Drops the connection: the controllers go back to mode `0` and to
    /// their first profile, games may use their motors, and no debug target
    /// survives.
    fn stop(&mut self) {
        self.connection = None;
        {
            let mut state = self.shared.lock();
            for mode in state.modes.values_mut() {
                mode.reset();
            }
            for motors in state.motors.values_mut() {
                motors.enabled = true;
            }
            state.profiles.clear();
            state.debug_targets.clear();
            state.leaving_debug_targets.clear();
            for targets in state.targets.values_mut() {
                targets.attached.retain(|target| !target.contains("/debug"));
            }
        }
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
    if shared.lock().motors.contains_key(&index) {
        serve_motors(connection, index, shared)?;
    }
    Ok(())
}

fn serve_motors(connection: &Connection, index: u32, shared: &Shared) -> anyhow::Result<()> {
    connection.object_server().at(
        composite_path(index),
        ForceFeedback {
            index,
            shared: shared.clone(),
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_PROFILE, ModeState, QUICK_TARGET};

    /// What the image changes in InputPlumber's default profile.
    const PROFILE_PATCH: &str = include_str!(
        "../../../image/inputplumber/patches/0006-feat-profiles-send-the-quick-access-button-to-D-Bus-.patch"
    );

    fn trimmed<'a>(lines: impl Iterator<Item = &'a str>) -> String {
        lines.map(str::trim).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn the_quick_button_is_mapped_as_in_the_profile_of_the_image() {
        let added = trimmed(
            PROFILE_PATCH
                .lines()
                .filter(|line| !line.starts_with("+++"))
                .filter_map(|line| line.strip_prefix('+')),
        );
        assert!(added.contains(QUICK_TARGET), "{added}");
        assert!(trimmed(DEFAULT_PROFILE.lines()).contains(&added), "{added}");
    }

    #[test]
    fn a_release_the_mode_switch_made_is_not_reported_again() {
        let mut state = ModeState::default();
        state.write(3);
        assert!(state.reports(DEFAULT_PROFILE, "ui_accept", 1.0));
        assert_eq!(state.write(1), ["ui_accept"]);
        state.write(3);
        assert!(!state.reports(DEFAULT_PROFILE, "ui_accept", 0.0));
        assert!(state.reports(DEFAULT_PROFILE, "ui_accept", 1.0));
    }

    #[test]
    fn a_press_passed_to_the_game_is_not_reported() {
        let mut state = ModeState::default();
        state.write(1);
        assert!(!state.reports(DEFAULT_PROFILE, "ui_accept", 1.0));
        assert!(state.reports(DEFAULT_PROFILE, "ui_quick", 1.0));
        assert!(state.reports(DEFAULT_PROFILE, "ui_guide", 1.0));
        assert_eq!(state.write(1), ["ui_guide", "ui_quick"]);
    }

    #[test]
    fn quick_goes_to_the_game_under_a_profile_that_does_not_map_it() {
        let mut state = ModeState::default();
        state.write(1);
        assert!(!state.reports("name: Other", "ui_quick", 1.0));
        state.write(3);
        assert!(state.reports("name: Other", "ui_quick", 1.0));
    }
}
