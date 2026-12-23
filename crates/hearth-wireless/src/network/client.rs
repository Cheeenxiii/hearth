//! The client's loop: signals, commands, scans and reports.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::future;
use std::io;
use std::pin::{Pin, pin};
use std::task::Poll;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use async_io::Timer;
use futures_util::future::{Either, select};
use futures_util::stream::FuturesUnordered;
use futures_util::{FutureExt, StreamExt};
use tracing::{error, info};
use zbus::connection::Builder;
use zbus::fdo::{self, DBusProxy, NameOwnerChangedStream};
use zbus::names::{BusName, OwnedUniqueName, WellKnownName};
use zbus::{Connection, Message, MessageStream, OwnedObjectPath};

use super::bus::{self, NetworkManager};
use super::model::{Limits, Model};
use super::profile::Purpose;
use super::state::{Command, Event, Refusal, State};

/// The longest wait for the bus, and for the answer to a call.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// Between two attempts to reach the bus.
const RECONNECT_AFTER: Duration = Duration::from_secs(1);
/// Between two attempts to start NetworkManager.
const START_EVERY: Duration = Duration::from_secs(60);
/// How long changes are gathered before they are reported: they come in bursts.
const REPORT_AFTER: Duration = Duration::from_millis(100);
/// Between two scans while the page of the networks is open.
const SCAN_EVERY: Duration = Duration::from_secs(15);
const LIMITS: Limits = Limits {
    join: Duration::from_secs(60),
    results: Duration::from_secs(1),
};

/// Follows NetworkManager and serves `commands`, one after the other, until their channel
/// closes. NetworkManager is started if it does not run; it may be absent or restart.
pub async fn serve(commands: Receiver<Command>, report: impl Fn(Event)) {
    serve_through(system, SCAN_EVERY, LIMITS, commands, report).await;
}

async fn system() -> zbus::Result<Connection> {
    let bus = pin!(Builder::system().method_timeout(CALL_TIMEOUT).build());
    match select(bus, Timer::after(CALL_TIMEOUT)).await {
        Either::Left((bus, _)) => bus,
        Either::Right(_) => Err(io::Error::from(io::ErrorKind::TimedOut).into()),
    }
}

pub(super) async fn serve_through(
    connect: impl AsyncFn() -> zbus::Result<Connection>,
    scan_every: Duration,
    limits: Limits,
    commands: Receiver<Command>,
    report: impl Fn(Event),
) {
    let mut client = Client {
        commands,
        report,
        reported: None,
        scan_every,
        limits,
        scanning: false,
        performing: None,
        queued: VecDeque::new(),
        lost: false,
    };
    loop {
        let result = match connect().await {
            Ok(bus) => client.follow(&bus).await,
            Err(error) => Err(error),
        };
        let Err(error) = result else {
            return;
        };
        if !std::mem::replace(&mut client.lost, true) {
            error!(%error, "cannot follow NetworkManager");
        }
        client.stop();
        if client.idle(Timer::after(RECONNECT_AFTER)).await.is_none() {
            return;
        }
    }
}

/// The owner of NetworkManager's name, `None` while it does not run.
type Owner = Option<OwnedUniqueName>;

/// The work that goes on beside the loop.
enum Done {
    Read(OwnedObjectPath, Option<Purpose>),
    Performed(Result<Option<OwnedObjectPath>, Refusal>),
    /// A scan or a task, whose effects come as signals.
    Other,
}

type Job = Pin<Box<dyn Future<Output = Done> + Send>>;

/// What the loop wakes up for.
enum Wake {
    /// The bus is gone.
    Lost(zbus::Error),
    /// NetworkManager stopped or restarted.
    Owner(Owner),
    Signal(Message),
    Done(Done),
    Report,
    /// The model has something to do.
    Model,
    Scan,
    Command(Option<Command>),
}

/// Asks the bus to start NetworkManager until it does: nothing else does, so that no boot waits
/// for it. Never ends: the owner of the name tells when it runs.
async fn start(daemon: &DBusProxy<'_>, name: &WellKnownName<'_>) -> Infallible {
    let mut failed = false;
    loop {
        match daemon.start_service_by_name(name.clone(), 0).await {
            Ok(_) => future::pending().await,
            Err(error) if !failed => {
                error!(%error, "cannot start NetworkManager");
                failed = true;
            }
            Err(_) => {}
        }
        Timer::after(START_EVERY).await;
    }
}

struct Client<R> {
    commands: Receiver<Command>,
    report: R,
    /// The state last reported.
    reported: Option<Option<State>>,
    scan_every: Duration,
    limits: Limits,
    /// The page of the networks is open.
    scanning: bool,
    /// The command that NetworkManager has not answered yet.
    performing: Option<Command>,
    /// Commands already read from the channel, to be planned before those still in it.
    queued: VecDeque<Command>,
    /// NetworkManager cannot be followed, and the log says so.
    lost: bool,
}

