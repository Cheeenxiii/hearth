//! The engine's main thread: the programs of a game, from the preparation of
//! their environment to their end, and its control.

use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use calloop::generic::Generic;
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction};
use hearth_engine::control::{Command, Request};
use hearth_engine::unit::{cache_directory, extend_start, notify_stopping, runtime_directory};
use hearth_engine::{ControllerHints, PictureSettings, SaveError};
use hearth_program::child::spawn;
use hearth_program::layers::{Directory, Saves, Scratch};
use hearth_program::{Exit, Failure, Session, StatusContext as _, namespace};
use rustix::process::{WaitOptions, waitpid};

use crate::compositor::{Compositor, Size};
use crate::crash::Reports;
use crate::display::{Console, Display, STRETCH};
use crate::environment::{Environment, Preparation};
use crate::gpu::Usage;
use crate::layers::{Content, Layers, PLAYER_LAYERS};
use crate::proton::{Proton, Server, ServerWatch};
use crate::registry::{Changes, settle_player};
use crate::{Run, Vulkan};

/// Time Proton may take to prepare the environment, beyond the unit's
/// `TimeoutStartSec=`. It takes seconds; a slow storage has room.
const PREPARATION_TIMEOUT: Duration = Duration::from_secs(300);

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
    session: Session,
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
    let display = compositor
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
        let (stage, child, layers) = game.start()?;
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
        session: Session::new(
            requests,
            PictureSettings::default(),
            run.vibration,
            ControllerHints::default(),
        ),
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
                app.reports.collect(app.session.play_time());
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| e.error)
        .status(Exit::FAILURE)?;
    handle
        .insert_source(
            Timer::from_duration(Session::SYNC_INTERVAL),
            |_, (), app| {
                app.session.sync(&app.game.saves);
                TimeoutAction::ToDuration(Session::SYNC_INTERVAL)
            },
        )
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
        let saves = Saves::open(&run.save_dir, PLAYER_LAYERS).status(Exit::SaveFailed.status())?;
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
    fn start(&self) -> Result<(Stage, Child, Layers), Failure> {
        let content = if self.installed {
            Content::Setup(&self.content_dir)
        } else {
            Content::Files(&self.content_dir)
        };
        let mount = || {
            if self.installed {
                settle_player(&self.saves, &Changes::of_game(&self.content_dir)?)?;
            }
            Layers::mount(
                &self.environment,
                content,
                &self.saves,
                &self.scratch,
                &self.cache,
            )
        };
        let layers = mount().map_err(|error| Failure {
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
        self.session.listen()?;
        if let Some(display) = &mut self.display {
            display.started();
        }
        self.session.started();
        Ok(())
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
                let (stage, child, layers) = self.game.start()?;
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
                let play_time = self.session.play_time();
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
                    .insert_source(Timer::from_duration(Session::STOP_TIMEOUT), |_, (), app| {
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
        if self.session.is_running()
            && let Err(error) = self.compositor.count_frames()
        {
            tracing::warn!("cannot ask the compositor for the game's pictures: {error:#}");
        }
    }

    fn measured(&mut self, frames: u32) {
        if !self.session.is_running() {
            return;
        }
        let (Some(display), Some(real)) = (&mut self.display, self.compositor.display()) else {
            return;
        };
        let usage = Usage::read(Path::new("/proc"));
        if let Some(speed) = display.measured(real, frames, usage, Instant::now()) {
            self.session.set_speed(speed);
        }
    }

    /// Obeys a control request. Once the engine is exiting, none is answered:
    /// a pause must not report success while the game ends.
    fn control(&mut self, request: Request) {
        if self.exit.is_some() {
            return;
        }
        if let Some(display) = &mut self.display {
            match request.command() {
                Command::Pause => display.paused(),
                Command::Resume => display.resumed(Instant::now()),
                Command::ConsoleBusy(busy) => display.set_console_busy(busy),
                _ => {}
            }
        }
        self.session.answer(request, &self.game.saves);
    }

    /// Leaves the player's files on the storage and nothing in the cache.
    fn finish(mut self) -> Result<Exit, Failure> {
        self.session.sync(&self.game.saves);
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
        Ok(self.session.end(exit))
    }
}

fn succeeded(status: ExitStatus, failure: &'static str) -> Result<(), Failure> {
    if status.success() {
        return Ok(());
    }
    Err(anyhow::anyhow!("{failure}: {status}")).status(Exit::FAILURE)
}
