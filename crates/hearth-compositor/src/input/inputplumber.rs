//! Bridge to InputPlumber on the system bus (ADR 0011).
//!
//! The bridge writes each composite device's `InterceptMode` from the
//! controller focus and turns the `InputEvent` signals of its D-Bus targets
//! into [`ControllerEvent`]s on the main loop, each with the button labels
//! of its device. The D-Bus work runs on one thread that owns every piece of
//! bus state, so the main loop never waits on the bus: it posts focus
//! changes and receives decoded events. The labels are looked up in udev on
//! that thread too, from the device's `SourceDevicePaths`, when the device
//! appears and when its sources change (ADR 0012).
//!
//! Signals are handled in one loop. The device listing that follows
//! InputPlumber's appearance is awaited in that loop, as no device exists
//! before it; other method calls (mode writes, target lookups) run as
//! separate tasks on the thread's executor and report back to the loop, so
//! a slow or unanswered call never delays an input event. Every call has a
//! timeout. Mode writes to one device are serialised, keeping only the
//! newest pending mode; writes to different devices run concurrently.
//!
//! InputPlumber may be absent, may start late and may restart. The bridge
//! follows its bus name, rediscovers devices through its object manager and
//! applies the current mode to every device as soon as it appears.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use async_executor::LocalExecutor;
use futures_lite::{FutureExt, StreamExt};
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{self, Channel};
use zbus::fdo::DBusProxy;
use zbus::message::Type as MessageType;
use zbus::names::BusName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, Message, MessageStream};

use crate::input::actions::{Decoder, GUIDE_EVENT, QUICK_EVENT};
use crate::input::{ButtonLabels, ControllerEvent, ControllerFocus, ShellInput};
use crate::input::{labels, monotonic_ms};

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const MANAGER_PATH: &str = "/org/shadowblip/InputPlumber";
const COMPOSITE_DEVICE: &str = "org.shadowblip.Input.CompositeDevice";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS_DEVICES: &str = "DbusDevices";
const SOURCE_DEVICE_PATHS: &str = "SourceDevicePaths";

/// The properties of one interface of an object, by name.
type Properties = HashMap<String, OwnedValue>;

/// Delay after a Guide or Quick event in pass mode before the modes are
/// written again: in pass mode, InputPlumber switches a device to mode 2 by
/// itself on these buttons, and does not announce it.
const REASSERT_DELAY: Duration = Duration::from_millis(500);

/// Delay between attempts to reach a system bus that is not there.
const BUS_RETRY_DELAY: Duration = Duration::from_secs(5);

/// Longest wait for the reply to a method call.
const METHOD_TIMEOUT: Duration = Duration::from_secs(2);

/// `InterceptMode` values, from InputPlumber's usage documentation.
const MODE_PASS: u32 = 1;
const MODE_GAMEPAD_ONLY: u32 = 3;

fn mode_for(focus: ControllerFocus) -> u32 {
    match focus {
        ControllerFocus::Game => MODE_PASS,
        ControllerFocus::Shell => MODE_GAMEPAD_ONLY,
    }
}

/// Handle to the bridge thread. Dropping it stops the thread.
#[derive(Debug)]
pub struct InputPlumber {
    commands: async_channel::Sender<ControllerFocus>,
}

impl InputPlumber {
    /// Starts the bridge. `on_input` runs on the main loop for every
    /// decoded event.
    pub fn start<D: 'static>(
        loop_handle: &LoopHandle<'static, D>,
        focus: ControllerFocus,
        mut on_input: impl FnMut(ControllerEvent, &mut D) + 'static,
    ) -> anyhow::Result<InputPlumber> {
        let (events, received): (channel::Sender<ControllerEvent>, Channel<ControllerEvent>) =
            channel::channel();
        loop_handle
            .insert_source(received, move |event, _, data| match event {
                channel::Event::Msg(event) => on_input(event, data),
                channel::Event::Closed => {
                    tracing::error!("the InputPlumber bridge stopped; controllers are unavailable");
                }
            })
            .map_err(|e| e.error)?;
        let (commands, focus_changes) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("inputplumber".into())
            .spawn(move || {
                let executor = Rc::new(LocalExecutor::new());
                async_io::block_on(executor.run(run(
                    executor.clone(),
                    focus,
                    focus_changes,
                    events,
                )))
            })
            .context("cannot start the InputPlumber thread")?;
        Ok(InputPlumber { commands })
    }

    /// Changes who receives controller input; every device is switched to
    /// the matching intercept mode.
    pub fn set_focus(&mut self, focus: ControllerFocus) {
        if self.commands.try_send(focus).is_err() {
            tracing::error!("the InputPlumber bridge stopped; focus change dropped");
        }
    }
}