impl<R: Fn(Event)> Client<R> {
    fn report(&mut self, state: Option<State>) {
        if self.reported.as_ref() != Some(&state) {
            (self.report)(Event::State(state.clone()));
            self.reported = Some(state);
        }
    }

    /// Takes in that NetworkManager is gone.
    fn stop(&mut self) {
        if let Some(command) = self.performing.take() {
            self.refuse(command, Refusal::Unavailable);
        }
        while let Some(command) = self.queued.pop_front() {
            self.turn_down(command);
        }
        self.report(None);
    }

    /// Tells that `command` was not carried out, unless it is a join that the player has
    /// cancelled since: its answer could be taken for that of the next one.
    fn refuse(&mut self, command: Command, refusal: Refusal) {
        while let Ok(next) = self.commands.try_recv() {
            self.queued.push_back(next);
        }
        let cancelled =
            matches!(command, Command::Join { .. }) && self.queued.contains(&Command::CancelJoin);
        if !cancelled {
            (self.report)(Event::Refused(command, refusal));
        }
    }

    /// Answers a command while NetworkManager does not run.
    fn turn_down(&mut self, command: Command) {
        match command {
            Command::Scan(on) => self.scanning = on,
            command => (self.report)(Event::Refused(command, Refusal::Unavailable)),
        }
    }

    /// Turns commands down until `wait` ends; `None` once their channel is closed.
    async fn idle<T>(&mut self, wait: impl Future<Output = T>) -> Option<T> {
        let mut wait = pin!(wait);
        loop {
            let command = pin!(self.commands.recv());
            match select(&mut wait, command).await {
                Either::Left((output, _)) => return Some(output),
                Either::Right((Err(_), _)) => return None,
                Either::Right((Ok(command), _)) => self.turn_down(command),
            }
        }
    }

    /// Follows NetworkManager from one run to the next, until the channel of the commands
    /// closes.
    async fn follow(&mut self, bus: &Connection) -> zbus::Result<()> {
        let daemon = DBusProxy::new(bus).await?;
        let mut owners = daemon
            .receive_name_owner_changed_with_args(&[(0, bus::NAME)])
            .await?;
        let name = WellKnownName::from_static_str(bus::NAME)?;
        let mut owner = match daemon.get_name_owner(BusName::from(name.clone())).await {
            Ok(owner) => Some(owner),
            Err(fdo::Error::NameHasNoOwner(_)) => None,
            Err(error) => return Err(error.into()),
        };
        loop {
            info!(running = owner.is_some(), "NetworkManager");
            let next = match owner {
                Some(owner) => {
                    let manager = NetworkManager::new(bus.clone(), owner);
                    self.follow_run(&manager, &mut owners).await?
                }
                None => {
                    self.lost = false;
                    self.report(None);
                    let start = pin!(start(&daemon, &name));
                    match self.idle(select(owners.next(), start)).await {
                        Some(Either::Left((next, _))) => Some(next_owner(next)?),
                        None => None,
                    }
                }
            };
            match next {
                Some(next) => owner = next,
                None => return Ok(()),
            }
        }
    }

