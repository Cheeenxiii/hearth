//! The engine's main thread: the programs of a game, from the preparation of
//! their environment to their end, and its control.

use std::io::{ErrorKind, Read as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use calloop::generic::Generic;
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction};
use hearth_engine::control::{self, Control, Publisher, Request, State, Status};
use hearth_engine::unit::{
    cache_directory, control_socket_path, extend_start, notify_ready, notify_stopping,
    runtime_directory,
};
use hearth_engine::{PictureSettings, SaveError};
use rustix::process::{WaitOptions, waitpid};

use crate::child::spawn;
use crate::environment::{Environment, Preparation};
use crate::layers::{Layers, Saves, Scratch};
use crate::proton::{Proton, Server, server_listens};
use crate::{Run, crash, namespace};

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
    Playing,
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
    cache: PathBuf,
    saves: Saves,
    scratch: Scratch,
}

struct App {
    game: Game,
    /// Mounted once the environment is there.
    layers: Option<Layers>,
    stage: Stage,
    child: Child,
    /// How the engine ends, once it does.
    exit: Option<Result<Exit, Failure>>,
    status: Status,
    /// Since when the game has been running, `None` while paused.
    running_since: Option<Instant>,
    publisher: Publisher,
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
    let compositor = connect_to_compositor().status(Exit::WaylandLost.status())?;
    crash::forget().status(Exit::FAILURE)?;
    let game = Game::new(run)?;
    let (stage, child) = if game.environment.is_prepared() {
        (Stage::Playing, None)
    } else {
        extend_start(PREPARATION_TIMEOUT);
        let program = std::env::current_exe().status(Exit::FAILURE)?;
        let preparation = Preparation::new(game.scratch.path(), &program).status(Exit::FAILURE)?;
        let child = spawn(&mut preparation.prepare(&game.proton)).status(Exit::FAILURE)?;
        tracing::info!("preparing the environment");
        (Stage::Preparing(preparation), Some(child))
    };

    let status = Status {
        state: State::Running,
        play_time: Duration::ZERO,
        save_error: None,
        picture: PictureSettings::default(),
        vibration: run.vibration,
    };
    let (requests, receiver) = calloop::channel::channel();
    let (control, publisher) = control_socket_path()
        .and_then(|path| Control::listen(&path, status, requests))
        .status(Exit::FAILURE)?;
    let handle = event_loop.handle();
    let (layers, child) = match child {
        Some(child) => (None, child),
        None => {
            let (layers, child) = game.start().status(Exit::FAILURE)?;
            (Some(layers), child)
        }
    };
    let mut app = App {
        game,
        layers,
        stage,
        child,
        exit: None,
        status,
        running_since: None,
        publisher,
        signal: event_loop.get_signal(),
        handle: handle.clone(),
    };
    if app.layers.is_some() {
        app.started();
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
            Generic::new(compositor, Interest::READ, Mode::Level),
            |_, compositor, app| Ok(app.compositor_readable(compositor)),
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
    // A child that ended before the loop watched for it.
    app.reap();

    if app.exit.is_none() {
        event_loop
            .run(None, &mut app, |_| {})
            .context("the event loop failed")
            .status(Exit::FAILURE)?;
    }
    notify_stopping();
    // The control socket stays open until the files are on the storage, so a
    // pending call only ends with the process.
    let exit = app.finish();
    drop(control);
    exit
}

impl Game {
    fn new(run: &Run) -> Result<Game, Failure> {
        let saves = Saves::open(&run.save_dir).status(Exit::SaveFailed.status())?;
        let cache = cache_directory()
            .context("CACHE_DIRECTORY is not set")
            .status(Exit::FAILURE)?;
        let unit = runtime_directory().status(Exit::FAILURE)?;
        let name = unit
            .file_name()
            .and_then(|name| name.to_str())
            .context("RUNTIME_DIRECTORY has no name")
            .status(Exit::FAILURE)?;
        let scratch = Scratch::create(&cache, name).status(Exit::FAILURE)?;
        let proton = Proton::new(&run.proton);
        let environment = Environment::of(&proton, &cache).status(Exit::FAILURE)?;
        Ok(Game {
            proton,
            environment,
            program: run.content.clone(),
            content_dir: run.content_dir.clone(),
            cache,
            saves,
            scratch,
        })
    }