/// Why the bridge left a bus connection.
enum Exit {
    /// The main loop dropped its handle.
    Stopped,
    /// The connection to the system bus was lost.
    Disconnected,
}

async fn run(
    executor: Rc<LocalExecutor<'static>>,
    focus: ControllerFocus,
    focus_changes: async_channel::Receiver<ControllerFocus>,
    events: channel::Sender<ControllerEvent>,
) {
    let mut bridge = Bridge {
        executor,
        focus,
        focus_changes,
        events,
        devices: HashMap::new(),
        next_device_id: 0,
        probed_targets: HashSet::new(),
        decoder: Decoder::default(),
        owner: None,
        reassert_at: None,
    };
    let mut bus_missing_logged = false;
    loop {
        match connect().await {
            Ok(connection) => {
                bus_missing_logged = false;
                match bridge.serve(&connection).await {
                    Ok(Exit::Stopped) => return,
                    Ok(Exit::Disconnected) => {
                        tracing::warn!("lost the system bus");
                    }
                    Err(error) => tracing::error!("InputPlumber bridge: {error:#}"),
                }
                bridge.forget_all();
                bridge.owner = None;
            }
            Err(error) => {
                if !bus_missing_logged {
                    bus_missing_logged = true;
                    tracing::warn!(%error, "no system bus; controllers wait for it");
                }
            }
        }
        if !bridge.wait_retry().await {
            return;
        }
    }
}

async fn connect() -> zbus::Result<Connection> {
    zbus::connection::Builder::system()?
        .method_timeout(METHOD_TIMEOUT)
        .build()
        .await
}

/// A composite device: one controller as InputPlumber presents it.
#[derive(Debug)]
struct Device {
    /// Tells this device from an earlier one at the same path, so that the
    /// result of a call made for the earlier one is not applied to it.
    id: u64,
    /// Its D-Bus targets, which emit the intercepted events.
    targets: Vec<OwnedObjectPath>,
    /// Counts the reads and changes of `targets`, so that a read is applied
    /// only if nothing newer happened since it was made.
    targets_generation: u64,
    /// Whether a mode write is in flight.
    writing: bool,
    /// The mode to write once the write in flight ends.
    queued_mode: Option<u32>,
    /// Whether the last write of its mode failed, so failures are logged
    /// once.
    write_failed: bool,
    /// The labels of its buttons, from its source devices.
    labels: ButtonLabels,
    /// Counts the reads and changes of its source devices, like
    /// `targets_generation`.
    sources_generation: u64,
}

/// The result of a method call, reported to the signal loop.
enum Completion {
    ModeWritten {
        path: OwnedObjectPath,
        device: u64,
        mode: u32,
        result: zbus::Result<()>,
    },
    TargetsRead {
        path: OwnedObjectPath,
        device: u64,
        generation: u64,
        targets: zbus::Result<Vec<OwnedObjectPath>>,
    },
    SourcesRead {
        path: OwnedObjectPath,
        device: u64,
        generation: u64,
        sources: zbus::Result<Vec<String>>,
    },
}

/// Starts method calls on the bridge's executor for one bus connection.
/// Results reach the signal loop through `done`; results of calls that end
/// after the connection was left are dropped with their channel.
struct Calls {
    executor: Rc<LocalExecutor<'static>>,
    connection: Connection,
    done: async_channel::Sender<Completion>,
}

