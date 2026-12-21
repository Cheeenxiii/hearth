//! Bridge to InputPlumber on the system bus (ADR 0011, 0020).
//!
//! The bridge writes each composite device's `InterceptMode` from the
//! controller focus and the raw input stream, and turns the `InputEvent`
//! signals of its D-Bus targets into [`ControllerEvent`]s on the main loop,
//! each with the button labels of its device. It follows the manager's
//! `GamepadOrder` to tell the main loop which devices are controllers, with
//! their name, connection and driver device from udev, and writes that
//! property when the main loop asks for a player order. For the raw input of
//! one controller it creates a debug target, attaches it to the device and
//! decodes its reports. The D-Bus work runs on one thread that owns every
//! piece of bus state, so the main loop never waits on the bus: it posts
//! commands and receives events. The udev lookups run on that thread too,
//! from the device's `SourceDevicePaths`, when the device appears and when
//! its sources change (ADR 0012).
//!
//! Signals are handled in one loop. The device listing that follows
//! InputPlumber's appearance is awaited in that loop, as no device exists
//! before it; other method calls (mode and order writes, target calls) run
//! as separate tasks on the thread's executor and report back to the loop,
//! so a slow or unanswered call never delays an input event. Every call has
//! a timeout. Writes to one device's mode, and writes of the order, are
//! serialised, keeping only the newest pending value; writes to different
//! devices run concurrently.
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
use crate::input::controllers::ControllerInfo;
use crate::input::raw::{RawDecoder, RawEvent};
use crate::input::sources::{self, Facts};
use crate::input::{ControllerEvent, ControllerFocus, InputSource, ShellInput, monotonic_ms};

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const MANAGER_PATH: &str = "/org/shadowblip/InputPlumber";
const MANAGER_OBJECT: &str = "/org/shadowblip/InputPlumber/Manager";
const MANAGER_INTERFACE: &str = "org.shadowblip.InputManager";
const COMPOSITE_DEVICE: &str = "org.shadowblip.Input.CompositeDevice";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const DEBUG_DEVICE: &str = "org.shadowblip.Input.Debug";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS_DEVICES: &str = "DbusDevices";
const SOURCE_DEVICE_PATHS: &str = "SourceDevicePaths";
const GAMEPAD_ORDER: &str = "GamepadOrder";
const NAME: &str = "Name";
const CAPABILITY_REPORT: &str = "InputCapabilityReport";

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

/// The mode of a device: the controller under test keeps its gamepad
/// events from the shell whatever the focus is (ADR 0020).
fn mode_for(focus: ControllerFocus, is_tested: bool) -> u32 {
    if is_tested || focus == ControllerFocus::Game {
        MODE_PASS
    } else {
        MODE_GAMEPAD_ONLY
    }
}

/// What the main loop asks of the bridge.
#[derive(Debug)]
enum Command {
    /// Change who receives controller input.
    Focus(ControllerFocus),
    /// Have InputPlumber create the virtual gamepads of these composite
    /// devices in this order.
    SetOrder(Vec<String>),
    /// Stream the raw input of this composite device.
    StartInput(String),
    StopInput,
}

/// What the bridge tells the main loop.
#[derive(Debug)]
pub enum Event {
    /// Composite devices that are controllers no more, and those that
    /// became controllers, in the order InputPlumber lists them.
    Controllers {
        removed: Vec<String>,
        added: Vec<ControllerInfo>,
    },
    /// An input of a controller or of a system key.
    Input(ControllerEvent),
    /// A change in the raw input of the controller under test.
    Raw {
        device: String,
        event: RawEvent,
        time_ms: u32,
    },
    /// The stream of this device's raw input could not be started, or
    /// broke.
    InputFailed { device: String },
}

/// Handle to the bridge thread. Dropping it stops the thread.
#[derive(Debug)]
pub struct InputPlumber {
    commands: async_channel::Sender<Command>,
}

