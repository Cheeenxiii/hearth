//! Controllers, keyboards and headphones over Bluetooth, through BlueZ
//! (`docs/design/feedback.md`, "Bluetooth pairing" and "No controller").
//!
//! `state` decides, without a bus or a clock of its own; `bluez` carries out what it
//! decides; `agent` answers BlueZ's questions about a pairing; `objects` mirrors what BlueZ
//! publishes. This module joins them.

mod agent;
mod bluez;
mod objects;
mod state;
#[cfg(test)]
mod tests;

use std::convert::Infallible;
use std::fmt;
use std::num::NonZeroUsize;
use std::pin::pin;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use async_io::Timer;
use futures_util::future::{self, Either, LocalBoxFuture};
use futures_util::stream::{self, FuturesUnordered, StreamExt};
use tracing::{error, info, warn};
use zbus::fdo::{DBusProxy, ManagedObjects};
use zbus::message::Type;
use zbus::names::{BusName, OwnedUniqueName};
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath};

use agent::{Agent, AgentCall};
use bluez::Bluez;
use objects::{Signal, Switch};
use state::{Effect, Removal, State};

/// Between two attempts to follow the bus, or BlueZ when it does not answer.
const RECONNECT_AFTER: Duration = Duration::from_secs(1);
/// Signals waiting to be read. A search in a busy place sends them in bursts.
const SIGNAL_QUEUE: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

/// A device, for as long as BlueZ knows it, by the name BlueZ gives it: the same on every
/// adapter, and across a pairing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub String);

/// What a device is to the console. Other devices are not reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Gamepad,
    Keyboard,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    /// As the device reports it, in one line of bounded length.
    pub name: String,
    /// In lower case, as the kernel gives it to the input devices of a controller
    /// (`HID_UNIQ`). Pairing may reveal another one than the search saw.
    pub address: String,
    pub kind: Kind,
    pub connected: bool,
    /// Whether its pairing lasts: not that of a gamepad that automatic pairing paired, before
    /// [`Command::Keep`].
    pub trusted: bool,
}

/// Whether the console has Bluetooth. With several adapters, one is used at a time: a search
/// that cannot start on one goes on with the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adapter {
    /// There is none, or BlueZ is not running.
    Absent,
    Off,
    /// One at least is on.
    On,
}

/// The code of a pairing, to compare or to type. Its `Debug` output hides it from logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Code(String);