    /// Mounts the layers and starts the game's program, in its own directory.
    fn start(&self) -> anyhow::Result<(Layers, Child)> {
        let layers = Layers::mount(
            &self.environment,
            &self.content_dir,
            &self.saves,
            &self.scratch,
            &self.cache,
        )?;
        let directory = self.program.parent().unwrap_or(&self.content_dir);
        let child = spawn(
            self.proton
                .run(layers.data())
                .arg(&self.program)
                .current_dir(directory),
        )?;
        Ok((layers, child))
    }
}

impl App {
    /// The game's program was started.
    fn started(&mut self) {
        self.running_since = Some(Instant::now());
        notify_ready();
        tracing::info!("game started");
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
        if let Err(error) = self.advance(status) {
            self.end(Err(Failure {
                status: Exit::FAILURE,
                error,
            }));
        }
    }

    /// Goes to the next stage, the child of this one having ended.
    fn advance(&mut self, status: ExitStatus) -> anyhow::Result<()> {
        match std::mem::replace(&mut self.stage, Stage::Emptying) {
            Stage::Preparing(preparation) => {
                anyhow::ensure!(
                    status.success(),
                    "Proton could not prepare the environment: {status}"
                );
                self.child = spawn(&mut preparation.settle(&self.game.proton))?;
                self.stage = Stage::Settling(preparation);
            }
            Stage::Settling(preparation) => {
                self.game.environment.install(preparation)?;
                tracing::info!("environment prepared");
                let (layers, child) = self.game.start()?;
                self.layers = Some(layers);
                self.child = child;
                self.stage = Stage::Playing;
                self.started();
            }
            Stage::Playing => {
                let data = self.data();
                // The status is the program's, which may return any value; the
                // script returns 1 for a failure of its own.
                anyhow::ensure!(
                    status.success() || server_listens(data)?,
                    "Proton could not start the game: {status}"
                );
                tracing::info!(%status, "the game's first program ended");
                self.child = spawn(&mut self.game.proton.server(data, Server::Wait))?;
            }
            Stage::Emptying => {
                let exit = if crash::ended_the_game()? {
                    Exit::Crashed
                } else {
                    Exit::Ended
                };
                self.end(Ok(exit));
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

    /// The compositor says nothing to a client that asks nothing: the
    /// connection only tells that it is there.
    fn compositor_readable(&mut self, mut compositor: &UnixStream) -> PostAction {
        let mut ignored = [0; 256];
        match compositor.read(&mut ignored) {
            Ok(length) if length > 0 => PostAction::Continue,
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                PostAction::Continue
            }
            _ => {
                tracing::warn!("the compositor is gone");
                self.stop(Exit::WaylandLost);
                PostAction::Remove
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
                if let Some(since) = self.running_since.take() {
                    self.status.play_time += since.elapsed();
                }
                self.status.state = State::Paused;
                tracing::info!("paused");
            }
            control::Command::Resume => {
                self.running_since.get_or_insert_with(Instant::now);
                self.status.state = State::Running;
                tracing::info!("resumed");
            }
            // A Windows game draws its own picture.
            control::Command::Picture(picture) => self.status.picture.picture = picture,
            control::Command::Surround(surround) => self.status.picture.surround = surround,
            control::Command::FillScreen(fill) => self.status.picture.fill_screen = fill,
            control::Command::Vibration(vibration) => self.status.vibration = vibration,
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
            self.publisher.publish_save_error(self.status.save_error);
        }
    }

    /// Leaves the player's files on the storage and nothing in the cache.
    fn finish(mut self) -> Result<Exit, Failure> {
        self.sync();
        if let Some(layers) = self.layers.take()
            && let Err(error) = layers.unmount(&self.game.saves)
        {
            tracing::warn!("{error:#}");
        }
        if let Err(error) = self.game.scratch.remove() {
            tracing::warn!("{error:#}");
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

/// Connects as a Wayland client that never asks for anything.
fn connect_to_compositor() -> anyhow::Result<UnixStream> {
    let display = std::env::var_os("WAYLAND_DISPLAY").context("WAYLAND_DISPLAY is not set")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    let path = Path::new(&runtime).join(display);
    let stream = UnixStream::connect(&path)
        .with_context(|| format!("cannot connect to {}", path.display()))?;
    stream.set_nonblocking(true)?;
    Ok(stream)
}
