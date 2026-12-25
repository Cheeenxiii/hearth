//! Bridge to InputPlumber on the system bus (ADR 0011, 0023).
//!
//! The bridge writes each composite device's `InterceptMode` from the
//! controller focus and the raw input stream, loads the device profile that
//! holds the buttons games see while a game has focus (ADR 0034), lets games
//! make the device vibrate or not, and turns the `InputEvent` signals of its
//! D-Bus targets into [`ControllerEvent`]s on the main loop, each with the
//! button labels of its device. A composite
//! device is a controller once the manager's `GamepadOrder` lists it, which
//! InputPlumber does when the device's first gamepad target is attached, with
//! its name, connection and driver device from udev; the bridge writes
//! `GamepadOrder` when the main loop asks for a player order. For the raw
//! input of one controller it creates a debug target, attaches it to the
//! device and decodes its reports. The D-Bus work runs on one thread that owns
//! every piece of bus state, so the main loop never waits on the bus: it posts
//! commands and receives events. The udev lookups run on that thread too, from
//! the device's `SourceDevicePaths`, when the device appears and when its
//! sources change (ADR 0012).
//!
//! Signals are handled in one loop, from one match rule, so that they are
//! handled in the order InputPlumber sent them. Method calls run as separate
//! tasks on the thread's executor and report back to the loop, so a slow or
//! unanswered call never delays an input event. While the device listing
//! that follows InputPlumber's appearance is awaited, the signals that
//! change what it holds wait too, and are applied on top of it. A listing, a
//! read of the gamepad order or a change of a device's setup that
//! fails is made again after a delay. The loop gives up on every reply after a
//! time; only the reply to the creation of a debug target is still followed
//! after that, to stop the target.
//! The changes of one device's setup are serialised, keeping only the newest
//! pending one; those of different devices run concurrently.
//!
//! InputPlumber may be absent, may start late and may restart. The bridge
//! follows its bus name, rediscovers devices through its object manager and
//! applies the current mode to every device as soon as it appears.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use async_executor::LocalExecutor;
use futures_lite::{FutureExt, StreamExt, future};
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{self, Channel};
use zbus::fdo::DBusProxy;
use zbus::message::{Sequence, Type as MessageType};
use zbus::names::BusName;
use zbus::zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, Message, MessageStream, Proxy};

use crate::input::actions::{Decoder, GUIDE_EVENT};
use crate::input::buttons::{self, GameButtons, Profile};
use crate::input::controllers::ControllerInfo;
use crate::input::raw::{RawDecoder, RawEvent};
use crate::input::sources::{self, Facts};
use crate::input::{
    ButtonLabels, ConfirmChoice, ControllerEvent, ControllerFocus, InputSource, ShellInput,
    monotonic_ms,
};

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const MANAGER_PATH: &str = "/org/shadowblip/InputPlumber";
const MANAGER_OBJECT: &str = "/org/shadowblip/InputPlumber/Manager";
const MANAGER_INTERFACE: &str = "org.shadowblip.InputManager";
const COMPOSITE_DEVICE: &str = "org.shadowblip.Input.CompositeDevice";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const DEBUG_DEVICE: &str = "org.shadowblip.Input.Debug";
const FORCE_FEEDBACK: &str = "org.shadowblip.Output.ForceFeedback";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS_DEVICES: &str = "DbusDevices";
const SOURCE_DEVICE_PATHS: &str = "SourceDevicePaths";
const TARGET_DEVICES: &str = "TargetDevices";
const GAMEPAD_ORDER: &str = "GamepadOrder";
const NAME: &str = "Name";
const PROFILE_NAME: &str = "ProfileName";
const CAPABILITY_REPORT: &str = "InputCapabilityReport";

/// The properties of one interface of an object, by name.
type Properties = HashMap<String, OwnedValue>;

/// Delay after a Guide event in pass mode before the modes are written again:
/// in pass mode, InputPlumber switches a device to gamepad only by itself on
/// this button, and does not announce it. They are not written while
/// it is held: InputPlumber reports a release for every input held when pass
/// mode is written (ADR 0038).
const REASSERT_DELAY: Duration = Duration::from_millis(500);

/// Delay between attempts to reach a system bus that is not there.
const BUS_RETRY_DELAY: Duration = Duration::from_secs(5);

/// Longest wait for the reply to a method call, or for a device profile to be
/// read and replaced.
const METHOD_TIMEOUT: Duration = Duration::from_secs(2);

/// How long the motors turn when the shell asks for it.
const VIBRATION: Duration = Duration::from_millis(500);

/// Delay before a listing of the devices, a read of the gamepad order or a
/// change of a device's setup that failed is made again.
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// How long a device is watched, after a raw input stream of it ended, for
/// the debug target that InputPlumber creates when it resumes a device it
/// suspended during the stream. It announces neither the suspension nor the
/// resume. The longest suspension the machine is awake for is a reordering:
/// 200 ms per target and 200 ms per device (ADR 0023).
const RESUME_WINDOW: Duration = Duration::from_secs(10);

/// `InterceptMode` values, from InputPlumber's usage documentation.
const MODE_PASS: u32 = 1;
const MODE_GAMEPAD_ONLY: u32 = 3;

/// The mode of a device: the controller under test keeps its gamepad
/// events from the shell whatever the focus is (ADR 0023).
fn mode_for(focus: ControllerFocus, is_tested: bool) -> u32 {
    if is_tested || focus == ControllerFocus::Game {
        MODE_PASS
    } else {
        MODE_GAMEPAD_ONLY
    }
}

/// What a device does with its controller's events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Setup {
    /// Its `InterceptMode`.
    mode: u32,
    /// What its buttons are seen as.
    buttons: GameButtons,
    /// Whether games may make it vibrate; none when it cannot.
    vibration: Option<bool>,
}