impl Code {
    pub fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Command {
    /// Keeps every adapter on, or off. Off, nothing is searched nor paired, and a pairing under
    /// way fails. Before the first of these, only a search turns an adapter on.
    SetPower(bool),
    /// Turns the adapter on and reports the devices found until [`Command::StopSearch`].
    StartSearch,
    /// A pairing under way goes on.
    StopSearch,
    /// Searches, and pairs every gamepad in pairing mode without a question, one at a time and
    /// the nearest first. Whoever asks for it knows which one the player presses, keeps it and
    /// forgets the others. A pairing that is neither kept nor forgotten when the client ends is
    /// removed when the next one starts.
    StartAutomaticPairing,
    /// A pairing under way goes on: it may be the one that gave the console its input.
    StopAutomaticPairing,
    /// Pairs, trusts and connects a device of the last [`Event::Found`].
    Pair(DeviceId),
    /// The player says that the device shows the code of [`Event::Confirm`].
    Confirm(DeviceId),
    /// Refuses a code, or gives up the pairing at any other point.
    CancelPairing(DeviceId),
    /// The pairing of a gamepad that automatic pairing paired, or is pairing, lasts.
    Keep(DeviceId),
    /// The gamepad that automatic pairing paired, or is pairing, is of no use. Only that pairing
    /// goes: it is given up if it is under way, and its removal is tried again until it succeeds.
    /// Automatic pairing under way then leaves the gamepad alone for 30 s, and prefers any other
    /// one to it.
    Release(DeviceId),
    /// Removes the pairing and the trust of a paired device, on every adapter.
    Forget(DeviceId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Adapter(Adapter),
    /// Every paired device, on any adapter, by name.
    Paired(Vec<Device>),
    /// Every device found by the search, in order of discovery; empty when it ends. A device
    /// stays here until its pairing succeeds.
    Found(Vec<Device>),
    /// A search cannot start on any adapter. It is tried again until it is stopped; the failure
    /// is reported again only when it changes.
    SearchFailed(Failure),
    /// The search reported as failed goes on after all, or is not wanted any more.
    SearchRecovered,
    PairingStarted(DeviceId),
    /// To be answered by [`Command::Confirm`] or [`Command::CancelPairing`].
    Confirm {
        device: Device,
        code: Code,
    },
    /// The player types `code` on the device.
    ShowCode {
        device: Device,
        code: Code,
    },
    /// The last code reported is of no more use.
    CodeWithdrawn,
    PairingEnded {
        device: DeviceId,
        result: Result<(), Failure>,
    },
    ForgetFailed {
        device: DeviceId,
        failure: Failure,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    #[error("Bluetooth is not available")]
    Unavailable,
    #[error("the radio is switched off")]
    Blocked,
    #[error("the device does not answer")]
    NoAnswer,
    #[error("the device refused the pairing")]
    Refused,
    #[error("the device was paired but did not connect")]
    NotConnected,
    #[error("the pairing was cancelled")]
    Cancelled,
    #[error("another pairing is under way")]
    Busy,
    #[error("BlueZ failed")]
    Other,
}

/// How long the client waits before it tries something again.
#[derive(Debug, Clone, Copy)]
struct Delays {
    /// Before a search that failed or stopped is started again.
    search: Duration,
    /// For a device to be found again, when BlueZ no longer knows it.
    rediscovery: Duration,
    /// How long a paired gamepad is seen in pairing mode before automatic pairing removes its
    /// pairing to make a new one. Anyone can announce its address, and it may be connecting.
    repair: Duration,
    /// From the first gamepad found to the automatic pairing of the nearest.
    gather: Duration,
    /// Before automatic pairing tries the same gamepad again.
    attempt: Duration,
    /// Before automatic pairing takes a gamepad that was forgotten.
    release: Duration,
    /// For a pairing, connection included.
    pairing: Duration,
    /// For a pairing whose code the player compares or types.
    code: Duration,
    /// Before an adapter that refused to change is asked again.
    adapter: Duration,
    /// Between two attempts to connect a device just paired.
    connect: Duration,
    /// Before BlueZ is asked again to trust or to remove a gamepad paired automatically.
    settlement: Duration,
}

const DELAYS: Delays = Delays {
    search: Duration::from_secs(2),
    rediscovery: Duration::from_secs(15),
    repair: Duration::from_secs(20),
    gather: Duration::from_secs(2),
    attempt: Duration::from_secs(3),
    release: Duration::from_secs(30),
    pairing: Duration::from_secs(30),
    code: Duration::from_secs(90),
    adapter: Duration::from_secs(2),
    connect: Duration::from_secs(1),
    settlement: Duration::from_secs(10),
};

/// Follows BlueZ and serves `commands` until their channel closes. BlueZ and the bus may come
/// and go meanwhile.
pub async fn serve(commands: Receiver<Command>, report: impl Fn(Event)) {
    serve_through(bluez::system, DELAYS, commands, report).await;
}

async fn serve_through(
    connect: impl AsyncFn() -> zbus::Result<Connection>,
    delays: Delays,
    commands: Receiver<Command>,
    report: impl Fn(Event),
) {
    let mut state = State::new(delays);
    let mut lost = false;
    loop {
        let result = match connect().await {
            Ok(bus) => {
                follow(&bus, delays, &mut state, &commands, &report, || {
                    lost = false;
                })
                .await
            }
            Err(error) => Err(error),
        };
        let error = match result {
            Ok(Ended::Commands) => return,
            Ok(Ended::Bus) => None,
            Err(error) => Some(error.to_string()),
        };
        if !std::mem::replace(&mut lost, true) {
            error!(error, "cannot follow Bluetooth");
        }
        state.detach(Instant::now());
        for effect in state.take_effects() {
            if let Effect::Report(event) = effect {
                report(event);
            }
        }
        if commands.is_closed() {
            return;
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

enum Ended {
    Commands,
    Bus,
}

enum Input {
    Command(Command),
    Signal(Signal),
    Owner(Option<OwnedUniqueName>),
    Agent(AgentCall),
    Ended(Ended),
}

/// The end of something asked of BlueZ.
enum Done {
    Attached(zbus::Result<ManagedObjects>),
    AttachAgain,
    SearchStarted(u64, Result<(), Failure>),
    SearchStopped(u64),
    SwitchSet(OwnedObjectPath, Switch, bool, Result<(), Failure>),
    Paired(u64, Result<(), Failure>),
    Trusted(OwnedObjectPath, Result<(), Failure>),
    Removed(Removal, Result<(), Failure>),
}

/// The BlueZ that owns the name now, and what was asked of it: none of it outlives its owner.
struct Service {
    bluez: Bluez,
    jobs: FuturesUnordered<LocalBoxFuture<'static, Done>>,
    /// An end not yet given to the state.
    finished: Option<Done>,
    /// The signals received before the first listing, which they may predate or follow; none
    /// once it is there.
    early: Option<Vec<Signal>>,
    /// Closing it gives up the pairing under way.
    pairing: Option<Sender<Infallible>>,
}

impl Service {
    fn new(bluez: Bluez) -> Service {
        let service = Service {
            bluez,
            jobs: FuturesUnordered::new(),
            finished: None,
            early: Some(Vec::new()),
            pairing: None,
        };
        service.attach();
        service
    }

    fn attach(&self) {
        let bluez = self.bluez.clone();
        self.start(async move { Done::Attached(bluez.attach().await) });
    }

    fn start(&self, job: impl Future<Output = Done> + 'static) {
        self.jobs.push(Box::pin(job));
    }

    /// The end of a job, or none when one has just come: the signals BlueZ sent before it are
    /// then in the queue, and are to be read first.
    async fn next_done(&mut self) -> Option<Done> {
        if self.finished.is_none() {
            self.finished = self.jobs.next().await;
            if self.finished.is_none() {
                future::pending::<()>().await;
            }
            return None;
        }
        self.finished.take()
    }

    fn carry_out(&mut self, effect: Effect, report: &impl Fn(Event)) {
        let bluez = self.bluez.clone();
        match effect {
            Effect::Report(event) => report(event),
            Effect::StartSearch { serial, adapter } => self.start(async move {
                Done::SearchStarted(serial, bluez.start_search(&adapter).await)
            }),
            Effect::StopSearch { serial, adapter } => self.start(async move {
                bluez.stop_search(&adapter).await;
                Done::SearchStopped(serial)
            }),
            Effect::Set {
                adapter,
                switch,
                on,
            } => self.start(async move {
                let result = bluez.set_switch(&adapter, switch, on).await;
                Done::SwitchSet(adapter, switch, on, result)
            }),
            Effect::Pair {
                serial,
                device,
                trust,
            } => {
                let (cancel, cancelled) = async_channel::bounded(1);
                self.pairing = Some(cancel);
                self.start(async move {
                    Done::Paired(serial, bluez.pair(&device, trust, cancelled).await)
                });
            }
            Effect::CancelPairing => self.pairing = None,
            Effect::Trust { device } => self.start(async move {
                let result = bluez.trust(&device).await;
                Done::Trusted(device, result)
            }),
            Effect::Remove { device, removal } => self.start(async move {
                let result = bluez.remove(&device).await;
                Done::Removed(removal, result)
            }),
        }
    }

    fn done(&mut self, done: Done, state: &mut State, now: Instant) {
        match done {
            Done::Attached(Ok(objects)) => {
                info!("following BlueZ");
                state.attach(objects, now);
                for signal in self.early.take().into_iter().flatten() {
                    state.signal(signal, now);
                }
            }
            Done::Attached(Err(error)) => {
                warn!(%error, "BlueZ does not answer");
                self.start(async {
                    Timer::after(RECONNECT_AFTER).await;
                    Done::AttachAgain
                });
            }
            Done::AttachAgain => {
                self.early = Some(Vec::new());
                self.attach();
            }
            Done::SearchStarted(serial, result) => state.search_started(serial, result, now),
            Done::SearchStopped(serial) => state.search_stopped(serial, now),
            Done::SwitchSet(adapter, switch, on, result) => {
                state.switch_set(adapter, switch, on, result, now);
            }
            Done::Paired(serial, result) => state.paired(serial, result, now),
            Done::Trusted(device, result) => state.trusted(&device, result, now),
            Done::Removed(removal, result) => state.removed(removal, result, now),
        }
    }
}

/// Serves until the bus connection or the commands end; `following` runs once BlueZ can be
/// followed. Everything asked of BlueZ runs beside the signals, whose queue must keep moving.
async fn follow(
    bus: &Connection,
    delays: Delays,
    state: &mut State,
    commands: &Receiver<Command>,
    report: &impl Fn(Event),
    following: impl FnOnce(),
) -> zbus::Result<Ended> {
    let (calls, asked) = async_channel::unbounded();
    bus.object_server()
        .at(agent::PATH, Agent::new(calls))
        .await?;
    let daemon = DBusProxy::new(bus).await?;
    let owners = daemon
        .receive_name_owner_changed_with_args(&[(0, bluez::DESTINATION)])
        .await?;
    let signals = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(bluez::DESTINATION)
        .build()?;
    let signals = MessageStream::for_match_rule(signals, bus, Some(SIGNAL_QUEUE)).await?;
    let owner = bluez::within(bluez::CALL_TIMEOUT, async {
        Ok(daemon
            .get_name_owner(BusName::try_from(bluez::DESTINATION)?)
            .await
            .ok())
    })
    .await?;
    following();

    let ended = |ended| stream::once(future::ready(Input::Ended(ended)));
    // In this order when several are ready: a new owner comes before its signals.
    let mut inputs = stream::select_all([
        owners
            .filter_map(|change| {
                future::ready(change.args().ok().map(|args| {
                    let owner = args.new_owner().as_ref();
                    Input::Owner(owner.map(|owner| owner.to_owned().into()))
                }))
            })
            .boxed_local(),
        signals
            .filter_map(|message| future::ready(message.ok()))
            .filter_map(|message| future::ready(Signal::read(&message).map(Input::Signal)))
            .chain(ended(Ended::Bus))
            .boxed_local(),
        asked.map(Input::Agent).boxed_local(),
        commands
            .clone()
            .map(Input::Command)
            .chain(ended(Ended::Commands))
            .boxed_local(),
    ]);

    let mut service = None;
    set_owner(&mut service, owner, bus, delays, state);
    loop {
        for effect in state.take_effects() {
            match (&mut service, effect) {
                (Some(service), effect) => service.carry_out(effect, report),
                (None, Effect::Report(event)) => report(event),
                (None, _) => {}
            }
        }
        let job = async {
            match &mut service {
                Some(service) => service.next_done().await,
                None => future::pending().await,
            }
        };
        let wake = async {
            match state.wake() {
                Some(at) => Timer::at(at).await,
                None => future::pending().await,
            }
        };
        // The inputs are looked at first.
        let next = match future::select(inputs.next(), pin!(future::select(pin!(job), pin!(wake))))
            .await
        {
            Either::Left((input, _)) => Either::Left(input),
            Either::Right((Either::Left((done, _)), _)) => Either::Right(done),
            Either::Right((Either::Right(_), _)) => Either::Right(None),
        };
        let now = Instant::now();
        match next {
            Either::Left(None) => return Ok(Ended::Bus),
            Either::Left(Some(Input::Ended(ended))) => return Ok(ended),
            Either::Left(Some(Input::Command(command))) => state.command(command, now),
            Either::Left(Some(Input::Agent(call))) => state.agent(call, now),
            Either::Left(Some(Input::Owner(owner))) => {
                set_owner(&mut service, owner, bus, delays, state);
            }
            Either::Left(Some(Input::Signal(signal))) => match &mut service {
                Some(service) if signal.sender == *service.bluez.owner() => {
                    match &mut service.early {
                        Some(early) => early.push(signal),
                        None => state.signal(signal, now),
                    }
                }
                _ => {}
            },
            Either::Right(Some(done)) => {
                if let Some(service) = &mut service {
                    service.done(done, state, now);
                }
            }
            Either::Right(None) => state.tick(now),
        }
    }
}

/// Starts anew with the BlueZ that `owner` is, if any.
fn set_owner(
    service: &mut Option<Service>,
    owner: Option<OwnedUniqueName>,
    bus: &Connection,
    delays: Delays,
    state: &mut State,
) {
    if owner.is_some() && owner.as_ref() == service.as_ref().map(|service| service.bluez.owner()) {
        return;
    }
    state.detach(Instant::now());
    *service = owner.map(|owner| Service::new(Bluez::new(bus.clone(), owner, delays.connect)));
}
