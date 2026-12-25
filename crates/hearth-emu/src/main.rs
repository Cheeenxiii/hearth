//! hearth-emu: Hearth's game host.
//!
//! One process runs one libretro core and one game. It presents frames as a
//! fullscreen Wayland toplevel drawn with OpenGL ES, plays one PipeWire
//! stream, keeps the cartridge save, reads InputPlumber's virtual gamepads
//! and serves `org.hearth.Game1` on a peer-to-peer D-Bus socket.

mod achievements;
mod app;
mod audio;
mod discs;
mod input;
mod levels;
mod libretro;
mod multitap;
mod pacing;
mod save;
mod touch;
mod video;
mod wayland;

use std::ffi::{CString, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use calloop::EventLoop;
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use clap::{ArgAction, Parser};
use hearth_engine::control::{Control, State, Status};
use hearth_engine::levels::{GpuPower, Machine, Memory as Levels};
use hearth_engine::unit::{
    cache_directory, control_socket_path, init_logging, notify_alive, notify_ready,
    notify_stopping, notify_watchdog, runtime_directory,
};
use hearth_engine::{Picture, PictureSettings, Surround};

use crate::achievements::Achievements;
use crate::app::{App, Console, Exit, Host};
use crate::audio::Audio;
use crate::input::{Button, Gamepads, Layout, Position, Side};
use crate::levels::{CONSOLE_SIZE, Level, Shown, Size, Start};
use crate::libretro::{
    Controller, Core, CoreLibrary, Environment, Geometry, Memory, OptionOverride,
};
use crate::multitap::Multitaps;
use crate::save::{Medium, SaveDirectory, SettleOrDeadline, Snapshot};
use crate::touch::{Stylus, TouchScreen};
use crate::video::layout::Rect;
use crate::video::{Cache, Description, Game, Kind, Presentation, SCREENS, Split, frame_period};

/// How long the service manager waits for a sign of life before it kills the
/// game: a crashed game can keep its core in a frame for ever. It is asked for
/// once the game is ready, and does not run while the unit is frozen. The
/// compositor's own is 5 s: a game that waits for one that hangs sees it end
/// first, and writes its save.
const WATCHDOG: Duration = Duration::from_secs(10);
/// Time between two signs of life: a game that hangs just before one still
/// has nearly the whole of [`WATCHDOG`].
const PING_PERIOD: Duration = Duration::from_secs(1);

/// Name of the empty system directory in the unit's runtime directory.
const SYSTEM_DIRECTORY: &str = "system";
/// Engine id when the process does not run in a game unit.
const DEFAULT_ENGINE: &str = "hearth-emu";

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// The libretro core library.
    #[arg(long, value_name = "PATH")]
    core: PathBuf,

    /// System id of the game (`protocols/engine-manifest.md`).
    #[arg(long, value_name = "ID")]
    system: String,

    /// Directory of the game's saves, owned by the engine.
    #[arg(long, value_name = "DIR")]
    save_dir: PathBuf,

    /// Directory of the files the core reads beside its library, in place of an
    /// empty one.
    #[arg(long, value_name = "DIR")]
    system_dir: Option<PathBuf>,

    /// How the game's pixels are drawn.
    #[arg(long, value_enum, default_value_t)]
    picture: Picture,

    /// What fills the screen around the picture.
    #[arg(long, value_enum, default_value_t)]
    surround: Surround,

    /// Stretch the picture to the whole screen.
    #[arg(long, action = ArgAction::Set, default_value_t = false, value_name = "BOOL")]
    fill_screen: bool,

    /// Let the game make controllers vibrate.
    #[arg(long, action = ArgAction::Set, default_value_t = true, value_name = "BOOL")]
    vibration: bool,

    /// A value for one of the core's options, in place of its default; given
    /// again for the same key, the last one wins.
    #[arg(long = "option", value_name = "KEY=VALUE")]
    options: Vec<OptionOverride>,

    /// A size at which the core can draw the game, as a whole number of times the
    /// console's, and the option of the core that sets it; given again for each.
    #[arg(
        long = "level",
        value_name = "SCALE:KEY=VALUE",
        requires = "pixel_power"
    )]
    levels: Vec<Level>,

    /// The power that a pixel of the game's picture takes, in thousands of
    /// operations a second.
    #[arg(long, value_name = "NUMBER", requires = "levels")]
    pixel_power: Option<u32>,

    /// The raw power of the GPU, in billions of operations a second, or
    /// `unknown`.
    #[arg(long, value_name = "NUMBER", default_value = "unknown")]
    gpu_power: GpuPower,

    /// The size of the console's screen in its own pixels, for the levels; that
    /// of a console with two is in `--screen`.
    #[arg(long, value_name = "WIDTHxHEIGHT", conflicts_with = "screens")]
    console_size: Option<Size>,

    /// A button of the controller and the RetroPad button it presses, in place
    /// of the one at the same position; given again for the same button, the
    /// last one wins.
    #[arg(long = "button", value_name = "POSITION=RETROPAD")]
    buttons: Vec<Button>,

    /// Let a stick of the controller move the D-pad too.
    #[arg(long, value_enum, value_name = "STICK")]
    dpad_stick: Option<Side>,

    /// The libretro device connected for a player, in place of the core's
    /// default; given again for the same player, the last one wins.
    #[arg(long = "controller", value_name = "PLAYER=DEVICE")]
    controllers: Vec<Controller>,

    /// The file that names the games made for more than two controllers, and
    /// the adapter of each.
    #[arg(long, value_name = "PATH")]
    multitaps: Option<PathBuf>,

    /// A screen of a console that has two, screen 0 first: its place in the
    /// core's picture, in the console's pixels. The other is the touch screen.
    /// Without it the whole picture is one screen.
    #[arg(long = "screen", value_name = "X,Y,WIDTHxHEIGHT")]
    screens: Vec<Rect>,

    /// The button that touches the touch screen with the stylus the right
    /// stick moves; it does nothing else.
    #[arg(long, value_name = "POSITION", requires = "screens")]
    stylus: Option<Position>,

    /// The console has a stick of its own at the right: the game has it until
    /// the player takes out the stylus, with its button or a click of the
    /// stick, which puts it away too and does nothing else.
    #[arg(long, action = ArgAction::Set, default_value_t = false, value_name = "BOOL", requires = "stylus")]
    stylus_shares_stick: bool,

    /// The file of the achievements to watch (`protocols/achievements.md`), or `none`.
    #[arg(long, value_name = "PATH", default_value = "none")]
    achievements: AchievementsFile,

    /// The game file.
    content: PathBuf,
}