impl Calls {
    fn spawn(&self, call: impl Future<Output = Completion> + 'static) {
        let done = self.done.clone();
        self.executor
            .spawn(async move {
                // The signal loop is gone once the connection is left; the
                // result is then of no use.
                let _ = done.send(call.await).await;
            })
            .detach();
    }

    fn write_mode(&self, path: &OwnedObjectPath, device: u64, mode: u32) {
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let result = connection
                .call_method(
                    Some(BUS_NAME),
                    path.as_str(),
                    Some(PROPERTIES),
                    "Set",
                    &(COMPOSITE_DEVICE, "InterceptMode", Value::from(mode)),
                )
                .await
                .map(drop);
            Completion::ModeWritten {
                path,
                device,
                mode,
                result,
            }
        });
    }

    /// Reads the D-Bus targets of a device again.
    fn read_targets(&self, path: &OwnedObjectPath, device: &mut Device) {
        device.targets_generation += 1;
        let id = device.id;
        let generation = device.targets_generation;
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let targets = get_property(&connection, &path, DBUS_DEVICES)
                .await
                .map(|value| object_paths(&value));
            Completion::TargetsRead {
                path,
                device: id,
                generation,
                targets,
            }
        });
    }

    /// Reads the source device paths of a device again.
    fn read_sources(&self, path: &OwnedObjectPath, device: &mut Device) {
        device.sources_generation += 1;
        let id = device.id;
        let generation = device.sources_generation;
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let sources = get_property(&connection, &path, SOURCE_DEVICE_PATHS)
                .await
                .map(|value| strings(&value));
            Completion::SourcesRead {
                path,
                device: id,
                generation,
                sources,
            }
        });
    }
}

/// Reads a property of the composite device at `path`.
async fn get_property(
    connection: &Connection,
    path: &OwnedObjectPath,
    name: &str,
) -> zbus::Result<OwnedValue> {
    let reply = connection
        .call_method(
            Some(BUS_NAME),
            path.as_str(),
            Some(PROPERTIES),
            "Get",
            &(COMPOSITE_DEVICE, name),
        )
        .await?;
    reply.body().deserialize::<OwnedValue>()
}

/// The composite devices of the running InputPlumber, with their
/// properties.
async fn list_devices(connection: &Connection) -> zbus::Result<Vec<(OwnedObjectPath, Properties)>> {
    let reply = connection
        .call_method(
            Some(BUS_NAME),
            MANAGER_PATH,
            Some(OBJECT_MANAGER),
            "GetManagedObjects",
            &(),
        )
        .await?;
    Ok(composite_devices(
        reply
            .body()
            .deserialize::<HashMap<OwnedObjectPath, HashMap<String, Properties>>>()?,
    ))
}

struct Bridge {
    executor: Rc<LocalExecutor<'static>>,
    focus: ControllerFocus,
    focus_changes: async_channel::Receiver<ControllerFocus>,
    events: channel::Sender<ControllerEvent>,
    devices: HashMap<OwnedObjectPath, Device>,
    next_device_id: u64,
    /// D-Bus targets that emitted an event while belonging to no known
    /// device, and for which the devices' targets were read again. A target
    /// leaves the set once a device is known to own it, or the device that
    /// owned it goes away.
    probed_targets: HashSet<OwnedObjectPath>,
    decoder: Decoder,
    /// Unique bus name of the running InputPlumber, if any.
    owner: Option<String>,
    reassert_at: Option<Instant>,
}

/// What woke the bridge up.
enum Wake {
    Focus(Option<ControllerFocus>),
    Owner(Option<Option<String>>),
    Objects(Option<zbus::Result<Message>>),
    Properties(Option<zbus::Result<Message>>),
    Input(Option<zbus::Result<Message>>),
    Done(Result<Completion, async_channel::RecvError>),
    Reassert,
}