    /// Follows one run of NetworkManager; gives the next owner of its name, or `None` once the
    /// channel of the commands is closed.
    async fn follow_run(
        &mut self,
        manager: &NetworkManager,
        owners: &mut NameOwnerChangedStream,
    ) -> zbus::Result<Option<Owner>> {
        let mut signals = manager.signals().await?;
        // The signals that come in the meantime are read after: they lead to the same state.
        let mut model = Model::new(manager.objects().await?, self.limits);
        let mut jobs = FuturesUnordered::<Job>::new();
        let mut report_at = Some(Instant::now());
        let mut scan_at = self.scanning.then(Instant::now);
        loop {
            for path in model.profiles_to_read() {
                let manager = manager.clone();
                jobs.push(Box::pin(async move {
                    let purpose = manager.purpose(&path).await;
                    Done::Read(path, purpose)
                }));
            }
            for task in model.take_tasks(Instant::now()) {
                let manager = manager.clone();
                jobs.push(Box::pin(async move {
                    manager.carry_out(&task).await;
                    Done::Other
                }));
            }
            if let Some((ssid, network)) = model.take_found() {
                // The state first, so that it tells what is known of the network.
                self.report(Some(model.state()));
                (self.report)(Event::Found { ssid, network });
            }
            let complete = model.is_complete();
            let ready = complete && self.performing.is_none();
            let wake = match self.queued.pop_front_if(|_| ready) {
                Some(command) => Wake::Command(Some(command)),
                None => {
                    wake(
                        owners,
                        &mut signals,
                        &mut jobs,
                        report_at.filter(|_| complete),
                        model.wake(),
                        scan_at,
                        ready.then_some(&self.commands),
                    )
                    .await
                }
            };
            let mut take_in = |signal: &Message| {
                if let Some(change) = bus::read_signal(signal) {
                    model.apply(change);
                    report_at.get_or_insert_with(|| Instant::now() + REPORT_AFTER);
                }
            };
            if matches!(wake, Wake::Done(_)) {
                // An answer is read in the light of the signals sent before it, which are all
                // queued by now.
                while let Some(Some(Ok(signal))) = signals.next().now_or_never() {
                    take_in(&signal);
                }
            }
            match wake {
                Wake::Lost(error) => return Err(error),
                Wake::Owner(next) => {
                    self.stop();
                    return Ok(Some(next));
                }
                Wake::Signal(signal) => take_in(&signal),
                Wake::Report => {
                    self.lost = false;
                    report_at = None;
                    self.report(Some(model.state()));
                }
                Wake::Model => {
                    report_at.get_or_insert_with(Instant::now);
                }
                Wake::Scan => {
                    scan_at = Some(Instant::now() + self.scan_every);
                    if let Some(device) = model.idle_scanner().cloned() {
                        let manager = manager.clone();
                        jobs.push(Box::pin(async move {
                            manager.scan(&device, None).await;
                            Done::Other
                        }));
                    }
                }
                Wake::Command(None) => return Ok(None),
                Wake::Command(Some(Command::Scan(on))) => {
                    self.scanning = on;
                    scan_at = on.then(Instant::now);
                }
                Wake::Command(Some(command)) => {
                    match model.plan(&command, Instant::now()) {
                        Ok(Some(call)) => {
                            self.performing = Some(command);
                            let manager = manager.clone();
                            jobs.push(Box::pin(async move {
                                Done::Performed(manager.perform(call).await)
                            }));
                        }
                        Ok(None) => {}
                        Err(refusal) => (self.report)(Event::Refused(command, refusal)),
                    }
                    // At once, so that a join always shows before its outcome.
                    self.report(Some(model.state()));
                }
                Wake::Done(Done::Read(path, purpose)) => model.profile_read(&path, purpose),
                Wake::Done(Done::Performed(result)) => {
                    let command = self.performing.take();
                    match (result, command) {
                        (Ok(Some(active)), _) => model.join_accepted(active),
                        (Err(refusal), Some(command)) => {
                            model.refused(&command);
                            self.refuse(command, refusal);
                        }
                        _ => {}
                    }
                    report_at.get_or_insert_with(Instant::now);
                }
                Wake::Done(Done::Other) => {}
            }
        }
    }
}

fn closed() -> zbus::Error {
    io::Error::from(io::ErrorKind::ConnectionReset).into()
}

fn next_owner(change: Option<fdo::NameOwnerChanged>) -> zbus::Result<Owner> {
    let change = change.ok_or_else(closed)?;
    let args = change.args()?;
    Ok(args
        .new_owner()
        .as_ref()
        .map(|owner| owner.to_owned().into()))
}

/// Waits for the first of these. Commands come last: they are planned from all that is known.
async fn wake(
    owners: &mut NameOwnerChangedStream,
    signals: &mut MessageStream,
    jobs: &mut FuturesUnordered<Job>,
    report_at: Option<Instant>,
    model_at: Option<Instant>,
    scan_at: Option<Instant>,
    commands: Option<&Receiver<Command>>,
) -> Wake {
    let mut report = report_at.map(Timer::at);
    let mut model = model_at.map(Timer::at);
    let mut scan = scan_at.map(Timer::at);
    let mut command = pin!(async {
        match commands {
            Some(commands) => commands.recv().await.ok(),
            None => future::pending().await,
        }
    });
    future::poll_fn(|cx| {
        if let Poll::Ready(change) = owners.poll_next_unpin(cx) {
            return Poll::Ready(match next_owner(change) {
                Ok(owner) => Wake::Owner(owner),
                Err(error) => Wake::Lost(error),
            });
        }
        if let Poll::Ready(signal) = signals.poll_next_unpin(cx) {
            return Poll::Ready(match signal.unwrap_or_else(|| Err(closed())) {
                Ok(signal) => Wake::Signal(signal),
                Err(error) => Wake::Lost(error),
            });
        }
        if let Poll::Ready(Some(done)) = jobs.poll_next_unpin(cx) {
            return Poll::Ready(Wake::Done(done));
        }
        if let Some(timer) = &mut report
            && timer.poll_unpin(cx).is_ready()
        {
            return Poll::Ready(Wake::Report);
        }
        if let Some(timer) = &mut model
            && timer.poll_unpin(cx).is_ready()
        {
            return Poll::Ready(Wake::Model);
        }
        if let Some(timer) = &mut scan
            && timer.poll_unpin(cx).is_ready()
        {
            return Poll::Ready(Wake::Scan);
        }
        command.as_mut().poll(cx).map(Wake::Command)
    })
    .await
}