#[derive(Clone, Debug)]
struct AchievementsFile(Option<PathBuf>);

impl From<OsString> for AchievementsFile {
    fn from(argument: OsString) -> AchievementsFile {
        AchievementsFile((argument != "none").then(|| argument.into()))
    }
}

/// A failure, with the exit status that tells the shell what happened.
struct Failure {
    status: u8,
    error: anyhow::Error,
}

const STATUS_FAILURE: u8 = Exit::FAILURE;
const STATUS_CONTENT: u8 = Exit::CONTENT;

trait StatusContext<T> {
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

fn main() -> ExitCode {
    init_logging();
    let cli = Cli::parse();
    match run(&cli) {
        Ok(exit) => ExitCode::from(exit.status()),
        Err(failure) => {
            tracing::error!("{:#}", failure.error);
            ExitCode::from(failure.status)
        }
    }
}

fn run(cli: &Cli) -> Result<Exit, Failure> {
    let mut event_loop: EventLoop<'static, App> = EventLoop::try_new().status(STATUS_FAILURE)?;
    // Blocks the signals in this thread before any other thread starts
    // (the core, Mesa, PipeWire and D-Bus start some), so every thread
    // inherits the mask and the signals reach the event loop. In a game
    // unit the process is PID 1 of its own PID namespace, where SIGTERM has
    // no default action: this handler is what stops it. As PID 1 it also
    // reaps the orphans of any process a core starts.
    let init = rustix::process::getpid().is_init();
    let mut handled = vec![Signal::SIGTERM, Signal::SIGINT];
    if init {
        handled.push(Signal::SIGCHLD);
    }
    let signals = Signals::new(&handled).status(STATUS_FAILURE)?;

    let split = Split::new(&cli.screens).status(STATUS_FAILURE)?;
    let engine = std::env::var("HEARTH_ENGINE").unwrap_or_else(|_| DEFAULT_ENGINE.to_owned());
    tracing::info!(system = %cli.system, content = %cli.content.display(), "starting");

    // Before the core loads: a core may write its own files from
    // `retro_init` on, and they must land in a directory that is watched.
    let (save_changes, save_changed) = calloop::channel::channel();
    let saves = SaveDirectory::open(&cli.save_dir, save_changes)
        .context("cannot open the save directory")
        .status(Exit::SaveFailed.status())?;
    let save_directory = directory_string(&save::core_directory(&cli.save_dir))
        .context("the save directory")
        .status(STATUS_FAILURE)?;
    let system_directory = match &cli.system_dir {
        Some(directory) => read_system_directory(directory).context("the system directory"),
        None => create_system_directory().context("cannot create the system directory"),
    }
    .status(STATUS_FAILURE)?;
    let picture = PictureSettings {
        picture: cli.picture,
        surround: cli.surround,
        fill_screen: cli.fill_screen,
    };
    // Before the core loads: the size at which it draws depends on theirs.
    let toplevels =
        wayland::Toplevels::connect(&engine, split.is_some()).status(Exit::WaylandLost.status())?;
    let gpu = toplevels.gpu().status(Exit::Gpu.status())?;
    let description = gpu.description().status(Exit::Gpu.status())?;
    tracing::info!(screens = cli.screens.len().max(1), "windows configured");
    let mut options = cli.options.clone();
    let start = choose_level(cli, split.as_ref(), &toplevels, description, picture)
        .status(STATUS_FAILURE)?;
    if let Some(level) = start.level() {
        options.push(level.option.clone());
    }
    let mut library = CoreLibrary::open(
        &cli.core,
        Environment::new(save_directory, system_directory, options),
    )
    .status(STATUS_FAILURE)?;
    let (name, needs) = library.system_info();
    tracing::info!(core = %name, "core loaded");
    let data = if needs.need_fullpath {
        None
    } else {
        Some(
            fs::read(&cli.content)
                .with_context(|| format!("cannot read {}", cli.content.display()))
                .status(STATUS_CONTENT)?,
        )
    };
    let set = discs::Set::read(&cli.content)
        .with_context(|| format!("cannot read {}", cli.content.display()))
        .status(STATUS_CONTENT)?;
    // The disc that the player left in the drive.
    if let Some((disc, path)) = saves
        .loaded()
        .get(Medium::Disc)
        .and_then(|path| set.find(path))
        && !library.start_with_disc(disc, &cli.content.with_file_name(path))
    {
        tracing::warn!(disc, "the core starts with the first disc");
    }
    let mut core: Core = library.load(&cli.content, data).status(STATUS_CONTENT)?;
    core.connect(&cli.controllers);
    if let Some(path) = &cli.multitaps {
        match Multitaps::read(path) {
            Ok(multitaps) => {
                let digest = multitap::digest(&cli.content)
                    .with_context(|| format!("cannot read {}", cli.content.display()))
                    .status(STATUS_CONTENT)?;
                let devices = multitaps.devices(&digest);
                if !devices.is_empty() {
                    tracing::info!(?devices, "the game is made for a multitap");
                    core.connect(&Controller::of_ports(devices));
                }
            }
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "no multitap for this game");
            }
        }
    }
    let (geometry, timing) = core.av_info();
    tracing::info!(
        width = geometry.width,
        height = geometry.height,
        aspect = geometry.aspect,
        fps = timing.fps,
        sample_rate = timing.sample_rate,
        "game loaded"
    );

    if let Some(split) = split {
        split
            .regions((geometry.width, geometry.height))
            .context("the engine's screens are not the core's")
            .status(STATUS_FAILURE)?;
    }

    restore(&mut core, saves.loaded());
    let achievements = cli.achievements.0.as_deref().and_then(|path| {
        Achievements::read(path, &cli.system).unwrap_or_else(|error| {
            tracing::error!("the game has no achievements: {error:#}");
            None
        })
    });
    let frame_format = core.frame_format();
    let console = Console::new(core, set, achievements);
    let saves = saves.start(console.media(), Box::new(SettleOrDeadline::new(timing.fps)));

    let presentation = Presentation {
        format: frame_format,
        geometry,
        split,
        settings: picture,
        game: Game::new(Kind::of_system(&cli.system), timing.fps),
        cache: Rc::new(Cache::new(cache_directory())),
    };
    let display = toplevels
        .show(&gpu, &presentation)
        .map_err(|error| match error {
            wayland::ConnectError::Wayland(error) => Failure {
                status: Exit::WaylandLost.status(),
                error,
            },
            wayland::ConnectError::Gpu(error) => Failure {
                status: Exit::Gpu.status(),
                error,
            },
        })?;
    let audio = Audio::connect(&engine, timing.sample_rate).status(STATUS_FAILURE)?;
    tracing::info!("audio thread ready");
    let mut buttons = cli.buttons.clone();
    if let Some(button) = cli.stylus {
        buttons.extend(Stylus::buttons(button, cli.stylus_shares_stick));
    }
    let gamepads = Gamepads::open(cli.vibration, Layout::new(&buttons, cli.dpad_stick))
        .status(STATUS_FAILURE)?;
    let touch_screen = split.map(|split| {
        TouchScreen::new(cli.stylus.map(|button| {
            Stylus::new(button, cli.stylus_shares_stick, split.touch_screen().aspect)
        }))
    });

    let handle = event_loop.handle();
    let wayland::Display {
        connection,
        queue,
        events,
        screens,
    } = display;
    let (requests, receiver) = calloop::channel::channel();
    let socket = control_socket_path().status(STATUS_FAILURE)?;
    let initial = Status {
        state: State::Running,
        play_time: Duration::ZERO,
        save_error: saves.error(),
        picture,
        vibration: cli.vibration,
        discs: console.discs(),
        speed: start.speed(),
        console_busy: false,
    };
    let (control, publisher) =
        Control::listen(&socket, initial, requests).status(STATUS_FAILURE)?;
    let adjustment = start.follow(frame_period(timing.fps));
    let mut app = App::new(
        console,
        Host::new(screens, audio, gamepads, touch_screen),
        saves,
        wayland::Wayland::new(connection.clone(), queue, events, handle.clone()),
        event_loop.get_signal(),
        adjustment,
        publisher,
    );
    app.start_hardware().status(Exit::Gpu.status())?;
    wayland::insert_source(&handle, &connection).status(STATUS_FAILURE)?;
    handle
        .insert_source(signals, |event, _, app| {
            if event.signal() == Signal::SIGCHLD {
                reap();
                return;
            }
            tracing::info!(signal = ?event.signal(), "stopping");
            app.stop(Exit::Stopped);
        })
        .map_err(|e| e.error)
        .status(STATUS_FAILURE)?;

    handle
        .insert_source(receiver, |event, _, app| {
            if let calloop::channel::Event::Msg(request) = event {
                app.control(request);
            }
        })
        .map_err(|e| e.error)
        .status(STATUS_FAILURE)?;
    handle
        .insert_source(save_changed, |event, _, app| {
            if let calloop::channel::Event::Msg(()) = event {
                app.save_health_changed();
            }
        })
        .map_err(|e| e.error)
        .status(STATUS_FAILURE)?;
    // From the loop itself, so that a core that never returns from a frame
    // stops the pings.
    handle
        .insert_source(Timer::from_duration(PING_PERIOD), |_, _, _| {
            notify_alive();
            TimeoutAction::ToDuration(PING_PERIOD)
        })
        .map_err(|e| e.error)
        .status(STATUS_FAILURE)?;
    // The first frame is emulated before anything is shown, so the window
    // never appears empty; frame callbacks drive the rest. A game that starts
    // with "Original screen" is reported ready once the compositor placed it.
    app.start(move || {
        notify_ready();
        notify_watchdog(WATCHDOG);
        tracing::info!(socket = %socket.display(), "ready");
    });

    // `run` forgets a stop requested before it: a game that is already
    // ending does not enter the loop.
    let loop_result = if app.exiting() {
        Ok(())
    } else {
        event_loop.run(None, &mut app, App::after_dispatch)
    };
    notify_stopping();
    // The save comes first: the control socket stays open until it is
    // written, so a pending call only ends with the process.
    let exit = app
        .finish()
        .context("cannot write the save")
        .status(Exit::SaveFailed.status())?;
    drop(control);
    loop_result
        .context("the event loop failed")
        .status(STATUS_FAILURE)?;
    let exit = exit.unwrap_or(Exit::Stopped);
    tracing::info!(?exit, "save written; exiting");
    Ok(exit)
}