/// A match rule for the signals of InputPlumber's `interface`.
fn signal_rule(interface: &'static str) -> zbus::Result<zbus::match_rule::Builder<'static>> {
    MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(BUS_NAME)?
        .interface(interface)
}

impl Bridge {
    async fn serve(&mut self, connection: &Connection) -> anyhow::Result<Exit> {
        let (done, completions) = async_channel::unbounded();
        let calls = Calls {
            executor: self.executor.clone(),
            connection: connection.clone(),
            done,
        };
        let dbus = DBusProxy::new(connection).await?;
        let mut owners = dbus
            .receive_name_owner_changed_with_args(&[(0, BUS_NAME)])
            .await?
            .map(|signal| {
                signal
                    .args()
                    .ok()
                    .and_then(|args| args.new_owner().as_ref().map(|name| name.to_string()))
            });
        let objects_rule = signal_rule(OBJECT_MANAGER)?.path(MANAGER_PATH)?.build();
        let mut objects = MessageStream::for_match_rule(objects_rule, connection, None).await?;
        let properties_rule = signal_rule(PROPERTIES)?
            .member("PropertiesChanged")?
            .path_namespace(MANAGER_PATH)?
            .arg(0, COMPOSITE_DEVICE)?
            .build();
        let mut properties =
            MessageStream::for_match_rule(properties_rule, connection, None).await?;
        let input_rule = signal_rule(DBUS_DEVICE)?.member("InputEvent")?.build();
        let mut inputs = MessageStream::for_match_rule(input_rule, connection, None).await?;

        match dbus.get_name_owner(BusName::try_from(BUS_NAME)?).await {
            Ok(owner) => self.attach(connection, &calls, owner.to_string()).await,
            Err(_) => tracing::info!("InputPlumber is not running; controllers wait for it"),
        }

        loop {
            let reassert_at = self.reassert_at;
            let reassert = async move {
                match reassert_at {
                    Some(at) => {
                        async_io::Timer::at(at).await;
                    }
                    None => std::future::pending::<()>().await,
                }
                Wake::Reassert
            };
            let wake = async { Wake::Focus(self.focus_changes.recv().await.ok()) }
                .or(async { Wake::Done(completions.recv().await) })
                .or(async { Wake::Input(inputs.next().await) })
                .or(async { Wake::Owner(owners.next().await) })
                .or(async { Wake::Objects(objects.next().await) })
                .or(async { Wake::Properties(properties.next().await) })
                .or(reassert)
                .await;
            match wake {
                Wake::Focus(None) => return Ok(Exit::Stopped),
                Wake::Focus(Some(focus)) => self.focus_changed(&calls, focus),
                Wake::Owner(None)
                | Wake::Objects(None)
                | Wake::Properties(None)
                | Wake::Input(None) => {
                    return Ok(Exit::Disconnected);
                }
                Wake::Owner(Some(Some(owner))) => {
                    tracing::info!("InputPlumber appeared");
                    self.forget_all();
                    self.attach(connection, &calls, owner).await;
                }
                Wake::Owner(Some(None)) => {
                    tracing::warn!("InputPlumber went away; controllers wait for it");
                    self.forget_all();
                    self.owner = None;
                }
                Wake::Objects(Some(Ok(message))) => self.object_signal(&calls, &message),
                Wake::Properties(Some(Ok(message))) => self.properties_signal(&calls, &message),
                Wake::Input(Some(Ok(message))) => self.input_signal(&calls, &message),
                Wake::Objects(Some(Err(error)))
                | Wake::Properties(Some(Err(error)))
                | Wake::Input(Some(Err(error))) => {
                    tracing::debug!(%error, "unreadable InputPlumber signal");
                }
                Wake::Done(Ok(completion)) => self.completed(&calls, completion),
                Wake::Done(Err(_)) => {
                    return Err(anyhow!("the channel of call results closed"));
                }
                Wake::Reassert => {
                    self.reassert_at = None;
                    self.apply_modes(&calls);
                }
            }
        }
    }

    /// Waits before the next attempt to reach the bus, following focus
    /// changes meanwhile. Returns false when the main loop stopped the
    /// bridge.
    async fn wait_retry(&mut self) -> bool {
        let deadline = Instant::now() + BUS_RETRY_DELAY;
        loop {
            let wake = async { Some(self.focus_changes.recv().await.ok()) }
                .or(async {
                    async_io::Timer::at(deadline).await;
                    None
                })
                .await;
            match wake {
                Some(Some(focus)) => self.focus = focus,
                Some(None) => return false,
                None => return true,
            }
        }
    }

    /// Applies the newest of the queued focus changes.
    fn focus_changed(&mut self, calls: &Calls, focus: ControllerFocus) {
        let mut focus = focus;
        while let Ok(newer) = self.focus_changes.try_recv() {
            focus = newer;
        }
        self.focus = focus;
        self.reassert_at = None;
        self.apply_modes(calls);
    }

    /// Writes to every device the mode the focus requires. Entering pass
    /// mode forgets every input but Guide and Quick, which InputPlumber
    /// stops reporting, with releases: the main loop drops the releases of
    /// presses it did not forward. The other modes report every input the
    /// decoder follows, so its state stays correct.
    fn apply_modes(&mut self, calls: &Calls) {
        let mode = mode_for(self.focus);
        for (path, device) in &mut self.devices {
            request_mode(calls, path, device, mode);
        }
        if mode == MODE_PASS {
            for input in self.decoder.forget_all_but_pass_mode_inputs(monotonic_ms()) {
                self.send(input, None);
            }
        }
    }

    /// Takes the devices of a newly found InputPlumber.
    async fn attach(&mut self, connection: &Connection, calls: &Calls, owner: String) {
        self.owner = Some(owner);
        match list_devices(connection).await {
            Ok(devices) => {
                for (path, properties) in devices {
                    self.add_device(calls, path, &properties);
                }
            }
            Err(error) => tracing::error!(%error, "cannot list InputPlumber devices"),
        }
    }

    fn completed(&mut self, calls: &Calls, completion: Completion) {
        match completion {
            Completion::ModeWritten {
                path,
                device: id,
                mode,
                result,
            } => {
                let Some(device) = self.devices.get_mut(&path).filter(|d| d.id == id) else {
                    return;
                };
                device.writing = false;
                match result {
                    Ok(()) => device.write_failed = false,
                    Err(error) => {
                        if !device.write_failed {
                            tracing::error!(
                                device = path.as_str(),
                                mode,
                                %error,
                                "cannot set the intercept mode"
                            );
                        }
                        device.write_failed = true;
                    }
                }
                if let Some(mode) = device.queued_mode.take() {
                    request_mode(calls, &path, device, mode);
                }
            }
            Completion::TargetsRead {
                path,
                device: id,
                generation,
                targets,
            } => {
                let Some(device) = self
                    .devices
                    .get_mut(&path)
                    .filter(|d| d.id == id && d.targets_generation == generation)
                else {
                    return;
                };
                match targets {
                    Ok(targets) => set_targets(&mut self.probed_targets, device, targets),
                    Err(error) => {
                        tracing::debug!(device = path.as_str(), %error, "cannot read DbusDevices");
                    }
                }
            }
            Completion::SourcesRead {
                path,
                device: id,
                generation,
                sources,
            } => {
                let Some(device) = self
                    .devices
                    .get_mut(&path)
                    .filter(|d| d.id == id && d.sources_generation == generation)
                else {
                    return;
                };
                match sources {
                    Ok(sources) => set_sources(&path, device, &sources),
                    Err(error) => {
                        tracing::debug!(
                            device = path.as_str(),
                            %error,
                            "cannot read SourceDevicePaths"
                        );
                    }
                }
            }
        }
    }

    fn object_signal(&mut self, calls: &Calls, message: &Message) {
        if !self.is_from_owner(message) {
            return;
        }
        let header = message.header();
        match header.member().map(|m| m.as_str()) {
            Some("InterfacesAdded") => {
                let Ok((path, interfaces)) = message
                    .body()
                    .deserialize::<(OwnedObjectPath, HashMap<String, Properties>)>()
                else {
                    return;
                };
                if let Some(properties) = interfaces.get(COMPOSITE_DEVICE) {
                    self.add_device(calls, path, properties);
                }
            }
            Some("InterfacesRemoved") => {
                let Ok((path, interfaces)) = message
                    .body()
                    .deserialize::<(OwnedObjectPath, Vec<String>)>()
                else {
                    return;
                };
                if interfaces.iter().any(|i| i == COMPOSITE_DEVICE) {
                    self.remove_device(&path);
                }
            }
            _ => {}
        }
    }

    /// Follows changes of a device's D-Bus targets and source devices,
    /// which InputPlumber may attach after announcing the device.
    fn properties_signal(&mut self, calls: &Calls, message: &Message) {
        if !self.is_from_owner(message) {
            return;
        }
        let header = message.header();
        let Some(path) = header.path().map(|p| OwnedObjectPath::from(p.to_owned())) else {
            return;
        };
        let Some(device) = self.devices.get_mut(&path) else {
            return;
        };
        let Ok((interface, changed, invalidated)) =
            message
                .body()
                .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
        else {
            return;
        };
        if interface != COMPOSITE_DEVICE {
            return;
        }
        if let Some(targets) = changed.get(DBUS_DEVICES) {
            set_targets(&mut self.probed_targets, device, object_paths(targets));
        } else if invalidated.iter().any(|name| name == DBUS_DEVICES) {
            calls.read_targets(&path, device);
        }
        if let Some(sources) = changed.get(SOURCE_DEVICE_PATHS) {
            set_sources(&path, device, &strings(sources));
        } else if invalidated.iter().any(|name| name == SOURCE_DEVICE_PATHS) {
            calls.read_sources(&path, device);
        }
    }

    fn input_signal(&mut self, calls: &Calls, message: &Message) {
        if !self.is_from_owner(message) {
            return;
        }
        let time_ms = monotonic_ms();
        let header = message.header();
        let Some(target) = header.path().map(|p| OwnedObjectPath::from(p.to_owned())) else {
            return;
        };
        let Ok((event, value)) = message.body().deserialize::<(String, f64)>() else {
            return;
        };
        if !self.is_known_target(&target) && self.probed_targets.insert(target.clone()) {
            for (path, device) in &mut self.devices {
                calls.read_targets(path, device);
            }
        }
        if (event == GUIDE_EVENT || event == QUICK_EVENT) && mode_for(self.focus) == MODE_PASS {
            self.reassert_at = Some(Instant::now() + REASSERT_DELAY);
        }
        let labels = self
            .devices
            .values()
            .find(|device| device.targets.contains(&target))
            .map(|device| device.labels);
        for input in self.decoder.decode(target.as_str(), &event, value, time_ms) {
            self.send(input, labels);
        }
    }

    fn add_device(
        &mut self,
        calls: &Calls,
        path: OwnedObjectPath,
        properties: &HashMap<String, OwnedValue>,
    ) {
        let mode = mode_for(self.focus);
        let targets = properties
            .get(DBUS_DEVICES)
            .map(object_paths)
            .unwrap_or_default();
        let sources = properties
            .get(SOURCE_DEVICE_PATHS)
            .map(strings)
            .unwrap_or_default();
        if let Some(device) = self.devices.get_mut(&path) {
            // Announced again without its removal having been seen: it may
            // be a new device at the same path, in InputPlumber's default
            // mode.
            set_targets(&mut self.probed_targets, device, targets);
            set_sources(&path, device, &sources);
            request_mode(calls, &path, device, mode);
            return;
        }
        tracing::info!(device = path.as_str(), "controller connected");
        let mut device = Device {
            id: self.next_device_id,
            targets: Vec::new(),
            targets_generation: 0,
            writing: false,
            queued_mode: None,
            write_failed: false,
            labels: ButtonLabels::Position,
            sources_generation: 0,
        };
        self.next_device_id += 1;
        set_targets(&mut self.probed_targets, &mut device, targets);
        set_sources(&path, &mut device, &sources);
        request_mode(calls, &path, &mut device, mode);
        self.devices.insert(path, device);
    }

    /// Drops a device, and releases everything held pressed by a target
    /// that no remaining device owns: its own, and those of devices whose
    /// targets were never learnt.
    fn remove_device(&mut self, path: &OwnedObjectPath) {
        let Some(device) = self.devices.remove(path) else {
            return;
        };
        tracing::info!(device = path.as_str(), "controller disconnected");
        for target in &device.targets {
            self.probed_targets.remove(target);
        }
        let devices = &self.devices;
        let released = self.decoder.forget_where(
            |target| {
                !devices
                    .values()
                    .any(|device| device.targets.iter().any(|t| t.as_str() == target))
            },
            monotonic_ms(),
        );
        for input in released {
            self.send(input, None);
        }
    }

    /// Drops every device and releases everything held pressed, by any
    /// target, known or not.
    fn forget_all(&mut self) {
        self.devices.clear();
        self.probed_targets.clear();
        self.reassert_at = None;
        for input in self.decoder.forget_all(monotonic_ms()) {
            self.send(input, None);
        }
    }

    fn is_known_target(&self, target: &OwnedObjectPath) -> bool {
        self.devices
            .values()
            .any(|device| device.targets.contains(target))
    }

    fn is_from_owner(&self, message: &Message) -> bool {
        let header = message.header();
        match (&self.owner, header.sender()) {
            (Some(owner), Some(sender)) => sender.as_str() == owner,
            _ => false,
        }
    }

    /// Sends an input to the main loop, with the labels of the device it
    /// comes from; none for the releases the bridge makes up.
    fn send(&self, input: ShellInput, labels: Option<ButtonLabels>) {
        if self.events.send(ControllerEvent { input, labels }).is_err() {
            tracing::debug!("main loop gone; controller event dropped");
        }
    }
}

/// Sets the D-Bus targets of a device, which makes reads made before stale;
/// the targets no longer count as probed.
fn set_targets(
    probed_targets: &mut HashSet<OwnedObjectPath>,
    device: &mut Device,
    targets: Vec<OwnedObjectPath>,
) {
    device.targets_generation += 1;
    for target in &targets {
        probed_targets.remove(target);
    }
    device.targets = targets;
}

/// Sets the source device paths of a device, which makes reads made before
/// stale, and looks up its labels.
fn set_sources(path: &OwnedObjectPath, device: &mut Device, sources: &[String]) {
    device.sources_generation += 1;
    let labels = labels::lookup(sources);
    if labels != device.labels {
        tracing::info!(device = path.as_str(), ?labels, "controller labels");
        device.labels = labels;
    }
}

/// Writes `mode` to a device, or queues it behind the write in flight so
/// that writes to one device reach InputPlumber in order.
fn request_mode(calls: &Calls, path: &OwnedObjectPath, device: &mut Device, mode: u32) {
    if device.writing {
        device.queued_mode = Some(mode);
    } else {
        device.writing = true;
        calls.write_mode(path, device.id, mode);
    }
}

/// The composite devices among an object manager's objects, with their
/// properties.
fn composite_devices(
    objects: HashMap<OwnedObjectPath, HashMap<String, Properties>>,
) -> Vec<(OwnedObjectPath, Properties)> {
    objects
        .into_iter()
        .filter_map(|(path, mut interfaces)| {
            interfaces
                .remove(COMPOSITE_DEVICE)
                .map(|properties| (path, properties))
        })
        .collect()
}

/// Reads an `as` or `ao` value as object paths, skipping invalid entries.
fn object_paths(value: &OwnedValue) -> Vec<OwnedObjectPath> {
    let Value::Array(array) = &**value else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|item| match item {
            Value::Str(path) => OwnedObjectPath::try_from(path.as_str()).ok(),
            Value::ObjectPath(path) => Some(OwnedObjectPath::from(path.to_owned())),
            _ => None,
        })
        .collect()
}

/// Reads an `as` value, skipping entries that are not strings.
fn strings(value: &OwnedValue) -> Vec<String> {
    let Value::Array(array) = &**value else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|item| match item {
            Value::Str(string) => Some(string.as_str().to_owned()),
            _ => None,
        })
        .collect()
}
