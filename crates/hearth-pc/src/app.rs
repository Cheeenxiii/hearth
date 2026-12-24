//! The engine's main thread: the programs of a game, from the preparation of
//! their environment to their end, and its control.

use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use calloop::channel::Sender;
use calloop::generic::Generic;
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction};
use hearth_engine::control::{self, Control, Publisher, Request, State, Status};
use hearth_engine::unit::{
    cache_directory, control_socket_path, extend_start, notify_ready, notify_stopping,
    runtime_directory,
};
use hearth_engine::{DiscStatus, PictureSettings, SaveError};
use rustix::process::{WaitOptions, waitpid};

use crate::child::spawn;
use crate::compositor::{Compositor, Size};
use crate::crash::Reports;
use crate::display::{Console, Display, STRETCH};
use crate::environment::{Environment, Preparation};
use crate::gpu::Usage;
use crate::layers::{Content, Directory, Layers, Saves, Scratch};
use crate::proton::{Proton, Server, ServerWatch};
use crate::{Run, Vulkan, namespace};

/// How often the player's files are synced while the game runs.
const SYNC_INTERVAL: Duration = Duration::from_secs(5);

/// Time the Windows programs have to end once told to, within the unit's
/// `TimeoutStopSec=`.
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

/// Time Proton may take to prepare the environment, beyond the unit's
/// `TimeoutStartSec=`. It takes seconds; a slow storage has room.
const PREPARATION_TIMEOUT: Duration = Duration::from_secs(300);

/// How the process ends; the statuses of `protocols/engine-manifest.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The player closed the game, or the game ended by itself.
    Ended,
    /// The compositor is gone.
    WaylandLost,
    /// The game ended and its files may not be on the storage.
    SaveFailed,
    /// A crash ended the game.
    Crashed,
}

impl Exit {
    pub const FAILURE: u8 = 1;
    pub const CONTENT: u8 = 2;

    pub fn status(self) -> u8 {
        match self {
            Exit::Ended => 0,
            Exit::Crashed => 3,
            Exit::WaylandLost => 6,
            Exit::SaveFailed => 7,
        }
    }
}

/// A failure, with the exit status that tells the shell what happened.
#[derive(Debug)]
pub struct Failure {
    pub status: u8,
    pub error: anyhow::Error,
}

pub trait StatusContext<T> {
    fn status(self, status: u8) -> Result<T, Failure>;
}

impl<T, E: Into<anyhow::Error>> StatusContext<T> for Result<T, E> {
    fn status(self, status: u8) -> Result<T, Failure> {
        self.map_err(|error| Failure {
            status,
            error: error.into(),
        })
    }
}

/// What the child process of the moment does.
#[derive(Debug)]
enum Stage {
    /// Proton prepares the environment.
    Preparing(Preparation),
    /// The registry of the new environment is being written.
    Settling(Preparation),
    /// Proton's script runs the game's first program.
    Playing(ServerWatch),
    /// That program has ended; others may be left.
    Emptying,
    /// The programs were told to end.
    Stopping,
}

/// Where the game's files are, and what they are run with.
struct Game {
    proton: Proton,
    environment: Environment,
    program: PathBuf,
    content_dir: PathBuf,
    installed: bool,
    cache: PathBuf,
    /// The same directory, still in reach once the layers hide it.
    open_cache: Directory,
    saves: Saves,
    scratch: Scratch,
}

struct App {
    game: Game,
    compositor: Compositor,
    /// The size of display offered to the game. None without a display.
    display: Option<Display>,
    /// Mounted once the environment is there.
    layers: Option<Layers>,
    stage: Stage,
    child: Child,
    /// How the engine ends, once it does.
    exit: Option<Result<Exit, Failure>>,
    status: Status,
    /// Since when the game has been running, `None` while paused.
    running_since: Option<Instant>,
    /// The control socket, from the start of the game on.
    control: Option<(Control, Publisher)>,
    requests: Sender<Request>,
    reports: Reports,
    signal: LoopSignal,
    handle: LoopHandle<'static, App>,
}