/// The level the game starts with, among those that its engine lists.
fn choose_level<'a>(
    cli: &'a Cli,
    split: Option<&Split>,
    toplevels: &wayland::Toplevels,
    gpu: Description,
    picture: PictureSettings,
) -> anyhow::Result<Start<'a>> {
    let screens: Vec<Size> = match split {
        Some(split) => (0..SCREENS)
            .map(|screen| split.geometry(screen))
            .map(|Geometry { width, height, .. }| Size { width, height })
            .collect(),
        None => cli.console_size.into_iter().collect(),
    };
    ensure!(
        cli.levels.is_empty() || !screens.is_empty(),
        "levels without --console-size"
    );
    let levels = levels::that_fit(&cli.levels, &screens, gpu.largest_picture);
    let shown: Vec<Shown> = screens
        .into_iter()
        .zip(toplevels.sizes())
        .map(|(screen, window)| Shown { screen, window })
        .collect();
    let levels = levels::that_show(levels, &shown, picture);
    let reported = cli
        .pixel_power
        .and_then(|power| levels::reported(&levels, power, cli.gpu_power, &shown))
        .unwrap_or(CONSOLE_SIZE);
    let machine = Machine {
        system: cli.system.clone(),
        gpu: gpu.name,
        build: levels::core_build(&cli.core)?,
        pictures: shown
            .iter()
            .map(|shown| shown.picture(picture))
            .map(|Rect { width, height, .. }| (width, height))
            .collect(),
    };
    // Without a game unit, the file is the game.
    let game = std::env::var("HEARTH_GAME").unwrap_or_else(|_| cli.content.display().to_string());
    let memory = Levels::open(cache_directory().as_deref(), machine, game);
    let start = Start::new(memory, levels, reported);
    tracing::info!(
        scale = start.level().map(|level| level.scale),
        reported,
        gpu_power = cli.gpu_power.0,
        "level chosen"
    );
    Ok(start)
}