impl InputPlumber {
    /// Starts the bridge. `on_event` runs on the main loop for every
    /// event.
    pub fn start<D: 'static>(
        loop_handle: &LoopHandle<'static, D>,
        focus: ControllerFocus,
        mut on_event: impl FnMut(Event, &mut D) + 'static,
    ) -> anyhow::Result<InputPlumber> {
        let (events, received): (channel::Sender<Event>, Channel<Event>) = channel::channel();
        loop_handle
            .insert_source(received, move |event, _, data| match event {
                channel::Event::Msg(event) => on_event(event, data),
                channel::Event::Closed => {
                    tracing::error!("the InputPlumber bridge stopped; controllers are unavailable");
                }
            })
            .map_err(|e| e.error)?;
        let (commands, received_commands) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("inputplumber".into())
            .spawn(move || {
                let executor = Rc::new(LocalExecutor::new());
                async_io::block_on(executor.run(run(
                    executor.clone(),
                    focus,
                    received_commands,
                    events,
                )))
            })
            .context("cannot start the InputPlumber thread")?;
        Ok(InputPlumber { commands })
    }

    /// Changes who receives controller input; every device is switched to
    /// the matching intercept mode.
    pub fn set_focus(&mut self, focus: ControllerFocus) {
        self.send(Command::Focus(focus));
    }

    /// Has InputPlumber create the virtual gamepads of the composite
    /// devices at `paths` in this order.
    pub fn set_order(&mut self, paths: Vec<String>) {
        self.send(Command::SetOrder(paths));
    }

    /// Starts the stream of the raw input of the composite device at
    /// `path`, whose events then no longer reach the shell as actions. The
    /// bridge answers with [`Event::Raw`], or [`Event::InputFailed`].
    pub fn start_input(&mut self, path: String) {
        self.send(Command::StartInput(path));
    }

    /// Ends the stream of raw input; the device's events reach the shell
    /// again as the focus requires.
    pub fn stop_input(&mut self) {
        self.send(Command::StopInput);
    }

    fn send(&self, command: Command) {
        if let Err(error) = self.commands.try_send(command) {
            tracing::error!(
                command = ?error.into_inner(),
                "the InputPlumber bridge stopped; command dropped"
            );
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
    commands: async_channel::Receiver<Command>,
    events: channel::Sender<Event>,
) {
    let mut bridge = Bridge {
        executor,
        focus,
        commands,
        events,
        devices: HashMap::new(),
        next_device_id: 0,
        probed_targets: HashSet::new(),
        decoder: Decoder::default(),
        gamepad_order: Vec::new(),
        announced: Vec::new(),
        order_generation: 0,
        order_writing: false,
        queued_order: None,
        stream: None,
        next_stream_id: 0,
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
    /// The name InputPlumber gives it.
    name: Option<String>,
    /// What udev tells of it, from its source devices.
    facts: Facts,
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
    OrderWritten {
        result: zbus::Result<()>,
    },
    OrderRead {
        generation: u64,
        order: zbus::Result<Vec<String>>,
    },
    DebugStarted {
        stream: u64,
        result: zbus::Result<DebugTarget>,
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

    /// Sets the manager's `GamepadOrder`.
    fn write_order(&self, order: Vec<String>) {
        let connection = self.connection.clone();
        self.spawn(async move {
            let result = connection
                .call_method(
                    Some(BUS_NAME),
                    MANAGER_OBJECT,
                    Some(PROPERTIES),
                    "Set",
                    &(MANAGER_INTERFACE, GAMEPAD_ORDER, Value::from(order)),
                )
                .await
                .map(drop);
            Completion::OrderWritten { result }
        });
    }

    /// Reads the manager's `GamepadOrder` again.
    fn read_order(&self, generation: u64) {
        let connection = self.connection.clone();
        self.spawn(async move {
            let order = get_property(
                &connection,
                MANAGER_OBJECT,
                MANAGER_INTERFACE,
                GAMEPAD_ORDER,
            )
            .await
            .map(|value| strings(&value));
            Completion::OrderRead { generation, order }
        });
    }

    /// Creates a debug target and attaches it to the composite device at
    /// `path`, for the stream numbered `stream`.
    fn start_debug_target(&self, stream: u64, path: &OwnedObjectPath) {
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let result = create_debug_target(&connection, &path).await;
            Completion::DebugStarted { stream, result }
        });
    }

    /// Stops a target, which no result of interest follows.
    fn stop_target(&self, target: &str) {
        let connection = self.connection.clone();
        let target = target.to_owned();
        self.executor
            .spawn(async move {
                if let Err(error) = stop_target(&connection, &target).await {
                    tracing::warn!(target, %error, "cannot stop a debug target");
                }
            })
            .detach();
    }

    /// Reads the D-Bus targets of a device again.
    fn read_targets(&self, path: &OwnedObjectPath, device: &mut Device) {
        device.targets_generation += 1;
        let id = device.id;
        let generation = device.targets_generation;
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let targets = get_property(&connection, path.as_str(), COMPOSITE_DEVICE, DBUS_DEVICES)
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
            let sources = get_property(
                &connection,
                path.as_str(),
                COMPOSITE_DEVICE,
                SOURCE_DEVICE_PATHS,
            )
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

/// Reads a property of an InputPlumber object.
async fn get_property(
    connection: &Connection,
    path: &str,
    interface: &str,
    name: &str,
) -> zbus::Result<OwnedValue> {
    let reply = connection
        .call_method(
            Some(BUS_NAME),
            path,
            Some(PROPERTIES),
            "Get",
            &(interface, name),
        )
        .await?;
    reply.body().deserialize::<OwnedValue>()
}

/// A debug target attached to a composite device.
#[derive(Debug)]
struct DebugTarget {
    path: String,
    /// Its `InputCapabilityReport`, which says how to read its reports.
    capabilities: Vec<u8>,
}

/// Creates a debug target and attaches it to the composite device at
/// `device`; a target that cannot be attached is stopped.
async fn create_debug_target(
    connection: &Connection,
    device: &OwnedObjectPath,
) -> zbus::Result<DebugTarget> {
    let manager = manager_proxy(connection).await?;
    let path: String = manager.call("CreateTargetDevice", &("debug",)).await?;
    let attached = async {
        manager
            .call::<_, _, ()>("AttachTargetDevice", &(path.as_str(), device.as_str()))
            .await?;
        let report = get_property(connection, &path, DEBUG_DEVICE, CAPABILITY_REPORT).await?;
        Vec::<u8>::try_from(report).map_err(zbus::Error::from)
    }
    .await;
    match attached {
        Ok(capabilities) => Ok(DebugTarget { path, capabilities }),
        Err(error) => {
            if let Err(stop_error) = stop_target(connection, &path).await {
                tracing::warn!(target = path, %stop_error, "cannot stop a debug target");
            }
            Err(error)
        }
    }
}

async fn stop_target(connection: &Connection, target: &str) -> zbus::Result<()> {
    manager_proxy(connection)
        .await?
        .call("StopTargetDevice", &(target,))
        .await
}

async fn manager_proxy(connection: &Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::Proxy::new(connection, BUS_NAME, MANAGER_OBJECT, MANAGER_INTERFACE).await
}

/// What InputPlumber's object manager lists that the bridge uses.
struct Objects {
    devices: Vec<(OwnedObjectPath, Properties)>,
    debug_targets: Vec<OwnedObjectPath>,
}

async fn list_objects(connection: &Connection) -> zbus::Result<Objects> {
    let reply = connection
        .call_method(
            Some(BUS_NAME),
            MANAGER_PATH,
            Some(OBJECT_MANAGER),
            "GetManagedObjects",
            &(),
        )
        .await?;
    let objects = reply
        .body()
        .deserialize::<HashMap<OwnedObjectPath, HashMap<String, Properties>>>()?;
    let debug_targets = objects
        .iter()
        .filter(|(_, interfaces)| interfaces.contains_key(DEBUG_DEVICE))
        .map(|(path, _)| path.clone())
        .collect();
    Ok(Objects {
        devices: composite_devices(objects),
        debug_targets,
    })
}

/// The raw input stream of one device.
struct Stream {
    /// Tells it from an earlier one, so that the result of a call made for
    /// the earlier one is not applied to it.
    id: u64,
    device: OwnedObjectPath,
    /// Whether the debug target was asked for. A write of the order replaces
    /// the debug target, so it is asked for only when no write is in flight.
    target_requested: bool,
    /// Present once the debug target is attached and its capabilities are
    /// read.
    reader: Option<Reader>,
}

/// Reads the reports of a debug target.
struct Reader {
    target: String,
    decoder: RawDecoder,
}

struct Bridge {
    executor: Rc<LocalExecutor<'static>>,
    focus: ControllerFocus,
    commands: async_channel::Receiver<Command>,
    events: channel::Sender<Event>,
    devices: HashMap<OwnedObjectPath, Device>,
    next_device_id: u64,
    /// D-Bus targets that emitted an event while belonging to no known
    /// device, and for which the devices' targets were read again. A target
    /// leaves the set once a device is known to own it, or the device that
    /// owned it goes away.
    probed_targets: HashSet<OwnedObjectPath>,
    decoder: Decoder,
    /// The composite devices that have a gamepad target, as the manager's
    /// `GamepadOrder` lists them.
    gamepad_order: Vec<OwnedObjectPath>,
    /// Counts the reads and changes of `gamepad_order`, like
    /// `Device::targets_generation`.
    order_generation: u64,
    /// The devices the main loop was told are controllers.
    announced: Vec<OwnedObjectPath>,
    /// Whether a write of the order is in flight.
    order_writing: bool,
    /// The order to write once the write in flight ends.
    queued_order: Option<Vec<String>>,
    /// The raw input stream, if one was asked for.
    stream: Option<Stream>,
    next_stream_id: u64,
    /// Unique bus name of the running InputPlumber, if any.
    owner: Option<String>,
    reassert_at: Option<Instant>,
}

/// What woke the bridge up.
enum Wake {
    Command(Option<Command>),
    Owner(Option<Option<String>>),
    Objects(Option<zbus::Result<Message>>),
    Properties(Option<zbus::Result<Message>>),
    Input(Option<zbus::Result<Message>>),
    Reports(Option<zbus::Result<Message>>),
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
            .build();
        let mut properties =
            MessageStream::for_match_rule(properties_rule, connection, None).await?;
        let input_rule = signal_rule(DBUS_DEVICE)?.member("InputEvent")?.build();
        let mut inputs = MessageStream::for_match_rule(input_rule, connection, None).await?;
        let reports_rule = signal_rule(DEBUG_DEVICE)?.member("InputReport")?.build();
        let mut reports = MessageStream::for_match_rule(reports_rule, connection, None).await?;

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
            let wake = async { Wake::Command(self.commands.recv().await.ok()) }
                .or(async { Wake::Done(completions.recv().await) })
                .or(async { Wake::Input(inputs.next().await) })
                .or(async { Wake::Reports(reports.next().await) })
                .or(async { Wake::Owner(owners.next().await) })
                .or(async { Wake::Objects(objects.next().await) })
                .or(async { Wake::Properties(properties.next().await) })
                .or(reassert)
                .await;
            match wake {
                Wake::Command(None) => return Ok(Exit::Stopped),
                Wake::Command(Some(command)) => self.command(&calls, command),
                Wake::Owner(None)
                | Wake::Objects(None)
                | Wake::Properties(None)
                | Wake::Input(None)
                | Wake::Reports(None) => {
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
                Wake::Reports(Some(Ok(message))) => self.report_signal(&message),
                Wake::Objects(Some(Err(error)))
                | Wake::Properties(Some(Err(error)))
                | Wake::Input(Some(Err(error)))
                | Wake::Reports(Some(Err(error))) => {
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
            let wake = async { Some(self.commands.recv().await.ok()) }
                .or(async {
                    async_io::Timer::at(deadline).await;
                    None
                })
                .await;
            match wake {
                Some(Some(Command::Focus(focus))) => self.focus = focus,
                Some(Some(Command::StartInput(device))) => {
                    self.send(Event::InputFailed { device });
                }
                Some(Some(Command::SetOrder(_) | Command::StopInput)) => {}
                Some(None) => return false,
                None => return true,
            }
        }
    }

    fn command(&mut self, calls: &Calls, command: Command) {
        match command {
            Command::Focus(focus) => {
                self.focus = focus;
                self.reassert_at = None;
                self.apply_modes(calls);
            }
            Command::SetOrder(order) => self.request_order(calls, order),
            Command::StartInput(device) => self.start_input(calls, &device),
            Command::StopInput => {
                if self.end_stream(calls).is_some() {
                    self.apply_modes(calls);
                }
            }
        }
    }

    /// Writes to every device the mode its focus and test require. Entering
    /// pass mode forgets every input but Guide and Quick, which InputPlumber
    /// stops reporting, with releases: the main loop drops the releases of
    /// presses it did not forward. The other modes report every input the
    /// decoder follows, so its state stays correct.
    fn apply_modes(&mut self, calls: &Calls) {
        for (path, device) in &mut self.devices {
            let is_tested = self
                .stream
                .as_ref()
                .is_some_and(|stream| stream.device == *path);
            request_mode(calls, path, device, mode_for(self.focus, is_tested));
        }
        let (devices, stream, focus) = (&self.devices, self.stream.as_ref(), self.focus);
        let released = self.decoder.forget_all_but_pass_mode_inputs(
            |target| target_mode(devices, stream, focus, target) == MODE_PASS,
            monotonic_ms(),
        );
        for input in released {
            self.send_input(input, None);
        }
    }

    /// Starts the raw input stream of the device at `path`.
    fn start_input(&mut self, calls: &Calls, path: &str) {
        let Some(device) = self
            .devices
            .keys()
            .find(|key| key.as_str() == path)
            .cloned()
        else {
            self.send(Event::InputFailed {
                device: path.to_owned(),
            });
            return;
        };
        self.end_stream(calls);
        let id = self.next_stream_id;
        self.next_stream_id += 1;
        self.stream = Some(Stream {
            id,
            device,
            target_requested: false,
            reader: None,
        });
        self.request_target(calls);
        self.apply_modes(calls);
    }

    /// Asks for the debug target of the stream unless a write of the order
    /// is in flight; the end of that write asks again.
    fn request_target(&mut self, calls: &Calls) {
        if self.order_writing {
            return;
        }
        if let Some(stream) = self.stream.as_mut().filter(|s| !s.target_requested) {
            stream.target_requested = true;
            calls.start_debug_target(stream.id, &stream.device);
        }
    }

    /// Drops the raw input stream and stops its debug target, if one is
    /// attached; a target still being attached is stopped when it is.
    fn end_stream(&mut self, calls: &Calls) -> Option<Stream> {
        let stream = self.stream.take()?;
        if let Some(reader) = &stream.reader {
            calls.stop_target(&reader.target);
        }
        Some(stream)
    }

    /// The raw input stream broke: the main loop is told, and the device
    /// returns to the mode its focus requires.
    fn fail_stream(&mut self, calls: &Calls) {
        if let Some(stream) = self.end_stream(calls) {
            self.send(Event::InputFailed {
                device: stream.device.to_string(),
            });
            self.apply_modes(calls);
        }
    }

    /// Writes the order of the gamepads, or queues it behind the write in
    /// flight so that only the newest order waits.
    fn request_order(&mut self, calls: &Calls, order: Vec<String>) {
        if self.order_writing {
            self.queued_order = Some(order);
        } else {
            self.order_writing = true;
            calls.write_order(order);
        }
    }

    /// Takes the devices of a newly found InputPlumber, and stops the debug
    /// targets an earlier compositor left.
    async fn attach(&mut self, connection: &Connection, calls: &Calls, owner: String) {
        self.owner = Some(owner);
        match list_objects(connection).await {
            Ok(objects) => {
                for target in &objects.debug_targets {
                    calls.stop_target(target.as_str());
                }
                for (path, properties) in objects.devices {
                    self.add_device(calls, path, &properties);
                }
            }
            Err(error) => tracing::error!(%error, "cannot list InputPlumber devices"),
        }
        match get_property(connection, MANAGER_OBJECT, MANAGER_INTERFACE, GAMEPAD_ORDER).await {
            Ok(order) => self.set_gamepad_order(&strings(&order)),
            Err(error) => tracing::error!(%error, "cannot read the gamepad order"),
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
            Completion::OrderWritten { result } => {
                self.order_writing = false;
                if let Err(error) = result {
                    tracing::error!(%error, "cannot write the gamepad order");
                }
                if let Some(order) = self.queued_order.take() {
                    self.request_order(calls, order);
                }
                self.request_target(calls);
            }
            Completion::OrderRead { generation, order } => {
                if generation != self.order_generation {
                    return;
                }
                match order {
                    Ok(order) => self.set_gamepad_order(&order),
                    Err(error) => tracing::debug!(%error, "cannot read the gamepad order"),
                }
            }
            Completion::DebugStarted { stream, result } => {
                let current = self.stream.as_mut().filter(|current| current.id == stream);
                match (result, current) {
                    (Ok(target), Some(current)) => match RawDecoder::new(&target.capabilities) {
                        Ok(decoder) => {
                            current.reader = Some(Reader {
                                target: target.path,
                                decoder,
                            });
                        }
                        Err(error) => {
                            tracing::error!(%error, "cannot read the debug target's reports");
                            calls.stop_target(&target.path);
                            self.fail_stream(calls);
                        }
                    },
                    (Ok(target), None) => calls.stop_target(&target.path),
                    (Err(error), Some(_)) => {
                        tracing::error!(%error, "cannot start the debug target");
                        self.fail_stream(calls);
                    }
                    (Err(_), None) => {}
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
                    self.reconcile();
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
                    self.remove_device(calls, &path);
                    self.reconcile();
                }
            }
            _ => {}
        }
    }

    /// Follows changes of the manager's gamepad order and of a device's
    /// D-Bus targets and source devices, which InputPlumber may attach after
    /// announcing the device.
    fn properties_signal(&mut self, calls: &Calls, message: &Message) {
        if !self.is_from_owner(message) {
            return;
        }
        let header = message.header();
        let Some(path) = header.path().map(|p| OwnedObjectPath::from(p.to_owned())) else {
            return;
        };
        let Ok((interface, changed, invalidated)) =
            message
                .body()
                .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
        else {
            return;
        };
        match interface.as_str() {
            MANAGER_INTERFACE if path.as_str() == MANAGER_OBJECT => {
                if let Some(order) = changed.get(GAMEPAD_ORDER) {
                    self.set_gamepad_order(&strings(order));
                } else if invalidated.iter().any(|name| name == GAMEPAD_ORDER) {
                    self.order_generation += 1;
                    calls.read_order(self.order_generation);
                }
            }
            COMPOSITE_DEVICE => {
                let Some(device) = self.devices.get_mut(&path) else {
                    return;
                };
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
            _ => {}
        }
    }

    /// Turns a report of the debug target of the raw input stream into
    /// events.
    fn report_signal(&mut self, message: &Message) {
        if !self.is_from_owner(message) {
            return;
        }
        let header = message.header();
        let Some(path) = header.path() else {
            return;
        };
        let Some(stream) = &mut self.stream else {
            return;
        };
        let Some(reader) = stream
            .reader
            .as_mut()
            .filter(|reader| reader.target == path.as_str())
        else {
            return;
        };
        let Ok(report) = message.body().deserialize::<Vec<u8>>() else {
            return;
        };
        let time_ms = monotonic_ms();
        for event in reader.decoder.decode(&report) {
            let raw = Event::Raw {
                device: stream.device.to_string(),
                event,
                time_ms,
            };
            if self.events.send(raw).is_err() {
                tracing::debug!("main loop gone; raw event dropped");
            }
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
        let target_mode = target_mode(
            &self.devices,
            self.stream.as_ref(),
            self.focus,
            target.as_str(),
        );
        if (event == GUIDE_EVENT || event == QUICK_EVENT) && target_mode == MODE_PASS {
            self.reassert_at = Some(Instant::now() + REASSERT_DELAY);
        }
        let owner = self
            .devices
            .iter()
            .find(|(_, device)| device.targets.contains(&target));
        let source = owner.map(|(path, device)| InputSource {
            device: path.to_string(),
            labels: device.facts.labels,
        });
        for input in self.decoder.decode(target.as_str(), &event, value, time_ms) {
            self.send_input(input, source.clone());
        }
    }

    fn add_device(
        &mut self,
        calls: &Calls,
        path: OwnedObjectPath,
        properties: &HashMap<String, OwnedValue>,
    ) {
        let name = properties.get(NAME).and_then(string);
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
            request_mode(calls, &path, device, mode_for(self.focus, false));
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
            name,
            facts: Facts::default(),
            sources_generation: 0,
        };
        self.next_device_id += 1;
        set_targets(&mut self.probed_targets, &mut device, targets);
        set_sources(&path, &mut device, &sources);
        request_mode(calls, &path, &mut device, mode_for(self.focus, false));
        self.devices.insert(path, device);
    }

    /// Drops a device, and releases everything held pressed by a target
    /// that no remaining device owns: its own, and those of devices whose
    /// targets were never learnt.
    fn remove_device(&mut self, calls: &Calls, path: &OwnedObjectPath) {
        let Some(device) = self.devices.remove(path) else {
            return;
        };
        tracing::info!(device = path.as_str(), "controller disconnected");
        if self
            .stream
            .as_ref()
            .is_some_and(|stream| stream.device == *path)
        {
            self.end_stream(calls);
        }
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
            self.send_input(input, None);
        }
    }

    /// Drops every device, the raw input stream and the order waiting to be
    /// written, and releases everything held pressed, by any target, known
    /// or not.
    fn forget_all(&mut self) {
        self.devices.clear();
        self.gamepad_order.clear();
        self.probed_targets.clear();
        self.reassert_at = None;
        self.queued_order = None;
        self.stream = None;
        self.reconcile();
        for input in self.decoder.forget_all(monotonic_ms()) {
            self.send_input(input, None);
        }
    }

    /// Takes a new `GamepadOrder`, which makes reads made before stale.
    fn set_gamepad_order(&mut self, order: &[String]) {
        self.order_generation += 1;
        self.gamepad_order = order
            .iter()
            .filter_map(|path| OwnedObjectPath::try_from(path.as_str()).ok())
            .collect();
        self.reconcile();
    }

    /// Tells the main loop which devices became controllers and which
    /// stopped being one, since it was last told.
    fn reconcile(&mut self) {
        let (devices, order) = (&self.devices, &self.gamepad_order);
        let removed: Vec<String> = self
            .announced
            .iter()
            .filter(|path| !is_controller(devices, order, path))
            .map(OwnedObjectPath::to_string)
            .collect();
        let added: Vec<ControllerInfo> = order
            .iter()
            .filter(|path| is_controller(devices, order, path) && !self.announced.contains(path))
            .map(|path| controller_info(path, &devices[path]))
            .collect();
        if removed.is_empty() && added.is_empty() {
            return;
        }
        self.announced
            .retain(|path| is_controller(devices, order, path));
        self.announced.extend(
            added
                .iter()
                .filter_map(|info| OwnedObjectPath::try_from(info.path.as_str()).ok()),
        );
        self.send(Event::Controllers { removed, added });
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

    /// Sends an input to the main loop, with the controller it comes from;
    /// none for the releases the bridge makes up.
    fn send_input(&self, input: ShellInput, source: Option<InputSource>) {
        self.send(Event::Input(ControllerEvent { input, source }));
    }

    fn send(&self, event: Event) {
        if self.events.send(event).is_err() {
            tracing::debug!("main loop gone; event dropped");
        }
    }
}

/// The mode of the device that owns the D-Bus `target`, or of a device
/// that is not known yet.
fn target_mode(
    devices: &HashMap<OwnedObjectPath, Device>,
    stream: Option<&Stream>,
    focus: ControllerFocus,
    target: &str,
) -> u32 {
    let owner = devices
        .iter()
        .find(|(_, device)| device.targets.iter().any(|t| t.as_str() == target))
        .map(|(path, _)| path);
    let is_tested = owner.is_some_and(|path| stream.is_some_and(|stream| stream.device == *path));
    mode_for(focus, is_tested)
}

/// Whether a device is a controller: it is known and has a gamepad target.
fn is_controller(
    devices: &HashMap<OwnedObjectPath, Device>,
    gamepad_order: &[OwnedObjectPath],
    path: &OwnedObjectPath,
) -> bool {
    devices.contains_key(path) && gamepad_order.contains(path)
}

/// What the main loop is told of a new controller.
fn controller_info(path: &OwnedObjectPath, device: &Device) -> ControllerInfo {
    ControllerInfo {
        path: path.to_string(),
        name: device
            .facts
            .name
            .clone()
            .or_else(|| device.name.clone())
            .unwrap_or_default(),
        connection: device.facts.connection,
        syspath: device.facts.syspath.clone(),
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
/// stale, and looks up what udev tells of them.
fn set_sources(path: &OwnedObjectPath, device: &mut Device, sources: &[String]) {
    device.sources_generation += 1;
    let facts = sources::lookup(sources);
    if facts.labels != device.facts.labels {
        tracing::info!(device = path.as_str(), labels = ?facts.labels, "controller labels");
    }
    device.facts = facts;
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

/// Reads an `s` value.
fn string(value: &OwnedValue) -> Option<String> {
    match &**value {
        Value::Str(string) => Some(string.as_str().to_owned()),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_focus_decides_the_mode_of_a_controller_not_under_test() {
        assert_eq!(mode_for(ControllerFocus::Game, false), MODE_PASS);
        assert_eq!(mode_for(ControllerFocus::Shell, false), MODE_GAMEPAD_ONLY);
    }

    #[test]
    fn the_controller_under_test_is_in_pass_mode_whatever_the_focus() {
        assert_eq!(mode_for(ControllerFocus::Shell, true), MODE_PASS);
        assert_eq!(mode_for(ControllerFocus::Game, true), MODE_PASS);
    }
}