/// What the main loop asks of the bridge.
#[derive(Debug)]
enum Command {
    /// Change who receives controller input.
    Focus(ControllerFocus),
    /// Have games see these buttons on the controllers with these labels.
    SetGameButtons(ButtonLabels, GameButtons),
    /// Let games make controllers vibrate, or not.
    SetVibration(bool),
    /// Turn the motors of every controller off.
    StopVibration,
    /// Have this composite device vibrate for a moment.
    Vibrate(String),
    /// Choose the button that confirms.
    SetConfirm(ConfirmChoice),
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
    /// InputPlumber went away, and takes every controller with it.
    Interrupted,
    /// Composite devices that are controllers no more, and those that
    /// became controllers, in the order the bridge found their devices.
    Controllers {
        removed: Vec<String>,
        added: Vec<ControllerInfo>,
    },
    /// The motors of a composite device, which may not be a controller, came
    /// or went.
    Vibration { device: String, available: bool },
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

    /// Chooses the buttons games see on the controllers with `labels`.
    pub fn set_game_buttons(&mut self, labels: ButtonLabels, buttons: GameButtons) {
        self.send(Command::SetGameButtons(labels, buttons));
    }

    /// Chooses whether games may make controllers vibrate.
    pub fn set_vibration(&mut self, enabled: bool) {
        self.send(Command::SetVibration(enabled));
    }

    /// Turns the motors of every controller off, until a game uses them again.
    pub fn stop_vibration(&mut self) {
        self.send(Command::StopVibration);
    }

    /// Has the composite device at `path` vibrate for a moment, if it can.
    pub fn vibrate(&mut self, path: String) {
        self.send(Command::Vibrate(path));
    }

    /// Chooses the button that confirms, from the next press on.
    pub fn set_confirm(&mut self, choice: ConfirmChoice) {
        self.send(Command::SetConfirm(choice));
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
        game_buttons: HashMap::new(),
        vibration: true,
        vibrating: HashSet::new(),
        confirm: ConfirmChoice::default(),
        commands,
        events,
        devices: HashMap::new(),
        next_device_id: 0,
        probed_targets: HashSet::new(),
        decoder: Decoder::default(),
        gamepad_order: None,
        announced: Vec::new(),
        stream: None,
        stopping: HashSet::new(),
        queued_order: None,
        owner: None,
        listed_at: Sequence::default(),
        ended: HashMap::new(),
        reassert_at: None,
        held_signals: None,
        list_retry: Retry::default(),
        order_retry: Retry::default(),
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
    zbus::connection::Builder::system()?.build().await
}

/// Waits for the outcome of method calls, for [`METHOD_TIMEOUT`] at most.
async fn within_timeout<T, E: From<std::io::Error>>(
    outcome: impl Future<Output = Result<T, E>>,
) -> Result<T, E> {
    outcome
        .or(async {
            async_io::Timer::after(METHOD_TIMEOUT).await;
            Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into())
        })
        .await
}