/// Gives the core the media of the last commit. A medium of another size
/// was saved by a core that sized it differently, or before it detected the
/// cartridge type: the common prefix is what both agree on.
fn restore(core: &mut Core, loaded: &Snapshot) {
    for (medium, memory) in [
        (Medium::SaveRam, Memory::SaveRam),
        (Medium::Rtc, Memory::Rtc),
    ] {
        let (Some(saved), Some(region)) = (loaded.get(medium), core.memory_mut(memory)) else {
            continue;
        };
        if saved.len() != region.len() {
            tracing::info!(
                ?medium,
                saved = saved.len(),
                core = region.len(),
                "save size differs"
            );
        }
        let len = saved.len().min(region.len());
        region[..len].copy_from_slice(&saved[..len]);
    }
}

/// The directory given to a core that has no `--system-dir`: where it would read
/// a console's firmware. Hearth ships and keeps none, so it is empty and lasts as
/// long as the unit; some cores need the directory to exist, and create files of
/// their own in it.
fn create_system_directory() -> anyhow::Result<CString> {
    let directory = runtime_directory()?.join(SYSTEM_DIRECTORY);
    fs::create_dir_all(&directory)
        .with_context(|| format!("cannot create {}", directory.display()))?;
    directory_string(&directory)
}

/// The `--system-dir`, which must be there: a core without its files plays on,
/// badly.
fn read_system_directory(directory: &Path) -> anyhow::Result<CString> {
    ensure!(directory.is_dir(), "{} is missing", directory.display());
    directory_string(directory)
}

fn directory_string(directory: &Path) -> anyhow::Result<CString> {
    CString::new(directory.as_os_str().as_encoded_bytes()).context("the path contains a NUL byte")
}

/// Collects every child that has exited.
fn reap() {
    while let Ok(Some(_)) = rustix::process::waitpid(None, rustix::process::WaitOptions::NOHANG) {}
}