pub fn run(run: &Run) -> Result<Exit, Failure> {
    // While the process has a single thread.
    namespace::enter().status(Exit::FAILURE)?;
    let mut event_loop: EventLoop<'static, App> = EventLoop::try_new().status(Exit::FAILURE)?;
    // Blocks the signals before any other thread starts, so that every thread
    // inherits the mask. As PID 1 of the unit, SIGTERM has no default action.
    let signals =
        Signals::new(&[Signal::SIGTERM, Signal::SIGINT, Signal::SIGCHLD]).status(Exit::FAILURE)?;

    tracing::info!(content = %run.content.display(), "starting");
    let mut compositor = Compositor::connect().status(Exit::WaylandLost.status())?;
    let readable = compositor.readable().status(Exit::FAILURE)?;
    let reports = Reports::listen().status(Exit::FAILURE)?;
    let reported = reports.socket().status(Exit::FAILURE)?;
    let game = Game::new(run)?;
    let mut display = compositor
        .display()
        .map(|display| game.choose_display(run, display))
        .transpose()
        .status(Exit::FAILURE)?;
    if let Some(height) = display.as_ref().and_then(Display::offered) {
        compositor
            .offer(height)
            .status(Exit::WaylandLost.status())?;
    }
    let (requests, receiver) = calloop::channel::channel();
    let handle = event_loop.handle();
    let (stage, child, layers) = if game.environment.is_prepared() {
        let (stage, child, layers) = game.start(display.as_mut())?;
        (stage, child, Some(layers))
    } else {
        let (stage, child) = game.prepare().status(Exit::FAILURE)?;
        (stage, child, None)
    };
    let mut app = App {
        game,
        compositor,
        display,
        layers,
        stage,
        child,
        exit: None,
        status: Status {
            state: State::Running,
            play_time: Duration::ZERO,
            save_error: None,
            picture: PictureSettings::default(),
            vibration: run.vibration,
            discs: DiscStatus::default(),
            speed: None,
            console_busy: false,
        },
        running_since: None,
        control: None,
        requests,
        reports,
        signal: event_loop.get_signal(),
        handle: handle.clone(),
    };
    if app.layers.is_some() {
        app.started().status(Exit::FAILURE)?;
    }

    handle
        .insert_source(signals, |event, (), app| match event.signal() {
            Signal::SIGCHLD => app.reap(),
            signal => {
                tracing::info!(?signal, "stopping");
                app.stop(Exit::Ended);
            }
        })
        .map_err(|e| e.error)
        .status(Exit::FAILURE)?;
    handle
        .insert_source(receiver, |event, (), app| {
            if let calloop::channel::Event::Msg(request) = event {
                app.control(request);
            }
        })
        .map_err(|e| e.error)
        .status(Exit::FAILURE)?;
    handle
        .insert_source(
            Generic::new(readable, Interest::READ, Mode::Level),
            |_, _, app| Ok(app.compositor_readable()),
        )
        .map_err(|e| e.error)
        .status(Exit::FAILURE)?;
    handle
        .insert_source(
            Generic::new(reported, Interest::READ, Mode::Level),
            |_, _, app| {
                app.reports.collect(app.play_time());
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| e.error)
        .status(Exit::FAILURE)?;
    handle
        .insert_source(Timer::from_duration(SYNC_INTERVAL), |_, (), app| {
            app.sync();
            TimeoutAction::ToDuration(SYNC_INTERVAL)
        })
        .map_err(|e| e.error)
        .status(Exit::FAILURE)?;
    handle
        .insert_source(Timer::from_duration(STRETCH), |_, (), app| {
            app.measure();
            TimeoutAction::ToDuration(STRETCH)
        })
        .map_err(|e| e.error)
        .status(Exit::FAILURE)?;
    // A child that ended before the loop watched for it.
    app.reap();

    if app.exit.is_none() {
        event_loop
            .run(None, &mut app, |_| {})
            .context("the event loop failed")
            .status(Exit::FAILURE)?;
    }
    notify_stopping();
    app.finish()
}

impl Game {
    fn new(run: &Run) -> Result<Game, Failure> {
        let saves = Saves::open(&run.save_dir).status(Exit::SaveFailed.status())?;
        let cache = cache_directory()
            .context("CACHE_DIRECTORY is not set")
            .status(Exit::FAILURE)?;
        let open_cache = Directory::open(&cache).status(Exit::FAILURE)?;
        let unit = runtime_directory().status(Exit::FAILURE)?;
        let name = unit
            .file_name()
            .and_then(|name| name.to_str())
            .context("RUNTIME_DIRECTORY has no name")
            .status(Exit::FAILURE)?;
        let scratch = Scratch::create(&cache, name).status(Exit::FAILURE)?;
        let proton = match run.vulkan {
            Vulkan::False => Proton::new(&run.proton).without_vulkan(),
            Vulkan::True | Vulkan::Unknown => Proton::new(&run.proton),
        };
        let environment = Environment::of(&proton, &cache).status(Exit::FAILURE)?;
        Ok(Game {
            proton,
            environment,
            program: run.content.clone(),
            content_dir: run.content_dir.clone(),
            installed: run.installed,
            cache,
            open_cache,
            saves,
            scratch,
        })
    }

    /// Chooses the size of display that the game is offered on `display`.
    fn choose_display(&self, run: &Run, display: Size) -> anyhow::Result<Display> {
        let console = Console {
            display,
            gpu: run.gpu.clone(),
            gpu_power: run.gpu_power,
            pixel_power: run.pixel_power,
            proton: self.proton.version()?,
            cache: &self.open_cache.path(),
        };
        Ok(Display::choose(&console, &self.program))
    }

    /// Has Proton prepare the environment.
    fn prepare(&self) -> anyhow::Result<(Stage, Child)> {
        extend_start(PREPARATION_TIMEOUT);
        let preparation = Preparation::new(self.scratch.path(), &std::env::current_exe()?)?;
        let child = spawn(&mut preparation.prepare(&self.proton))?;
        tracing::info!("preparing the environment");
        Ok((Stage::Preparing(preparation), child))
    }

    /// Mounts the layers and starts the game's program, in its own directory.
    fn start(&self, display: Option<&mut Display>) -> Result<(Stage, Child, Layers), Failure> {
        let content = if self.installed {
            Content::Setup(&self.content_dir)
        } else {
            Content::Files(&self.content_dir)
        };
        let layers = Layers::mount(
            &self.environment,
            content,
            &self.saves,
            &self.scratch,
            &self.cache,
        )
        .map_err(|error| Failure {
            status: match SaveError::of(&error) {
                SaveError::NoSpace => Exit::SaveFailed.status(),
                SaveError::Failed => Exit::FAILURE,
            },
            error,
        })?;
        let start = || {
            let watch = ServerWatch::new(layers.data())?;
            let program = content.seen(&self.program);
            let directory = program.parent().context("the program has no directory")?;
            if let Some(display) = display {
                display.starting();
            }
            let child = spawn(
                self.proton
                    .run(layers.data())
                    .arg(&program)
                    .current_dir(directory),
            )?;
            anyhow::Ok((Stage::Playing(watch), child))
        };
        let (stage, child) = start().status(Exit::FAILURE)?;
        Ok((stage, child, layers))
    }
}

impl App {
    /// The game's program was started.
    fn started(&mut self) -> anyhow::Result<()> {
        let path = control_socket_path()?;
        self.control = Some(Control::listen(&path, self.status, self.requests.clone())?);
        self.running_since = Some(Instant::now());
        notify_ready();
        tracing::info!("game started");
        Ok(())
    }

    /// Time the game has been running, pauses excluded.
    fn play_time(&self) -> Duration {
        self.status.play_time
            + self
                .running_since
                .map_or(Duration::ZERO, |since| since.elapsed())
    }

    /// Collects every process that has ended: as PID 1 of the unit, the engine
    /// is given those whose parent is gone.
    fn reap(&mut self) {
        while let Ok(Some((pid, status))) = waitpid(None, WaitOptions::NOHANG) {
            if u32::try_from(pid.as_raw_nonzero().get()) == Ok(self.child.id()) {
                let status = std::os::unix::process::ExitStatusExt::from_raw(status.as_raw());
                self.child_ended(status);
            }
        }
    }

    fn child_ended(&mut self, status: ExitStatus) {
        if self.exit.is_some() && !matches!(self.stage, Stage::Stopping) {
            return;
        }
        if let Err(failure) = self.advance(status) {
            self.end(Err(failure));
        }
    }

    /// Goes to the next stage, the child of this one having ended.
    fn advance(&mut self, status: ExitStatus) -> Result<(), Failure> {
        match std::mem::replace(&mut self.stage, Stage::Emptying) {
            Stage::Preparing(preparation) => {
                succeeded(status, "Proton could not prepare the environment")?;
                self.child =
                    spawn(&mut preparation.settle(&self.game.proton)).status(Exit::FAILURE)?;
                self.stage = Stage::Settling(preparation);
            }
            Stage::Settling(preparation) => {
                succeeded(status, "the environment's registry may not be written")?;
                self.game
                    .environment
                    .install(preparation)
                    .status(Exit::FAILURE)?;
                tracing::info!("environment prepared");
                let (stage, child, layers) = self.game.start(self.display.as_mut())?;
                self.layers = Some(layers);
                self.child = child;
                self.stage = stage;
                self.started().status(Exit::FAILURE)?;
            }
            Stage::Playing(mut watch) => {
                if !status.success() && !watch.saw_server().status(Exit::FAILURE)? {
                    succeeded(status, "Proton could not start the game")?;
                }
                tracing::info!(%status, "the game's first program ended");
                self.child = spawn(&mut self.game.proton.server(self.data(), Server::Wait))
                    .status(Exit::FAILURE)?;
            }
            Stage::Emptying => {
                succeeded(status, "cannot tell whether Windows programs are left")?;
                let play_time = self.play_time();
                self.reports.collect(play_time);
                let crashed = self.reports.ended_the_game(play_time);
                self.end(Ok(if crashed { Exit::Crashed } else { Exit::Ended }));
            }
            Stage::Stopping => self.signal.stop(),
        }
        Ok(())
    }

    /// Ends the Windows programs, then the engine with `exit`.
    fn stop(&mut self, exit: Exit) {
        if self.exit.is_some() {
            return;
        }
        self.exit = Some(Ok(exit));
        // Nothing of a player is in an environment being prepared.
        if self.layers.is_none() {
            self.signal.stop();
            return;
        }
        let stopping =
            spawn(&mut self.game.proton.server(self.data(), Server::Kill)).and_then(|child| {
                self.child = child;
                self.stage = Stage::Stopping;
                self.handle
                    .insert_source(Timer::from_duration(STOP_TIMEOUT), |_, (), app| {
                        tracing::warn!("the Windows programs did not end in time");
                        app.signal.stop();
                        TimeoutAction::Drop
                    })
                    .map_err(|e| e.error)
                    .context("cannot set a time limit")
            });
        if let Err(error) = stopping {
            tracing::error!("cannot end the Windows programs: {error:#}");
            self.signal.stop();
        }
    }

    fn end(&mut self, exit: Result<Exit, Failure>) {
        self.exit = Some(exit);
        self.signal.stop();
    }

    fn data(&self) -> &Path {
        self.layers
            .as_ref()
            .map_or(self.game.environment.path(), Layers::data)
    }

    fn compositor_readable(&mut self) -> PostAction {
        match self.compositor.read() {
            Ok(frames) => {
                if let Some(frames) = frames {
                    self.measured(frames);
                }
                PostAction::Continue
            }
            Err(error) => {
                tracing::warn!("the compositor is gone: {error:#}");
                self.stop(Exit::WaylandLost);
                PostAction::Remove
            }
        }
    }

    /// Asks the compositor how many pictures of the game it has shown.
    fn measure(&self) {
        if self.running_since.is_some()
            && let Err(error) = self.compositor.count_frames()
        {
            tracing::warn!("cannot ask the compositor for the game's pictures: {error:#}");
        }
    }

    fn measured(&mut self, frames: u32) {
        let (Some(display), Some(real), Some(_)) = (
            self.display.as_mut(),
            self.compositor.display(),
            self.running_since,
        ) else {
            return;
        };
        let usage = Usage::read(Path::new("/proc"));
        let speed = display.measured(real, frames, usage, Instant::now());
        if speed.is_some() && speed != self.status.speed {
            self.status.speed = speed;
            if let Some((_, publisher)) = &self.control {
                publisher.publish_speed(speed);
            }
        }
    }

    /// Obeys a control request and answers it. Once the engine is exiting,
    /// none is answered: a pause must not report success while the game ends.
    fn control(&mut self, request: Request) {
        if self.exit.is_some() {
            return;
        }
        match request.command() {
            // The shell freezes the unit once the call returns: that is the
            // pause, since Windows has none a game must obey.
            control::Command::Pause => {
                self.sync();
                self.status.play_time = self.play_time();
                self.running_since = None;
                self.status.state = State::Paused;
                if let Some(display) = &mut self.display {
                    display.paused();
                }
                tracing::info!("paused");
            }
            control::Command::Resume => {
                self.running_since.get_or_insert_with(Instant::now);
                self.status.state = State::Running;
                if let Some(display) = &mut self.display {
                    display.resumed(Instant::now());
                }
                tracing::info!("resumed");
            }
            // A Windows game draws its own picture.
            control::Command::Picture(picture) => self.status.picture.picture = picture,
            control::Command::Surround(surround) => self.status.picture.surround = surround,
            control::Command::FillScreen(fill) => self.status.picture.fill_screen = fill,
            control::Command::Vibration(vibration) => self.status.vibration = vibration,
            control::Command::ConsoleBusy(busy) => {
                self.status.console_busy = busy;
                if let Some(display) = &mut self.display {
                    display.set_console_busy(busy);
                }
            }
            // Refused before it gets here: the game has no disc to change.
            control::Command::Disc(_) => {}
        }
        request.reply(self.status);
    }

    /// Puts what the game wrote on the storage. A failure stays reported until
    /// the game ends: a later sync can succeed without the lost data.
    fn sync(&mut self) {
        if let Err(error) = self.game.saves.sync() {
            tracing::error!("{error:#}");
            self.status
                .save_error
                .get_or_insert_with(|| SaveError::of(&error));
            if let Some((_, publisher)) = &self.control {
                publisher.publish_save_error(self.status.save_error);
            }
        }
    }

    /// Leaves the player's files on the storage and nothing in the cache. The
    /// control socket stays open until then, so that a pending call only ends
    /// with the process.
    fn finish(mut self) -> Result<Exit, Failure> {
        self.sync();
        if let Some(layers) = self.layers.take()
            && let Err(error) = layers
                .unmount()
                .and_then(|()| self.game.saves.remove_work())
        {
            tracing::warn!("{error:#}");
        }
        if let Err(error) = self.game.scratch.remove() {
            tracing::warn!("{error:#}");
        }
        // Only what the picture may have caused counts against its size.
        if !matches!(self.exit, Some(Ok(Exit::Crashed | Exit::WaylandLost)))
            && let Some(display) = self.display
        {
            display.end();
        }
        let exit = self.exit.unwrap_or(Ok(Exit::Ended))?;
        let exit = match self.status.save_error {
            Some(_) => Exit::SaveFailed,
            None => exit,
        };
        tracing::info!(?exit, "exiting");
        Ok(exit)
    }
}

fn succeeded(status: ExitStatus, failure: &'static str) -> Result<(), Failure> {
    if status.success() {
        return Ok(());
    }
    Err(anyhow::anyhow!("{failure}: {status}")).status(Exit::FAILURE)
}