/// Calls a method of an InputPlumber object and waits for the reply.
async fn call<B>(
    connection: &Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<Message>
where
    B: serde::Serialize + DynamicType,
{
    within_timeout(connection.call_method(Some(BUS_NAME), path, Some(interface), method, body))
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
    /// Whether a change of its setup is in flight.
    changing: bool,
    /// The setup to change to once the change in flight ends.
    queued_setup: Option<Setup>,
    loaded: LoadedProfile,
    /// When to change its setup again, after a change that failed.
    retry_setup_at: Option<Instant>,
    /// What failed in the last change of its setup, so that the same failure
    /// is logged once.
    failure: Option<SetupFailure>,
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

/// A change of a device that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SetupFailure {
    setup: Setup,
    mode_refused: bool,
    buttons_refused: bool,
    vibration_refused: bool,
}

/// What the bridge knows of the device profile of a composite device.
#[derive(Debug, Clone)]
struct LoadedProfile {
    /// The profile InputPlumber gave the device, read when the bridge first
    /// replaces it.
    base: Option<Profile>,
    /// The buttons of the profile the device has; none when it is not known,
    /// after an earlier compositor or a load that failed.
    buttons: Option<GameButtons>,
}

/// The result of a method call, reported to the signal loop.
enum Completion {
    /// The change of a device to `setup` ended.
    SetUp {
        path: OwnedObjectPath,
        device: u64,
        setup: Setup,
        mode_written: zbus::Result<()>,
        buttons_changed: anyhow::Result<()>,
        vibration_set: zbus::Result<()>,
        loaded: Box<LoadedProfile>,
    },
    /// The motors of a device were asked to stop.
    VibrationStopped {
        path: OwnedObjectPath,
        result: zbus::Result<()>,
    },
    /// A device was asked to vibrate, then to stop.
    Vibrated {
        path: OwnedObjectPath,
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
    /// A debug target was created, at the path the reply holds.
    DebugCreated {
        stream: u64,
        result: zbus::Result<(String, Sequence)>,
    },
    DebugAttached {
        stream: u64,
        target: String,
        result: zbus::Result<()>,
    },
    /// A read of a debug target's `InputCapabilityReport`.
    CapabilitiesRead {
        stream: u64,
        target: String,
        report: zbus::Result<Vec<u8>>,
    },
    /// A read of the `TargetDevices` of `device`, made because `candidate`,
    /// a debug target the stream does not use, started reporting.
    CandidateRead {
        device: OwnedObjectPath,
        candidate: String,
        targets: zbus::Result<Vec<OwnedObjectPath>>,
    },
    /// A listing of the objects of the InputPlumber `owner`.
    Listed {
        owner: String,
        result: zbus::Result<Objects>,
    },
    /// A read of the manager's `GamepadOrder` of the InputPlumber `owner`.
    OrderRead {
        owner: String,
        result: zbus::Result<Vec<OwnedObjectPath>>,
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

    /// Changes a device to `setup`. The profile of a game is loaded before
    /// events go to the game, and replaced once they no longer do: it stays
    /// when they still do because the mode could not be written. A game gets
    /// its events even when its profile cannot be loaded.
    fn set_up(&self, path: &OwnedObjectPath, device: u64, setup: Setup, mut loaded: LoadedProfile) {
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let set_vibration = set_vibration(&connection, &path, setup.vibration);
            let change_input = async {
                let body = (COMPOSITE_DEVICE, "InterceptMode", Value::from(setup.mode));
                let write_mode = call(&connection, path.as_str(), PROPERTIES, "Set", &body);
                let change_buttons = within_timeout(change_buttons(
                    &connection,
                    &path,
                    setup.buttons,
                    &mut loaded,
                ));
                if setup.mode == MODE_PASS {
                    let buttons_changed = change_buttons.await;
                    (write_mode.await, buttons_changed)
                } else {
                    match write_mode.await {
                        Ok(reply) => (Ok(reply), change_buttons.await),
                        Err(error) => (Err(error), Ok(())),
                    }
                }
            };
            let ((mode_written, buttons_changed), vibration_set) =
                future::zip(change_input, set_vibration).await;
            Completion::SetUp {
                path,
                device,
                setup,
                mode_written: mode_written.map(drop),
                buttons_changed,
                vibration_set,
                loaded: Box::new(loaded),
            }
        });
    }

    /// Turns the motors of the device at `path` off.
    fn stop_vibration(&self, path: &OwnedObjectPath) {
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let result = stop_motors(&connection, &path).await;
            Completion::VibrationStopped { path, result }
        });
    }

    /// Turns the motors of the device at `path` on for [`VIBRATION`].
    fn vibrate(&self, path: &OwnedObjectPath) {
        let connection = self.connection.clone();
        let path = path.clone();
        self.spawn(async move {
            let started = call(
                &connection,
                path.as_str(),
                FORCE_FEEDBACK,
                "Rumble",
                &(1.0_f64,),
            )
            .await;
            async_io::Timer::after(VIBRATION).await;
            let stopped = stop_motors(&connection, &path).await;
            let result = started.and(stopped);
            Completion::Vibrated { path, result }
        });
    }

    /// Sets the manager's `GamepadOrder`. The reply comes at once: the
    /// manager then suspends the listed devices and creates their targets
    /// again in that order, debug targets included.
    fn write_order(&self, order: Vec<String>) {
        let connection = self.connection.clone();
        self.spawn(async move {
            let result = call(
                &connection,
                MANAGER_OBJECT,
                PROPERTIES,
                "Set",
                &(MANAGER_INTERFACE, GAMEPAD_ORDER, Value::from(order)),
            )
            .await
            .map(drop);
            Completion::OrderWritten { result }
        });
    }

    /// Creates a debug target for the stream numbered `stream`. The reply is
    /// awaited without a limit, as it alone names the target to stop when the
    /// stream has given up on it meanwhile.
    fn create_debug_target(&self, stream: u64) {
        let connection = self.connection.clone();
        self.spawn(async move {
            let result = async {
                let reply = connection
                    .call_method(
                        Some(BUS_NAME),
                        MANAGER_OBJECT,
                        Some(MANAGER_INTERFACE),
                        "CreateTargetDevice",
                        &("debug",),
                    )
                    .await?;
                let target = reply.body().deserialize::<String>()?;
                Ok((target, reply.recv_position()))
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
            let result = call(
                &connection,
                MANAGER_OBJECT,
                MANAGER_INTERFACE,
                "AttachTargetDevice",
                &(target.as_str(), device.as_str()),
            )
            .await
            .map(drop);
            Completion::DebugAttached {
                stream,
                target,
                result,
            }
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
    fn read_candidate(&self, candidate: &str, device: &OwnedObjectPath) {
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
                device,
                candidate,
                targets,
            }
        });
    }

    /// Lists the objects of the InputPlumber `owner`.
    fn list(&self, owner: &str) {
        let connection = self.connection.clone();
        let owner = owner.to_owned();
        self.spawn(async move {
            let result = list_objects(&connection).await;
            Completion::Listed { owner, result }
        });
    }

    /// Reads the manager's `GamepadOrder` of the InputPlumber `owner`.
    fn read_order(&self, owner: &str) {
        let connection = self.connection.clone();
        let owner = owner.to_owned();
        self.spawn(async move {
            let result = get_property(
                &connection,
                MANAGER_OBJECT,
                MANAGER_INTERFACE,
                GAMEPAD_ORDER,
            )
            .await
            .map(|value| device_paths(&value));
            Completion::OrderRead { owner, result }
        });
    }

    /// Stops a target.
    fn stop_target(&self, target: &str) {
        let connection = self.connection.clone();
        let target = target.to_owned();
        self.spawn(async move {
            let result = call(
                &connection,
                MANAGER_OBJECT,
                MANAGER_INTERFACE,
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

/// Loads the device profile under which a device's buttons are seen as
/// `buttons`, unless it is `loaded`, which follows what the device has.
async fn change_buttons(
    connection: &Connection,
    path: &OwnedObjectPath,
    buttons: GameButtons,
    loaded: &mut LoadedProfile,
) -> anyhow::Result<()> {
    if loaded.buttons == Some(buttons) {
        return Ok(());
    }
    let device = Proxy::new(connection, BUS_NAME, path, COMPOSITE_DEVICE).await?;
    let base = match loaded.base.take() {
        Some(base) => base,
        None => {
            let profile: String = device.call("GetProfileYaml", &()).await?;
            Profile::parse(&profile)?
        }
    };
    let profile = loaded.base.insert(base).with_buttons(&buttons)?;
    loaded.buttons = None;
    let () = device.call("LoadProfileFromYaml", &(profile,)).await?;
    loaded.buttons = Some(buttons);
    Ok(())
}

/// Reads a property of an InputPlumber object.
async fn get_property(
    connection: &Connection,
    path: &str,
    interface: &str,
    name: &str,
) -> zbus::Result<OwnedValue> {
    call(connection, path, PROPERTIES, "Get", &(interface, name))
        .await?
        .body()
        .deserialize::<OwnedValue>()
}

/// Turns the motors of the device at `path` off.
async fn stop_motors(connection: &Connection, path: &OwnedObjectPath) -> zbus::Result<()> {
    call(connection, path.as_str(), FORCE_FEEDBACK, "Stop", &())
        .await
        .map(drop)
}

/// Lets games make the device at `path` vibrate or not; a device that cannot
/// vibrate has nothing to set. The motors are stopped before games lose them:
/// InputPlumber drops every request after that, those to stop included.
async fn set_vibration(
    connection: &Connection,
    path: &OwnedObjectPath,
    vibration: Option<bool>,
) -> zbus::Result<()> {
    let Some(enabled) = vibration else {
        return Ok(());
    };
    if !enabled {
        stop_motors(connection, path).await?;
    }
    let body = (FORCE_FEEDBACK, "Enabled", Value::from(enabled));
    call(connection, path.as_str(), PROPERTIES, "Set", &body)
        .await
        .map(drop)
}

/// What InputPlumber's object manager lists that the bridge uses.
struct Objects {
    devices: Vec<(OwnedObjectPath, Properties)>,
    /// The objects that can vibrate.
    vibrating: Vec<OwnedObjectPath>,
    debug_targets: Vec<OwnedObjectPath>,
    /// Where the listing's reply came in the messages received.
    listed_at: Sequence,
}

async fn list_objects(connection: &Connection) -> zbus::Result<Objects> {
    let reply = call(
        connection,
        MANAGER_PATH,
        OBJECT_MANAGER,
        "GetManagedObjects",
        &(),
    )
    .await?;
    let objects = reply
        .body()
        .deserialize::<HashMap<OwnedObjectPath, HashMap<String, Properties>>>()?;
    let having = |interface: &str| {
        objects
            .iter()
            .filter(|(_, interfaces)| interfaces.contains_key(interface))
            .map(|(path, _)| path.clone())
            .collect()
    };
    let debug_targets = having(DEBUG_DEVICE);
    let vibrating = having(FORCE_FEEDBACK);
    Ok(Objects {
        devices: composite_devices(objects),
        vibrating,
        debug_targets,
        listed_at: reply.recv_position(),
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
    /// Being created, until `deadline` at most.
    Creating { deadline: Instant },
    /// Created, being attached or attached.
    Attached(Reader),
}

impl StreamTarget {
    fn creating() -> StreamTarget {
        StreamTarget::Creating {
            deadline: Instant::now() + METHOD_TIMEOUT,
        }
    }
}

/// Reads the reports of a debug target.
struct Reader {
    path: String,
    /// Where the reply that named the target came in the messages received.
    /// InputPlumber gives a new target the path of one it stopped, so that a
    /// signal received earlier from this path is from that one.
    created_at: Sequence,
    /// Unknown until the target's `InputCapabilityReport` lists an input:
    /// InputPlumber fills it once the target is attached, and announces it.
    decoder: Option<RawDecoder>,
}

/// A read of InputPlumber's state that is made again when it fails.
#[derive(Default)]
struct Retry {
    /// When to make it again.
    at: Option<Instant>,
    /// Whether the last one failed, so failures are logged once.
    failed: bool,
}

impl Retry {
    /// Records a failure and plans the next attempt. Returns whether the
    /// attempt before did not fail.
    fn failed(&mut self) -> bool {
        self.at = Some(Instant::now() + RETRY_DELAY);
        !std::mem::replace(&mut self.failed, true)
    }
}

struct Bridge {
    executor: Rc<LocalExecutor<'static>>,
    focus: ControllerFocus,
    /// The buttons games see on the controllers of each family of labels;
    /// the others are seen as themselves.
    game_buttons: HashMap<ButtonLabels, GameButtons>,
    /// Whether games may make controllers vibrate.
    vibration: bool,
    /// The objects that can vibrate. InputPlumber adds the interface to a
    /// device apart from the device itself, before or after it.
    vibrating: HashSet<OwnedObjectPath>,
    confirm: ConfirmChoice,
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
    /// The composite devices the manager's `GamepadOrder` last listed: those
    /// that have, or have had, a gamepad target. None until it is read or
    /// announced.
    gamepad_order: Option<Vec<OwnedObjectPath>>,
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
    /// Where the reply to the device listing came in the messages received.
    /// InputPlumber computes the listing, then replies, while it may emit
    /// signals: one received earlier may predate the listing or follow it.
    /// The signals are applied in order on top of the listing, except an
    /// announcement of a device the listing already holds. Those received
    /// earlier leave `gamepad_order` alone, since its read follows the
    /// listing.
    listed_at: Sequence,
    /// The devices a raw input stream ended on, each until its
    /// [`RESUME_WINDOW`] is over: InputPlumber may still create a debug
    /// target for the stream, which is then stopped.
    ended: HashMap<OwnedObjectPath, Instant>,
    reassert_at: Option<Instant>,
    /// The signals that change what a listing holds, received while one is
    /// awaited; none while none is.
    held_signals: Option<Vec<Message>>,
    list_retry: Retry,
    order_retry: Retry,
}

/// What woke the bridge up.
enum Wake {
    Command(Option<Command>),
    Owner(Option<Option<String>>),
    Signal(Option<zbus::Result<Message>>),
    Done(Result<Completion, async_channel::RecvError>),
    /// The time of a delayed action has come.
    Due,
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
        let dbus = within_timeout(DBusProxy::new(connection)).await?;
        let mut owners =
            within_timeout(dbus.receive_name_owner_changed_with_args(&[(0, BUS_NAME)]))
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
        let mut signals = within_timeout(MessageStream::for_match_rule(
            signals_rule,
            connection,
            None,
        ))
        .await?;

        let name = BusName::try_from(BUS_NAME)?;
        let owner = within_timeout(async {
            match dbus.get_name_owner(name).await {
                Ok(owner) => Ok(Some(owner.to_string())),
                Err(zbus::fdo::Error::NameHasNoOwner(_)) => Ok(None),
                Err(error) => Err(zbus::Error::from(error)),
            }
        })
        .await?;
        match owner {
            Some(owner) => self.attach(&calls, owner),
            None => tracing::info!("InputPlumber is not running; controllers wait for it"),
        }

        loop {
            let due_at = self.due_at();
            let wake = async { Wake::Command(self.commands.recv().await.ok()) }
                .or(async { Wake::Done(completions.recv().await) })
                .or(async { Wake::Signal(signals.next().await) })
                .or(async { Wake::Owner(owners.next().await) })
                .or(async {
                    wait_until(due_at).await;
                    Wake::Due
                })
                .await;
            match wake {
                Wake::Command(None) => return Ok(Exit::Stopped),
                Wake::Command(Some(command)) => self.command(&calls, command),
                Wake::Owner(None) | Wake::Signal(None) => return Ok(Exit::Disconnected),
                // InputPlumber took its name while the bridge was asking for its owner.
                Wake::Owner(Some(Some(owner))) if self.owner.as_ref() == Some(&owner) => {}
                Wake::Owner(Some(Some(owner))) => {
                    tracing::info!("InputPlumber appeared");
                    self.forget_all();
                    self.attach(&calls, owner);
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
                Wake::Due => self.act_on_due(&calls),
            }
        }
    }

    /// The time of the next delayed action, if any.
    fn due_at(&self) -> Option<Instant> {
        let creation = match &self.stream {
            Some(Stream {
                target: StreamTarget::Creating { deadline },
                ..
            }) => Some(*deadline),
            _ => None,
        };
        [
            self.reassert_due_at(),
            self.list_retry.at,
            self.order_retry.at,
            creation,
        ]
        .into_iter()
        .chain(self.devices.values().map(|device| device.retry_setup_at))
        .flatten()
        .min()
    }

    /// When the modes are written again, once Guide is released.
    fn reassert_due_at(&self) -> Option<Instant> {
        self.reassert_at.filter(|_| !self.decoder.holds_guide())
    }

    /// Does the delayed actions whose time has come.
    fn act_on_due(&mut self, calls: &Calls) {
        let now = Instant::now();
        let is_due = |at: Instant| at <= now;
        if self.reassert_due_at().is_some_and(is_due) {
            self.reassert_at = None;
            self.apply_setups(calls);
        }
        let failed: Vec<OwnedObjectPath> = self
            .devices
            .iter()
            .filter(|(_, device)| device.retry_setup_at.is_some_and(is_due))
            .map(|(path, _)| path.clone())
            .collect();
        for path in &failed {
            self.apply_setup(calls, path);
        }
        if matches!(
            &self.stream,
            Some(Stream { target: StreamTarget::Creating { deadline }, .. }) if is_due(*deadline)
        ) {
            tracing::error!("InputPlumber does not answer the creation of a debug target");
            self.fail_stream(calls);
        }
        if self.order_retry.at.take_if(|at| is_due(*at)).is_some() {
            self.read_order(calls);
        }
        if self.list_retry.at.take_if(|at| is_due(*at)).is_some() {
            self.list(calls);
        }
    }

    /// Waits before the next attempt to reach the bus, following changes of
    /// the focus and of what games see and do of controllers meanwhile.
    /// Returns false when the main loop stopped the bridge.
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
                Some(Some(Command::SetGameButtons(labels, buttons))) => {
                    self.game_buttons.insert(labels, buttons);
                }
                Some(Some(Command::SetVibration(enabled))) => self.vibration = enabled,
                Some(Some(Command::SetConfirm(choice))) => self.confirm = choice,
                Some(Some(Command::StartInput { stream, .. })) => {
                    self.send(Event::InputFailed { stream });
                }
                Some(Some(
                    Command::SetOrder(_)
                    | Command::StopInput
                    | Command::StopVibration
                    | Command::Vibrate(_),
                )) => {}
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
                self.apply_setups(calls);
            }
            Command::SetGameButtons(labels, buttons) => {
                self.game_buttons.insert(labels, buttons);
                if self.focus == ControllerFocus::Game {
                    self.apply_setups(calls);
                }
            }
            Command::SetVibration(enabled) => {
                self.vibration = enabled;
                self.apply_setups(calls);
            }
            Command::StopVibration => {
                for path in self.devices.keys() {
                    if self.vibrating.contains(path) {
                        calls.stop_vibration(path);
                    }
                }
            }
            Command::Vibrate(device) => {
                let device = self.vibrating.iter().find(|path| path.as_str() == device);
                if let Some(path) = device
                    && self.vibration
                {
                    calls.vibrate(path);
                }
            }
            Command::SetConfirm(choice) => self.confirm = choice,
            Command::SetOrder(order) => {
                self.queued_order = Some(order);
                self.write_queued_order(calls);
            }
            Command::StartInput { device, stream } => self.start_input(calls, &device, stream),
            Command::StopInput => {
                if self.end_stream(calls).is_some() {
                    self.apply_setups(calls);
                }
            }
        }
    }

    /// What the device at `path` is to do: only a game sees other buttons
    /// than those pressed.
    fn setup_for(&self, path: &OwnedObjectPath, device: &Device) -> Setup {
        let is_tested = self
            .stream
            .as_ref()
            .is_some_and(|stream| stream.device == *path);
        let buttons = match self.focus {
            ControllerFocus::Game => self.game_buttons.get(&device.facts.labels).copied(),
            ControllerFocus::Shell => None,
        };
        Setup {
            mode: mode_for(self.focus, is_tested),
            buttons: buttons.unwrap_or_default(),
            vibration: self.vibrating.contains(path).then_some(self.vibration),
        }
    }

    /// Changes the device at `path` to what its focus, test, labels and
    /// motors require.
    fn apply_setup(&mut self, calls: &Calls, path: &OwnedObjectPath) {
        let Some(device) = self.devices.get(path) else {
            return;
        };
        let setup = self.setup_for(path, device);
        if let Some(device) = self.devices.get_mut(path) {
            request_setup(calls, path, device, setup);
        }
    }

    /// Changes every device to what its focus and test require.
    fn apply_setups(&mut self, calls: &Calls) {
        let paths: Vec<OwnedObjectPath> = self.devices.keys().cloned().collect();
        for path in &paths {
            self.apply_setup(calls, path);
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
            target: StreamTarget::creating(),
        });
        calls.create_debug_target(id);
        self.apply_setups(calls);
    }

    /// Drops the raw input stream and stops its debug target, if it has
    /// one; a target still being created is stopped when it is.
    fn end_stream(&mut self, calls: &Calls) -> Option<Stream> {
        let stream = self.stream.take()?;
        if let StreamTarget::Attached(reader) = &stream.target {
            self.stop_target(calls, &reader.path);
        }
        self.ended
            .insert(stream.device.clone(), Instant::now() + RESUME_WINDOW);
        Some(stream)
    }

    /// The raw input stream broke: the main loop is told, and the device
    /// returns to the mode its focus requires.
    fn fail_stream(&mut self, calls: &Calls) {
        if let Some(stream) = self.end_stream(calls) {
            self.send(Event::InputFailed { stream: stream.id });
            self.apply_setups(calls);
        }
    }

    /// Follows a newly found InputPlumber.
    fn attach(&mut self, calls: &Calls, owner: String) {
        self.owner = Some(owner);
        self.list(calls);
    }

    /// Lists InputPlumber's objects, and holds the signals that change what
    /// the listing holds until it is there.
    fn list(&mut self, calls: &Calls) {
        if let Some(owner) = &self.owner {
            self.held_signals = Some(Vec::new());
            calls.list(owner);
        }
    }

    /// The objects are listed, or could not be, which is tried again; the
    /// signals held meanwhile are applied.
    fn listed(&mut self, calls: &Calls, result: zbus::Result<Objects>) {
        match result {
            Ok(objects) => {
                self.list_retry = Retry::default();
                self.take_objects(calls, objects);
            }
            Err(error) => {
                if self.list_retry.failed() {
                    tracing::error!(%error, "cannot list InputPlumber devices; trying again");
                }
            }
        }
        for message in self.held_signals.take().unwrap_or_default() {
            self.signal(calls, &message);
        }
    }

    /// Takes the listed devices that are not known, and stops the debug
    /// targets an earlier compositor left: those that exist while no stream
    /// does. The gamepad order is read again, after the listing, so that it
    /// is not older.
    fn take_objects(&mut self, calls: &Calls, mut objects: Objects) {
        if self.stream.is_none() {
            for target in &objects.debug_targets {
                self.stop_target(calls, target.as_str());
            }
        }
        self.listed_at = objects.listed_at;
        self.vibrating = objects.vibrating.into_iter().collect();
        // A compositor that went during a vibration left it on.
        for path in &self.vibrating {
            calls.stop_vibration(path);
        }
        self.gamepad_order = None;
        objects
            .devices
            .sort_by(|(a, _), (b, _)| creation_order(a, b));
        for (path, properties) in objects.devices {
            if !self.devices.contains_key(&path) {
                self.add_device(calls, path, &properties);
            }
        }
        self.reconcile();
        self.read_order(calls);
    }

    /// Reads the manager's `GamepadOrder` unless it is known.
    fn read_order(&mut self, calls: &Calls) {
        if self.gamepad_order.is_none()
            && let Some(owner) = &self.owner
        {
            calls.read_order(owner);
        }
    }

    fn completed(&mut self, calls: &Calls, completion: Completion) {
        match completion {
            Completion::SetUp {
                path,
                device,
                setup,
                mode_written,
                buttons_changed,
                vibration_set,
                loaded,
            } => {
                self.setup_ended(
                    &path,
                    device,
                    setup,
                    mode_written,
                    buttons_changed,
                    vibration_set,
                );
                self.follow_buttons(&path, device, *loaded);
                self.set_up_next(calls, &path, device);
            }
            Completion::VibrationStopped { path, result } => {
                if let Err(error) = result {
                    tracing::warn!(device = path.as_str(), %error, "cannot stop the vibration");
                }
            }
            Completion::Vibrated { path, result } => {
                if let Err(error) = result {
                    tracing::warn!(device = path.as_str(), %error, "cannot make it vibrate");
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
                    (Ok((target, created_at)), Some(current)) => {
                        calls.attach_debug_target(stream, &target, &current.device);
                        current.target = StreamTarget::Attached(Reader {
                            path: target,
                            created_at,
                            decoder: None,
                        });
                    }
                    (Ok((target, _)), None) => self.stop_target(calls, &target),
                    (Err(error), Some(_)) => {
                        tracing::error!(%error, "cannot create a debug target");
                        self.fail_stream(calls);
                    }
                    (Err(_), None) => {}
                }
            }
            Completion::DebugAttached {
                stream,
                target,
                result,
            } => {
                if let Err(error) = result
                    && self.streams_target(stream, &target)
                {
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
                device,
                candidate,
                targets,
            } => self.candidate_read(calls, &device, candidate, targets),
            Completion::Listed { owner, result } => {
                if self.owner.as_ref() == Some(&owner) {
                    self.listed(calls, result);
                }
            }
            Completion::OrderRead { owner, result } => {
                // A signal received since the read was asked for is at least
                // as recent, or is followed by one that is.
                if self.owner.as_ref() != Some(&owner) || self.gamepad_order.is_some() {
                    return;
                }
                match result {
                    Ok(order) => {
                        self.order_retry = Retry::default();
                        self.set_gamepad_order(order);
                    }
                    Err(error) => {
                        if self.order_retry.failed() {
                            tracing::warn!(%error, "cannot read the gamepad order; trying again");
                        }
                    }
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
                    Ok(sources) => {
                        if set_sources(&path, device, &sources) {
                            self.apply_setup(calls, &path);
                        }
                    }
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

    /// The device `id` at `path`, unless another took its place.
    fn device_mut(&mut self, path: &OwnedObjectPath, id: u64) -> Option<&mut Device> {
        self.devices.get_mut(path).filter(|device| device.id == id)
    }

    /// A change of a device to `setup` ended. One that failed is made again
    /// later.
    fn setup_ended(
        &mut self,
        path: &OwnedObjectPath,
        id: u64,
        setup: Setup,
        mode_written: zbus::Result<()>,
        buttons_changed: anyhow::Result<()>,
        vibration_set: zbus::Result<()>,
    ) {
        let Some(device) = self.device_mut(path, id) else {
            return;
        };
        let refused = SetupFailure {
            setup,
            mode_refused: mode_written.is_err(),
            buttons_refused: buttons_changed.is_err(),
            vibration_refused: vibration_set.is_err(),
        };
        let failure =
            (refused.mode_refused || refused.buttons_refused || refused.vibration_refused)
                .then_some(refused);
        if failure.is_some() {
            device.retry_setup_at = Some(Instant::now() + RETRY_DELAY);
            if device.failure == failure {
                return;
            }
        }
        device.failure = failure;
        match mode_written {
            Ok(()) => tracing::info!(
                device = path.as_str(),
                name = device.name.as_deref(),
                mode = setup.mode,
                "intercept mode set"
            ),
            Err(error) => tracing::error!(
                device = path.as_str(),
                mode = setup.mode,
                %error,
                "cannot set the intercept mode"
            ),
        }
        if let Err(error) = buttons_changed {
            tracing::error!(
                device = path.as_str(),
                "cannot change the buttons of a controller: {error:#}"
            );
        }
        if let Err(error) = vibration_set {
            tracing::error!(
                device = path.as_str(),
                %error,
                "cannot set whether games make a controller vibrate"
            );
        }
    }

    /// Takes the profile a change of a device ended with. InputPlumber
    /// releases nothing on the D-Bus target when it loads one, so the buttons
    /// that may have moved are forgotten here.
    fn follow_buttons(&mut self, path: &OwnedObjectPath, id: u64, loaded: LoadedProfile) {
        let Some(device) = self.devices.get_mut(path).filter(|d| d.id == id) else {
            return;
        };
        let is_unchanged = device.loaded.buttons == loaded.buttons;
        device.loaded = loaded;
        if is_unchanged {
            return;
        }
        let targets = &device.targets;
        let released = self.decoder.forget_movable_buttons(
            |name| targets.iter().any(|target| target.as_str() == name),
            monotonic_ms(),
        );
        for input in released {
            self.send_input(input, None);
        }
    }

    /// Makes the change queued behind the one of the device that ended.
    fn set_up_next(&mut self, calls: &Calls, path: &OwnedObjectPath, id: u64) {
        if let Some(device) = self.device_mut(path, id) {
            device.changing = false;
            if let Some(setup) = device.queued_setup.take() {
                request_setup(calls, path, device, setup);
            }
        }
    }

    /// Whether `target` is the debug target of the raw input stream `stream`,
    /// which is the one asked for last.
    fn streams_target(&self, stream: u64, target: &str) -> bool {
        matches!(
            &self.stream,
            Some(Stream { id, target: StreamTarget::Attached(reader), .. })
                if *id == stream && reader.path == target
        )
    }

    /// Whether `target` is the debug target of the raw input stream.
    fn is_stream_target(&self, target: &str) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|stream| self.streams_target(stream.id, target))
    }

    /// Whether a signal of the debug target at `path`, received at
    /// `received_at`, comes from one that had the path of the stream's
    /// target before it.
    fn is_from_earlier_target(&self, path: &str, received_at: Sequence) -> bool {
        matches!(
            &self.stream,
            Some(Stream { target: StreamTarget::Attached(reader), .. })
                if reader.path == path && received_at < reader.created_at
        )
    }

    /// Whether a debug target on the device at `path` can only be one of
    /// the bridge's streams: the device is under test, or was a moment ago.
    fn owns_debug_targets_of(&self, path: &OwnedObjectPath) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|stream| stream.device == *path)
            || self
                .ended
                .get(path)
                .is_some_and(|until| Instant::now() < *until)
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
        if matches!(interface.as_str(), OBJECT_MANAGER | PROPERTIES)
            && let Some(held) = &mut self.held_signals
        {
            held.push(message.clone());
            return;
        }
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
        if interfaces.contains_key(FORCE_FEEDBACK) {
            self.vibrating.insert(path.clone());
            self.send(Event::Vibration {
                device: path.to_string(),
                available: true,
            });
            self.apply_setup(calls, &path);
        }
        let listed = message.recv_position() < self.listed_at && self.devices.contains_key(&path);
        if let Some(properties) = interfaces.get(COMPOSITE_DEVICE)
            && !listed
        {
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
        if has(DEBUG_DEVICE) && !self.is_from_earlier_target(path.as_str(), message.recv_position())
        {
            self.debug_target_removed(calls, path.as_str());
        }
        if has(FORCE_FEEDBACK) {
            self.vibrating.remove(&path);
            self.send(Event::Vibration {
                device: path.to_string(),
                available: false,
            });
        }
        if has(COMPOSITE_DEVICE) {
            if message.recv_position() > self.listed_at
                && let Some(order) = &mut self.gamepad_order
            {
                order.retain(|listed| *listed != path);
            }
            self.remove_device(calls, &path);
        }
        self.reconcile();
    }

    /// The debug target at `path` is gone. If it was the stream's, another
    /// one is created, which starts at rest, so what was held on this one is
    /// released.
    fn debug_target_removed(&mut self, calls: &Calls, path: &str) {
        let Some(stream) = &mut self.stream else {
            return;
        };
        let StreamTarget::Attached(reader) = &mut stream.target else {
            return;
        };
        if reader.path != path {
            return;
        }
        tracing::info!("the debug target of the raw input stream was stopped; creating another");
        let decoder = reader.decoder.take();
        stream.target = StreamTarget::creating();
        calls.create_debug_target(stream.id);
        self.release_raw(decoder);
    }

    /// Ends what `decoder`, which reads its target no more, holds pressed or
    /// off-centre.
    fn release_raw(&self, decoder: Option<RawDecoder>) {
        if let (Some(stream), Some(decoder)) = (&self.stream, decoder) {
            self.send_raw(stream.id, decoder.into_rest());
        }
    }

    /// Sends changes of the raw input of the stream `stream`.
    fn send_raw(&self, stream: u64, events: Vec<RawEvent>) {
        let time_ms = monotonic_ms();
        for event in events {
            self.send(Event::Raw {
                stream,
                event,
                time_ms,
            });
        }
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
                    if set_sources(&path, device, &strings(sources)) {
                        self.apply_setup(calls, &path);
                    }
                } else if invalidates(SOURCE_DEVICE_PATHS) {
                    calls.read_sources(&path, device);
                }
                self.reconcile();
            }
            MANAGER_INTERFACE if path.as_str() == MANAGER_OBJECT => {
                if let Some(order) = changed.get(GAMEPAD_ORDER)
                    && message.recv_position() > self.listed_at
                {
                    self.set_gamepad_order(device_paths(order));
                }
            }
            DEBUG_DEVICE => {
                if self.is_from_earlier_target(path.as_str(), message.recv_position()) {
                    return;
                }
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
    /// The stream's own target is read. Another one that starts reporting is
    /// attached to some device: if it is the one under test, or one a stream
    /// ended on a moment ago, it is stopped, so that no debug target is left
    /// behind. A stream creating its target has not attached one yet, so it
    /// cannot be the stream's.
    fn capabilities_changed(
        &mut self,
        calls: &Calls,
        path: &OwnedObjectPath,
        report: Option<Vec<u8>>,
    ) {
        if let Some(stream) = &self.stream
            && self.streams_target(stream.id, path.as_str())
        {
            match report {
                Some(report) => self.set_capabilities(calls, path.as_str(), &report),
                None => calls.read_capabilities(stream.id, path.as_str()),
            }
            return;
        }
        for device in self.devices.keys() {
            if self.owns_debug_targets_of(device) {
                calls.read_candidate(path.as_str(), device);
            }
        }
    }

    /// The `TargetDevices` of `device` are known: the debug target
    /// `candidate`, which the stream does not use, is stopped if it is
    /// attached there.
    fn candidate_read(
        &mut self,
        calls: &Calls,
        device: &OwnedObjectPath,
        candidate: String,
        targets: zbus::Result<Vec<OwnedObjectPath>>,
    ) {
        if !self.owns_debug_targets_of(device) || self.is_stream_target(&candidate) {
            return;
        }
        match targets {
            Ok(targets) if targets.iter().any(|target| target.as_str() == candidate) => {
                tracing::info!(
                    target = candidate.as_str(),
                    device = device.as_str(),
                    "stopping a debug target no raw input stream uses"
                );
                self.stop_target(calls, &candidate);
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
            Ok(decoder) => {
                let decoder = Some(decoder).filter(|decoder| !decoder.is_empty());
                let previous = std::mem::replace(&mut reader.decoder, decoder);
                self.release_raw(previous);
            }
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
        if reader.path != path.as_str() || message.recv_position() < reader.created_at {
            return;
        }
        let Some(decoder) = &mut reader.decoder else {
            return;
        };
        let Ok(report) = message.body().deserialize::<Vec<u8>>() else {
            return;
        };
        let (id, events) = (*id, decoder.decode(&report));
        self.send_raw(id, events);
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
        if event == GUIDE_EVENT && target_mode == MODE_PASS {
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
        let labels = source
            .as_ref()
            .map_or_else(ButtonLabels::default, |source| source.labels);
        let confirm = self.confirm.place(labels);
        if let Some(input) = self
            .decoder
            .decode(target.as_str(), &event, value, confirm, time_ms)
        {
            self.send_input(input, source);
        }
    }

    fn add_device(
        &mut self,
        calls: &Calls,
        path: OwnedObjectPath,
        properties: &HashMap<String, OwnedValue>,
    ) {
        let name = properties.get(NAME).and_then(string);
        let has_game_profile = properties
            .get(PROFILE_NAME)
            .and_then(string)
            .is_some_and(|name| buttons::is_game_profile(&name));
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
            changing: false,
            queued_setup: None,
            loaded: LoadedProfile {
                base: None,
                buttons: (!has_game_profile).then(GameButtons::default),
            },
            retry_setup_at: None,
            failure: None,
            name,
            facts: Facts::default(),
            sources_generation: 0,
            sources_read: false,
            controller: self
                .gamepad_order
                .as_ref()
                .is_some_and(|order| order.contains(&path)),
        };
        self.next_device_id += 1;
        set_targets(&mut self.probed_targets, &mut device, targets);
        match properties.get(SOURCE_DEVICE_PATHS) {
            Some(sources) => {
                set_sources(&path, &mut device, &strings(sources));
            }
            None => calls.read_sources(&path, &mut device),
        }
        self.devices.insert(path.clone(), device);
        self.apply_setup(calls, &path);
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
        self.ended.remove(path);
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
        if self.owner.is_some() {
            self.send(Event::Interrupted);
        }
        self.devices.clear();
        self.vibrating.clear();
        self.gamepad_order = None;
        self.probed_targets.clear();
        self.reassert_at = None;
        self.stream = None;
        self.stopping.clear();
        self.queued_order = None;
        self.listed_at = Sequence::default();
        self.ended.clear();
        self.held_signals = None;
        self.list_retry = Retry::default();
        self.order_retry = Retry::default();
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
        self.gamepad_order = Some(order);
        self.reconcile();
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
            .map(|(path, device)| {
                let vibrates = self.vibrating.contains(path);
                (path.clone(), controller_info(path, device, vibrates))
            })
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

/// Orders composite device paths by the index InputPlumber gave them, by
/// length then by name, as in `CompositeDevice2` before `CompositeDevice10`.
/// InputPlumber reuses indices, so this is not the order the devices connected
/// in, only a stable order for the devices found together.
fn creation_order(a: &OwnedObjectPath, b: &OwnedObjectPath) -> std::cmp::Ordering {
    (a.as_str().len(), a.as_str()).cmp(&(b.as_str().len(), b.as_str()))
}

/// What the main loop is told of a new controller.
fn controller_info(path: &OwnedObjectPath, device: &Device, vibrates: bool) -> ControllerInfo {
    ControllerInfo {
        path: path.to_string(),
        name: device
            .facts
            .name
            .clone()
            .or_else(|| device.name.clone())
            .unwrap_or_default(),
        connection: device.facts.connection,
        labels: device.facts.labels,
        syspath: device.facts.syspath.clone(),
        vibrates,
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
/// stale, and looks up what udev tells of them. Returns whether its labels
/// changed.
fn set_sources(path: &OwnedObjectPath, device: &mut Device, sources: &[String]) -> bool {
    device.sources_generation += 1;
    device.sources_read = true;
    let facts = sources::lookup(sources);
    let labels_changed = facts.labels != device.facts.labels;
    if labels_changed {
        tracing::info!(device = path.as_str(), labels = ?facts.labels, "controller labels");
    }
    device.facts = facts;
    labels_changed
}

/// Changes a device to `setup`, or queues the change behind the one in flight
/// so that they reach InputPlumber in order. It takes the place of the next
/// attempt of a change that failed.
fn request_setup(calls: &Calls, path: &OwnedObjectPath, device: &mut Device, setup: Setup) {
    device.retry_setup_at = None;
    if device.changing {
        device.queued_setup = Some(setup);
    } else {
        device.changing = true;
        calls.set_up(path, device.id, setup, device.loaded.clone());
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
