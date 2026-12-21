//! Bridge to InputPlumber on the system bus (ADR 0011, 0021).
//!
//! The bridge writes each composite device's `InterceptMode` from the
//! controller focus and the raw input stream, and turns the `InputEvent`
//! signals of its D-Bus targets into [`ControllerEvent`]s on the main loop,
//! each with the button labels of its device. A composite device is a
//! controller once the manager's `GamepadOrder` lists it, which InputPlumber
//! does when the device's first gamepad target is attached, with its name,
//! connection and driver device from udev; the bridge writes `GamepadOrder`
//! when the main loop asks for a player order. For the raw input of one
//! controller it creates a debug target, attaches it to the device and
//! decodes its reports. The D-Bus work runs on one thread that owns every piece of bus
//! state, so the main loop never waits on the bus: it posts commands and
//! receives events. The udev lookups run on that thread too, from the
//! device's `SourceDevicePaths`, when the device appears and when its
//! sources change (ADR 0012).
//!
//! Signals are handled in one loop, from one match rule, so that they are
//! handled in the order InputPlumber sent them. The device listing that
//! follows InputPlumber's appearance is awaited in that loop, as no device
//! exists before it; other method calls (mode and order writes, target
//! calls) run as separate tasks on the thread's executor and report back to
//! the loop, so a slow or unanswered call never delays an input event.
//! Every call has a timeout. Writes to one device's mode are serialised,
//! keeping only the newest pending value; writes to different devices run
//! concurrently.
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
const GAMEPAD_TARGET: &str = "org.shadowblip.Input.Gamepad";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS_DEVICES: &str = "DbusDevices";
const SOURCE_DEVICE_PATHS: &str = "SourceDevicePaths";
const TARGET_DEVICES: &str = "TargetDevices";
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
/// events from the shell whatever the focus is (ADR 0021).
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
    /// Stream the raw input of this composite device, as stream `stream`.
    StartInput {
        device: String,
        stream: u64,
    },
    StopInput,
}

/// What the bridge tells the main loop.
#[derive(Debug)]
pub enum Event {
    /// Composite devices that are controllers no more, and those that
    /// became controllers, in the order the bridge found their devices.
    Controllers {
        removed: Vec<String>,
        added: Vec<ControllerInfo>,
    },
    /// An input of a controller or of a system key.
    Input(ControllerEvent),
    /// A change in the raw input of the controller under test.
    Raw {
        stream: u64,
        event: RawEvent,
        time_ms: u32,
    },
    /// The raw input stream could not be started, or broke.
    InputFailed { stream: u64 },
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

    /// Starts the stream `stream` of the raw input of the composite device
    /// at `path`, whose events then no longer reach the shell as actions.
    /// The bridge answers with [`Event::Raw`], or [`Event::InputFailed`],
    /// each with the number of the stream, which the caller does not reuse.
    pub fn start_input(&mut self, path: String, stream: u64) {
        self.send(Command::StartInput {
            device: path,
            stream,
        });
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
        gamepads: HashSet::new(),
        debug_targets: HashSet::new(),
        gamepad_order: Vec::new(),
        announced: Vec::new(),
        stream: None,
        stopping: HashSet::new(),
        queued_order: None,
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
    /// Whether `facts` come from a read of its source devices, so that
    /// what is announced of the device is not frozen before it.
    sources_read: bool,
    /// Whether the manager's `GamepadOrder` has listed it. A write of the
    /// gamepad order suspends the device and creates its targets again,
    /// while the manager keeps it in its own list, so the device stays a
    /// controller until it goes.
    controller: bool,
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
    /// A target was stopped, or could not be.
    TargetStopped {
        target: String,
        result: zbus::Result<()>,
    },
    DebugCreated {
        stream: u64,
        result: zbus::Result<String>,
    },
    DebugAttached {
        stream: u64,
        result: zbus::Result<()>,
    },
    /// A read of a debug target's `InputCapabilityReport`.
    CapabilitiesRead {
        stream: u64,
        target: String,
        report: zbus::Result<Vec<u8>>,
    },
    /// A read of the `TargetDevices` of the device under test, made because
    /// `candidate`, a debug target the stream does not use, started
    /// reporting.
    CandidateRead {
        stream: u64,
        candidate: String,
        targets: zbus::Result<Vec<OwnedObjectPath>>,
    },
    /// A read of the `TargetDevices` of the device under test, made because
    /// a gamepad target appeared while the stream had no debug target.
    ResumeRead {
        stream: u64,
        targets: zbus::Result<Vec<OwnedObjectPath>>,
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

    /// Sets the manager's `GamepadOrder`. The reply comes at once: the
    /// manager then suspends the listed devices and creates their targets
    /// again in that order, debug targets included.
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

    /// Creates a debug target for the stream numbered `stream`.
    fn create_debug_target(&self, stream: u64) {
        let connection = self.connection.clone();
        self.spawn(async move {
            let result = async {
                connection
                    .call_method(
                        Some(BUS_NAME),
                        MANAGER_OBJECT,
                        Some(MANAGER_INTERFACE),
                        "CreateTargetDevice",
                        &("debug",),
                    )
                    .await?
                    .body()
                    .deserialize::<String>()
            }
            .await;
            Completion::DebugCreated { stream, result }
        });
    }

    /// Attaches the debug target of the stream numbered `stream` to the
    /// composite device at `device`.
    fn attach_debug_target(&self, stream: u64, target: &str, device: &OwnedObjectPath) {
        let connection = self.connection.clone();
        let target = target.to_owned();
        let device = device.clone();
        self.spawn(async move {
            let result = connection
                .call_method(
                    Some(BUS_NAME),
                    MANAGER_OBJECT,
                    Some(MANAGER_INTERFACE),
                    "AttachTargetDevice",
                    &(target.as_str(), device.as_str()),
                )
                .await
                .map(drop);
            Completion::DebugAttached { stream, result }
        });
    }

    /// Reads the capability report of a debug target.
    fn read_capabilities(&self, stream: u64, target: &str) {
        let connection = self.connection.clone();
        let target = target.to_owned();
        self.spawn(async move {
            let report = get_property(&connection, &target, DEBUG_DEVICE, CAPABILITY_REPORT)
                .await
                .map(|value| bytes(&value));
            Completion::CapabilitiesRead {
                stream,
                target,
                report,
            }
        });
    }

    /// Reads the targets of the composite device at `device`, to tell
    /// whether the debug target `candidate` is attached to it.
    fn read_candidate(&self, stream: u64, candidate: &str, device: &OwnedObjectPath) {
        let connection = self.connection.clone();
        let candidate = candidate.to_owned();
        let device = device.clone();
        self.spawn(async move {
            let targets = get_property(
                &connection,
                device.as_str(),
                COMPOSITE_DEVICE,
                TARGET_DEVICES,
            )
            .await
            .map(|value| object_paths(&value));
            Completion::CandidateRead {
                stream,
                candidate,
                targets,
            }
        });
    }

    /// Stops a target.
    fn stop_target(&self, target: &str) {
        let connection = self.connection.clone();
        let target = target.to_owned();
        self.spawn(async move {
            let result = connection
                .call_method(
                    Some(BUS_NAME),
                    MANAGER_OBJECT,
                    Some(MANAGER_INTERFACE),
                    "StopTargetDevice",
                    &(target.as_str(),),
                )
                .await
                .map(drop);
            Completion::TargetStopped { target, result }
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

    /// Reads the targets of the device under test, to tell whether it has
    /// been given its targets again.
    fn read_resumed(&self, stream: u64, device: &OwnedObjectPath) {
        let connection = self.connection.clone();
        let device = device.clone();
        self.spawn(async move {
            let targets = get_property(
                &connection,
                device.as_str(),
                COMPOSITE_DEVICE,
                TARGET_DEVICES,
            )
            .await
            .map(|value| object_paths(&value));
            Completion::ResumeRead { stream, targets }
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

/// What InputPlumber's object manager lists that the bridge uses.
struct Objects {
    devices: Vec<(OwnedObjectPath, Properties)>,
    gamepads: Vec<OwnedObjectPath>,
    debug_targets: Vec<OwnedObjectPath>,
    /// The manager's `GamepadOrder`.
    gamepad_order: Vec<OwnedObjectPath>,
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
    let with_interface = |interface: &str| -> Vec<OwnedObjectPath> {
        objects
            .iter()
            .filter(|(_, interfaces)| interfaces.contains_key(interface))
            .map(|(path, _)| path.clone())
            .collect()
    };
    let gamepads = with_interface(GAMEPAD_TARGET);
    let debug_targets = with_interface(DEBUG_DEVICE);
    let gamepad_order = get_property(connection, MANAGER_OBJECT, MANAGER_INTERFACE, GAMEPAD_ORDER)
        .await
        .map(|value| device_paths(&value))?;
    Ok(Objects {
        devices: composite_devices(objects),
        gamepads,
        debug_targets,
        gamepad_order,
    })
}

/// The raw input stream of one device.
struct Stream {
    /// Chosen by the main loop, which tells the stream from an earlier one,
    /// so that the result of a call made for the earlier one is not applied
    /// to it.
    id: u64,
    device: OwnedObjectPath,
    target: StreamTarget,
}

/// Where the stream's debug target stands.
enum StreamTarget {
    /// Being created.
    Creating,
    /// Created, being attached or attached.
    Attached(Reader),
    /// Stopped by InputPlumber while the stream lived: writing the gamepad
    /// order suspends the device and creates its targets again by type, at
    /// new paths. The stream follows the debug target that is attached to
    /// the device next.
    Lost,
}

/// Reads the reports of a debug target.
struct Reader {
    path: String,
    /// Unknown until the target's `InputCapabilityReport` lists an input:
    /// InputPlumber fills it once the target is attached, and announces it.
    decoder: Option<RawDecoder>,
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
    /// The targets that implement `org.shadowblip.Input.Gamepad`, as the
    /// object manager lists them.
    gamepads: HashSet<OwnedObjectPath>,
    /// The debug targets that exist, as the object manager lists them.
    debug_targets: HashSet<OwnedObjectPath>,
    /// The composite devices the manager's `GamepadOrder` last listed: those
    /// that have, or have had, a gamepad target.
    gamepad_order: Vec<OwnedObjectPath>,
    /// The devices the main loop was told are controllers.
    announced: Vec<OwnedObjectPath>,
    /// The raw input stream, if one was asked for.
    stream: Option<Stream>,
    /// The targets whose stop was asked for and not answered yet.
    stopping: HashSet<String>,
    /// The gamepad order to write once no stop is pending, so that the
    /// manager does not suspend a device while a stop of its debug target
    /// is under way.
    queued_order: Option<Vec<String>>,
    /// Unique bus name of the running InputPlumber, if any.
    owner: Option<String>,
    reassert_at: Option<Instant>,
}

/// What woke the bridge up.
enum Wake {
    Command(Option<Command>),
    Owner(Option<Option<String>>),
    Signal(Option<zbus::Result<Message>>),
    Done(Result<Completion, async_channel::RecvError>),
    Reassert,
}

/// Waits until `at`, if there is a time to wait for.
async fn wait_until(at: Option<Instant>) {
    match at {
        Some(at) => {
            async_io::Timer::at(at).await;
        }
        None => std::future::pending::<()>().await,
    }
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
        let signals_rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(BUS_NAME)?
            .path_namespace(MANAGER_PATH)?
            .build();
        let mut signals = MessageStream::for_match_rule(signals_rule, connection, None).await?;

        match dbus.get_name_owner(BusName::try_from(BUS_NAME)?).await {
            Ok(owner) => self.attach(connection, &calls, owner.to_string()).await,
            Err(_) => tracing::info!("InputPlumber is not running; controllers wait for it"),
        }

        loop {
            let reassert_at = self.reassert_at;
            let wake = async { Wake::Command(self.commands.recv().await.ok()) }
                .or(async { Wake::Done(completions.recv().await) })
                .or(async { Wake::Signal(signals.next().await) })
                .or(async { Wake::Owner(owners.next().await) })
                .or(async {
                    wait_until(reassert_at).await;
                    Wake::Reassert
                })
                .await;
            match wake {
                Wake::Command(None) => return Ok(Exit::Stopped),
                Wake::Command(Some(command)) => self.command(&calls, command),
                Wake::Owner(None) | Wake::Signal(None) => return Ok(Exit::Disconnected),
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
                Wake::Signal(Some(Ok(message))) => self.signal(&calls, &message),
                Wake::Signal(Some(Err(error))) => {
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
                Some(Some(Command::StartInput { stream, .. })) => {
                    self.send(Event::InputFailed { stream });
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
            Command::SetOrder(order) => {
                self.queued_order = Some(order);
                self.write_queued_order(calls);
            }
            Command::StartInput { device, stream } => self.start_input(calls, &device, stream),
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

    /// Stops a target, and holds the writes of the gamepad order until the
    /// manager has answered: a write suspends every device, and a debug
    /// target stopped meanwhile is stopped twice or comes back.
    fn stop_target(&mut self, calls: &Calls, target: &str) {
        if self.stopping.insert(target.to_owned()) {
            calls.stop_target(target);
        }
    }

    /// Writes the queued gamepad order unless a stop is pending.
    fn write_queued_order(&mut self, calls: &Calls) {
        if self.stopping.is_empty()
            && let Some(order) = self.queued_order.take()
        {
            calls.write_order(order);
        }
    }

    /// Starts the raw input stream `id` of the device at `path`.
    fn start_input(&mut self, calls: &Calls, path: &str, id: u64) {
        let Some(device) = self
            .devices
            .keys()
            .find(|key| key.as_str() == path)
            .cloned()
        else {
            self.send(Event::InputFailed { stream: id });
            return;
        };
        self.end_stream(calls);
        self.stream = Some(Stream {
            id,
            device,
            target: StreamTarget::Creating,
        });
        calls.create_debug_target(id);
        self.apply_modes(calls);
    }

    /// Drops the raw input stream and stops its debug target, if it has
    /// one; a target still being created is stopped when it is.
    fn end_stream(&mut self, calls: &Calls) -> Option<Stream> {
        let stream = self.stream.take()?;
        if let StreamTarget::Attached(reader) = &stream.target {
            self.stop_target(calls, &reader.path);
        }
        Some(stream)
    }

    /// The raw input stream broke: the main loop is told, and the device
    /// returns to the mode its focus requires.
    fn fail_stream(&mut self, calls: &Calls) {
        if let Some(stream) = self.end_stream(calls) {
            self.send(Event::InputFailed { stream: stream.id });
            self.apply_modes(calls);
        }
    }

    /// Takes the devices of a newly found InputPlumber, and stops the debug
    /// targets an earlier compositor left.
    async fn attach(&mut self, connection: &Connection, calls: &Calls, owner: String) {
        self.owner = Some(owner);
        match list_objects(connection).await {
            Ok(mut objects) => {
                for target in &objects.debug_targets {
                    self.stop_target(calls, target.as_str());
                }
                self.debug_targets.extend(objects.debug_targets);
                self.gamepads.extend(objects.gamepads);
                self.gamepad_order = objects.gamepad_order;
                objects
                    .devices
                    .sort_by(|(a, _), (b, _)| creation_order(a, b));
                for (path, properties) in objects.devices {
                    self.add_device(calls, path, &properties);
                }
                self.reconcile();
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
            Completion::OrderWritten { result } => {
                if let Err(error) = result {
                    tracing::error!(%error, "cannot write the gamepad order");
                }
            }
            Completion::TargetStopped { target, result } => {
                if let Err(error) = result {
                    tracing::warn!(target, %error, "cannot stop a debug target");
                }
                self.stopping.remove(&target);
                self.write_queued_order(calls);
            }
            Completion::DebugCreated { stream, result } => {
                let current = self.stream.as_mut().filter(|current| current.id == stream);
                match (result, current) {
                    (Ok(target), Some(current)) => {
                        calls.attach_debug_target(stream, &target, &current.device);
                        current.target = StreamTarget::Attached(Reader {
                            path: target,
                            decoder: None,
                        });
                    }
                    (Ok(target), None) => self.stop_target(calls, &target),
                    (Err(error), Some(_)) => {
                        tracing::error!(%error, "cannot create a debug target");
                        self.fail_stream(calls);
                    }
                    (Err(_), None) => {}
                }
            }
            Completion::DebugAttached { stream, result } => {
                if let (Err(error), true) = (result, self.is_current_stream(stream)) {
                    tracing::error!(%error, "cannot attach the debug target");
                    self.fail_stream(calls);
                }
            }
            Completion::CapabilitiesRead {
                stream,
                target,
                report,
            } => {
                if !self.is_current_stream(stream) {
                    return;
                }
                match report {
                    Ok(report) => self.set_capabilities(calls, &target, &report),
                    Err(error) => {
                        tracing::debug!(target, %error, "cannot read the capability report");
                    }
                }
            }
            Completion::CandidateRead {
                stream,
                candidate,
                targets,
            } => self.candidate_read(calls, stream, candidate, targets),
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
            Completion::ResumeRead { stream, targets } => {
                self.resume_read(calls, stream, targets);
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
                        device.sources_read = true;
                    }
                }
                self.reconcile();
            }
        }
    }

    /// Whether `stream` is the raw input stream asked for last.
    fn is_current_stream(&self, stream: u64) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|current| current.id == stream)
    }

    /// Takes the signals of InputPlumber's objects, in the order they came.
    fn signal(&mut self, calls: &Calls, message: &Message) {
        if !self.is_from_owner(message) {
            return;
        }
        let header = message.header();
        let (Some(interface), Some(member)) = (header.interface(), header.member()) else {
            return;
        };
        match (interface.as_str(), member.as_str()) {
            (OBJECT_MANAGER, "InterfacesAdded") => self.interfaces_added(calls, message),
            (OBJECT_MANAGER, "InterfacesRemoved") => self.interfaces_removed(calls, message),
            (PROPERTIES, "PropertiesChanged") => self.properties_changed(calls, message),
            (DBUS_DEVICE, "InputEvent") => self.input_event(calls, message),
            (DEBUG_DEVICE, "InputReport") => self.input_report(message),
            _ => {}
        }
    }

    fn interfaces_added(&mut self, calls: &Calls, message: &Message) {
        let Ok((path, interfaces)) = message
            .body()
            .deserialize::<(OwnedObjectPath, HashMap<String, Properties>)>()
        else {
            return;
        };
        if interfaces.contains_key(GAMEPAD_TARGET) {
            self.gamepads.insert(path.clone());
            self.read_resumed(calls);
        }
        if interfaces.contains_key(DEBUG_DEVICE) {
            self.debug_targets.insert(path.clone());
        }
        if let Some(properties) = interfaces.get(COMPOSITE_DEVICE) {
            self.add_device(calls, path, properties);
        }
        self.reconcile();
    }

    fn interfaces_removed(&mut self, calls: &Calls, message: &Message) {
        let Ok((path, interfaces)) = message
            .body()
            .deserialize::<(OwnedObjectPath, Vec<String>)>()
        else {
            return;
        };
        let has = |interface: &str| interfaces.iter().any(|i| i == interface);
        if has(GAMEPAD_TARGET) {
            self.gamepads.remove(&path);
        }
        if has(DEBUG_DEVICE) {
            self.debug_targets.remove(&path);
        }
        if has(DEBUG_DEVICE)
            && let Some(stream) = &mut self.stream
            && matches!(&stream.target, StreamTarget::Attached(reader) if reader.path == path.as_str())
        {
            tracing::info!("the debug target of the raw input stream was stopped");
            stream.target = StreamTarget::Lost;
        }
        if has(COMPOSITE_DEVICE) {
            self.remove_device(calls, &path);
        }
        self.reconcile();
    }

    /// Follows changes of a device's targets and source devices, which
    /// InputPlumber may attach after announcing the device, of the
    /// manager's `GamepadOrder`, and of the capabilities of a debug target.
    fn properties_changed(&mut self, calls: &Calls, message: &Message) {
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
        let invalidates = |name: &str| invalidated.iter().any(|invalidated| invalidated == name);
        match interface.as_str() {
            COMPOSITE_DEVICE => {
                let Some(device) = self.devices.get_mut(&path) else {
                    return;
                };
                if let Some(targets) = changed.get(DBUS_DEVICES) {
                    set_targets(&mut self.probed_targets, device, object_paths(targets));
                } else if invalidates(DBUS_DEVICES) {
                    calls.read_targets(&path, device);
                }
                if let Some(sources) = changed.get(SOURCE_DEVICE_PATHS) {
                    set_sources(&path, device, &strings(sources));
                } else if invalidates(SOURCE_DEVICE_PATHS) {
                    calls.read_sources(&path, device);
                }
                self.reconcile();
            }
            MANAGER_INTERFACE if path.as_str() == MANAGER_OBJECT => {
                if let Some(order) = changed.get(GAMEPAD_ORDER) {
                    self.set_gamepad_order(device_paths(order));
                }
            }
            DEBUG_DEVICE => {
                if let Some(report) = changed.get(CAPABILITY_REPORT) {
                    self.capabilities_changed(calls, &path, Some(bytes(report)));
                } else if invalidates(CAPABILITY_REPORT) {
                    self.capabilities_changed(calls, &path, None);
                }
            }
            _ => {}
        }
    }

    /// A debug target's capability report changed, to `report` if known.
    /// A target the stream does not use that starts reporting is attached
    /// to some device: if it is the one under test, the stream follows it
    /// when it lost its own target, and stops it otherwise, so that no
    /// debug target is left behind.
    fn capabilities_changed(
        &mut self,
        calls: &Calls,
        path: &OwnedObjectPath,
        report: Option<Vec<u8>>,
    ) {
        let Some(stream) = &self.stream else {
            return;
        };
        let id = stream.id;
        let is_stream_target = match &stream.target {
            StreamTarget::Creating => return,
            StreamTarget::Attached(reader) => reader.path == path.as_str(),
            StreamTarget::Lost => false,
        };
        if !is_stream_target {
            calls.read_candidate(id, path.as_str(), &stream.device);
            return;
        }
        match report {
            Some(report) => self.set_capabilities(calls, path.as_str(), &report),
            None => calls.read_capabilities(id, path.as_str()),
        }
    }

    /// The `TargetDevices` of the device under test are known: the stream
    /// takes `candidate` if it is attached there and the stream lost its
    /// target, and stops it if the stream has another one.
    fn candidate_read(
        &mut self,
        calls: &Calls,
        stream: u64,
        candidate: String,
        targets: zbus::Result<Vec<OwnedObjectPath>>,
    ) {
        let Some(current) = self.stream.as_mut().filter(|current| current.id == stream) else {
            return;
        };
        match targets {
            Ok(targets) if targets.iter().any(|target| target.as_str() == candidate) => {
                match current.target {
                    StreamTarget::Lost => {
                        tracing::info!(
                            target = candidate.as_str(),
                            "the raw input stream follows a new debug target"
                        );
                        calls.read_capabilities(stream, &candidate);
                        current.target = StreamTarget::Attached(Reader {
                            path: candidate,
                            decoder: None,
                        });
                    }
                    StreamTarget::Attached(_) => calls.stop_target(&candidate),
                    StreamTarget::Creating => {}
                }
            }
            Ok(_) => {}
            Err(error) => {
                tracing::debug!(candidate = candidate.as_str(), %error, "cannot read TargetDevices");
            }
        }
    }

    /// Takes the capability report of the stream's debug target. The target
    /// is read once the report lists an input.
    fn set_capabilities(&mut self, calls: &Calls, target: &str, report: &[u8]) {
        let Some(Stream {
            target: StreamTarget::Attached(reader),
            ..
        }) = &mut self.stream
        else {
            return;
        };
        if reader.path != target {
            return;
        }
        match RawDecoder::new(report) {
            Ok(decoder) if decoder.is_empty() => reader.decoder = None,
            Ok(decoder) => reader.decoder = Some(decoder),
            Err(error) => {
                tracing::error!(%error, "cannot read the debug target's reports");
                self.fail_stream(calls);
            }
        }
    }

    /// Turns a report of the debug target of the raw input stream into
    /// events.
    fn input_report(&mut self, message: &Message) {
        let header = message.header();
        let Some(path) = header.path() else {
            return;
        };
        let Some(Stream {
            id,
            target: StreamTarget::Attached(reader),
            ..
        }) = &mut self.stream
        else {
            return;
        };
        if reader.path != path.as_str() {
            return;
        }
        let Some(decoder) = &mut reader.decoder else {
            return;
        };
        let Ok(report) = message.body().deserialize::<Vec<u8>>() else {
            return;
        };
        let time_ms = monotonic_ms();
        for event in decoder.decode(&report) {
            let raw = Event::Raw {
                stream: *id,
                event,
                time_ms,
            };
            if self.events.send(raw).is_err() {
                tracing::debug!("main loop gone; raw event dropped");
            }
        }
    }

    fn input_event(&mut self, calls: &Calls, message: &Message) {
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
        if self.devices.contains_key(&path) {
            // Announced again without its removal having been seen: it is a
            // new device at the same path, in InputPlumber's default mode,
            // and its debug target is gone.
            if self
                .stream
                .as_ref()
                .is_some_and(|stream| stream.device == path)
            {
                self.fail_stream(calls);
            }
            self.remove_device(calls, &path);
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
            sources_read: false,
            controller: self.gamepad_order.contains(&path),
        };
        self.next_device_id += 1;
        set_targets(&mut self.probed_targets, &mut device, targets);
        match properties.get(SOURCE_DEVICE_PATHS) {
            Some(sources) => set_sources(&path, &mut device, &strings(sources)),
            None => calls.read_sources(&path, &mut device),
        }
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

    /// Drops every device, the raw input stream and everything learnt of
    /// InputPlumber's objects, and releases everything held pressed, by any
    /// target, known or not.
    fn forget_all(&mut self) {
        self.devices.clear();
        self.gamepads.clear();
        self.debug_targets.clear();
        self.gamepad_order.clear();
        self.probed_targets.clear();
        self.reassert_at = None;
        self.stream = None;
        self.stopping.clear();
        self.queued_order = None;
        self.reconcile();
        for input in self.decoder.forget_all(monotonic_ms()) {
            self.send_input(input, None);
        }
    }

    /// Takes the manager's `GamepadOrder`: every known device it lists is a
    /// controller, and stays one.
    fn set_gamepad_order(&mut self, order: Vec<OwnedObjectPath>) {
        for path in &order {
            if let Some(device) = self.devices.get_mut(path) {
                device.controller = true;
            }
        }
        self.gamepad_order = order;
        self.reconcile();
    }

    /// A gamepad target appeared: if the stream lost its debug target, the
    /// resumed device may have its targets again, which its `TargetDevices`
    /// tell.
    fn read_resumed(&self, calls: &Calls) {
        if let Some(stream) = &self.stream
            && matches!(stream.target, StreamTarget::Lost)
        {
            calls.read_resumed(stream.id, &stream.device);
        }
    }

    /// The `TargetDevices` of the device under test, read after a gamepad
    /// target appeared. A device that has a gamepad target and no debug
    /// target was resumed without one, as when the stream started while it
    /// was suspended: the stream gets a new debug target. A debug target
    /// that is listed is followed once it reports its capabilities.
    fn resume_read(
        &mut self,
        calls: &Calls,
        stream: u64,
        targets: zbus::Result<Vec<OwnedObjectPath>>,
    ) {
        let Some(current) = self
            .stream
            .as_mut()
            .filter(|current| current.id == stream && matches!(current.target, StreamTarget::Lost))
        else {
            return;
        };
        match targets {
            Ok(targets) => {
                let listed = |objects: &HashSet<OwnedObjectPath>| {
                    targets.iter().any(|target| objects.contains(target))
                };
                if listed(&self.gamepads) && !listed(&self.debug_targets) {
                    tracing::info!("the raw input stream creates a new debug target");
                    current.target = StreamTarget::Creating;
                    calls.create_debug_target(stream);
                }
            }
            Err(error) => tracing::debug!(%error, "cannot read TargetDevices"),
        }
    }

    /// Tells the main loop which devices became controllers and which
    /// stopped being one, since it was last told. A device is announced
    /// once its source devices are read, as what is announced of it is
    /// not told again.
    fn reconcile(&mut self) {
        let devices = &self.devices;
        let removed: Vec<String> = self
            .announced
            .iter()
            .filter(|path| !is_controller(devices, path))
            .map(OwnedObjectPath::to_string)
            .collect();
        let mut added: Vec<(&OwnedObjectPath, &Device)> = devices
            .iter()
            .filter(|(path, _)| is_controller(devices, path) && !self.announced.contains(path))
            .collect();
        added.sort_by_key(|(_, device)| device.id);
        let added: Vec<(OwnedObjectPath, ControllerInfo)> = added
            .into_iter()
            .map(|(path, device)| (path.clone(), controller_info(path, device)))
            .collect();
        if removed.is_empty() && added.is_empty() {
            return;
        }
        self.announced
            .retain(|path| is_controller(&self.devices, path));
        self.announced
            .extend(added.iter().map(|(path, _)| path.clone()));
        let added = added.into_iter().map(|(_, info)| info).collect();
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

/// Whether a device is a controller: it has had a gamepad target, and
/// what is announced of it is read.
fn is_controller(devices: &HashMap<OwnedObjectPath, Device>, path: &OwnedObjectPath) -> bool {
    devices
        .get(path)
        .is_some_and(|device| device.controller && device.sources_read)
}

/// Orders composite device paths as InputPlumber numbered them, which is the
/// order they connected in: by length, then by name, as in
/// `CompositeDevice2` before `CompositeDevice10`.
fn creation_order(a: &OwnedObjectPath, b: &OwnedObjectPath) -> std::cmp::Ordering {
    (a.as_str().len(), a.as_str()).cmp(&(b.as_str().len(), b.as_str()))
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
    device.sources_read = true;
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

/// Reads an `as` value as the object paths of composite devices.
fn device_paths(value: &OwnedValue) -> Vec<OwnedObjectPath> {
    strings(value)
        .into_iter()
        .filter_map(|path| OwnedObjectPath::try_from(path).ok())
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

/// Reads an `ay` value, skipping entries that are not bytes.
fn bytes(value: &OwnedValue) -> Vec<u8> {
    let Value::Array(array) = &**value else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|item| match item {
            Value::U8(byte) => Some(*byte),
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
