//! The acceptance tests of each core Hearth ships
//! ([ADR 0022](../../../../docs/adr/0022-libretro-cores.md), "Acceptance"),
//! with games written here. The scenarios of this file run the core in the real
//! game host on the real headless compositor, with the games of [`games`];
//! [`controls`] and [`saves`] run it in this process, with games of their own.
//!
//! The cores are the ones `cargo xtask cores build` makes: the directory
//! named by `HEARTH_CORES_DIR` holds `<core>_libretro.so` for each. This
//! target is not part of `cargo test --workspace`; run it with
//! `cargo test -p hearth-emu --test cores`. A missing variable fails the
//! tests, since a core that is not run is a core that is not accepted.

mod controls;
mod games;
mod graphics;
#[path = "../../src/libretro/mod.rs"]
#[allow(
    dead_code,
    unused_imports,
    reason = "the host's libretro code, of which the controls tests run a core"
)]
mod libretro;
mod machine;
mod n3ds;
#[path = "../../src/retropad.rs"]
mod retropad;
mod saves;
// The paths below are relative to this file rather than to a directory `input`.
#[path = "."]
mod input {
    //! The host's controller code, without the evdev devices.
    #![allow(
        dead_code,
        reason = "the host also starts from a controller's own state"
    )]
    #[path = "../../src/input/layout.rs"]
    pub mod layout;
    #[path = "../../src/input/pad.rs"]
    pub mod pad;

    pub use self::layout::Position;
    pub use self::pad::{Pad, Stick};
}
#[path = "../support/mod.rs"]
#[allow(
    dead_code,
    reason = "the level 2 target uses all of the harness, this one its game, picture and save parts"
)]
mod support;
#[path = "../../src/touch.rs"]
#[allow(
    dead_code,
    reason = "the host's touch screen, whose stylus the test does not draw"
)]
mod touch;
#[path = "../../src/video"]
#[allow(
    dead_code,
    reason = "what the host does with a core's picture, but its windows"
)]
mod video {
    pub mod hardware;
    pub mod headless;
    pub mod layout;
    pub mod split;
}

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, ensure};
use hearth_games::Engine;
use rustix::process::Signal;

use crate::games::{BLACK, Game, Rgb};
use crate::support::harness::{self, Frame, Game as Running, Launch, Session, wait_until};
use crate::video::layout;

/// One core at a time: they share a few CPU cores with software rendering
/// and real-time audio.
static SERIAL: Mutex<()> = Mutex::new(());

/// A core, the system it runs and what the engine manifest passes to the
/// game host for it.
struct Core {
    /// File stem of the library: `<name>_libretro.so`, and the name of the
    /// core's directory under `cores/`.
    name: &'static str,
    system: &'static str,
    game: fn() -> Game,
    /// Width and height in pixels of the picture the player sees, once the
    /// manifest's options have cropped it.
    visible: (u32, u32),
    /// Width to height of one pixel as the display shows it, as a fraction.
    pixel_aspect: (u32, u32),
}

impl Core {
    /// The display aspect ratio of the visible picture.
    fn display_aspect(&self) -> f64 {
        let (width, height) = self.visible;
        let (numerator, denominator) = self.pixel_aspect;
        f64::from(width * numerator) / f64::from(height * denominator)
    }
}

/// The NES and SNES put out 8:7 pixels.
const EIGHT_SEVENTHS: (u32, u32) = (8, 7);

const MESEN: Core = Core {
    name: "mesen",
    system: "nes",
    game: games::nes,
    visible: (256, 224),
    pixel_aspect: EIGHT_SEVENTHS,
};

const MESEN_S: Core = Core {
    name: "mesen-s",
    system: "snes",
    game: games::snes,
    visible: (256, 224),
    pixel_aspect: EIGHT_SEVENTHS,
};

const MGBA: Core = Core {
    name: "mgba",
    system: "gba",
    game: games::gba,
    visible: (240, 160),
    pixel_aspect: (1, 1),
};

/// BlastEm reports 32:35 pixels for a 320-pixel line on an NTSC console: its
/// dot clock is the master clock over 8 (`frame_aspect` in `libblastem.c`).
const BLASTEM: Core = Core {
    name: "blastem",
    system: "md",
    game: games::md,
    visible: (320, 224),
    pixel_aspect: (32, 35),
};

fn core_library(name: &str) -> anyhow::Result<PathBuf> {
    let directory = std::env::var_os("HEARTH_CORES_DIR")
        .context("HEARTH_CORES_DIR is not set: it names the directory of the built cores")?;
    let library = PathBuf::from(directory).join(format!("{name}_libretro.so"));
    ensure!(library.is_file(), "{} is missing", library.display());
    Ok(library)
}

/// The values the core's engine manifest, `cores/<name>/engine.toml`, gives for
/// `flag`: the ones the shell passes to the game host.
fn manifest_values(name: &str, flag: &str) -> anyhow::Result<Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cores")
        .join(name)
        .join("engine.toml");
    let manifest = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let engine = Engine::parse(name, &manifest).with_context(|| path.display().to_string())?;
    Ok(engine
        .flag_values(flag)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// The arguments the core's engine manifest gives the game host for its options,
/// the player's controller and the console's screens.
fn manifest_arguments(name: &str) -> anyhow::Result<Vec<String>> {
    let mut arguments = Vec::new();
    for flag in [
        "--option",
        "--button",
        "--stick-moves-dpad",
        "--screen",
        "--stylus",
        "--stylus-shares-stick",
    ] {
        for value in manifest_values(name, flag)? {
            arguments.extend([flag.to_owned(), value]);
        }
    }
    Ok(arguments)
}

/// Where the picture is on the output, and the bars around it. The expected
/// rectangle is the host's own `layout::fit`: `fit` is tested by its unit
/// tests, and here only that the host applies it to the core's picture.
struct Picture {
    rect: layout::Rect,
}

impl Picture {
    /// The host shows a picture of display aspect `aspect` as large as the
    /// output allows, centred.
    fn on_output(aspect: f64) -> Picture {
        let (width, height) = harness::OUTPUT_SIZE;
        Picture {
            rect: layout::fit(width, height, aspect as f32),
        }
    }

    /// The colours at the centre of the picture, in its first corner and
    /// beside it, for a message.
    fn describe(&self, frame: &Frame) -> String {
        let layout::Rect {
            x,
            y,
            width,
            height,
        } = self.rect;
        format!(
            "picture {width}x{height} at ({x}, {y}): centre {:?}, corner {:?}, bar {:?}",
            frame.pixel(x + width / 2, y + height / 2),
            frame.pixel(x, y),
            frame.pixel(0, 0),
        )
    }

    /// Waits until the output shows `colour` inside the picture.
    fn wait_for(&self, session: &Session, colour: Rgb, game: &Running) -> anyhow::Result<()> {
        session
            .capture_until(|frame| self.is(frame, colour))
            .or_else(|error| {
                let seen = session.capture().map(|frame| self.describe(&frame));
                Err(error).with_context(|| {
                    format!("expected {colour:?}, saw {seen:?}; log:\n{}", game.log())
                })
            })
            .map(drop)
    }

    /// Whether `frame` is `colour` inside the picture and black around it.
    fn is(&self, frame: &Frame, colour: Rgb) -> bool {
        let layout::Rect {
            x,
            y,
            width,
            height,
        } = self.rect;
        (0..frame.height).all(|row| {
            (0..frame.width).all(|column| {
                let inside = (x..x + width).contains(&column) && (y..y + height).contains(&row);
                frame.pixel(column, row) == if inside { colour } else { BLACK }
            })
        })
    }
}

fn run(core: &Core) -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let library = core_library(core.name)?;
    let arguments = manifest_arguments(core.name)?;
    let game = (core.game)();
    let picture = Picture::on_output(core.display_aspect());
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let launch = Launch {
        core: &library,
        system: core.system,
        file_name: game.file_name,
        content: &game.rom,
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache: None,
    };

    let mut first = session.start_game(&launch)?;
    let client = first.connect()?;
    ensure!(client.state()? == "running");
    check_geometry(core, &first)?;
    let fps = game_loaded_field(&first, "fps")?;
    ensure!(
        (59.0..=61.0).contains(&fps),
        "{fps} frames per second is not NTSC's"
    );
    picture.wait_for(&session, game.first, &first)?;

    wait_until(
        || hearth_test_save::saved_ram(&saves).is_some_and(|ram| game.is_saved(&ram)),
        "the save to be committed",
    )
    .with_context(|| format!("log:\n{}", first.log()))?;

    client.pause()?;
    ensure!(client.state()? == "paused");
    client.resume()?;
    ensure!(client.state()? == "running");
    picture.wait_for(&session, game.first, &first)?;

    first.signal(Signal::TERM)?;
    first.wait_notification("STOPPING=1")?;
    ensure!(first.exit_code()? == 0, "log:\n{}", first.log());
    ensure!(
        hearth_test_save::saved_ram(&saves).is_some_and(|ram| game.is_saved(&ram)),
        "the save is gone after SIGTERM"
    );

    let second = session.start_game(&launch)?;
    second.connect()?;
    picture.wait_for(&session, game.again, &second)?;

    for game in [&first, &second] {
        let warnings = environment_warnings(game);
        ensure!(
            warnings.is_empty(),
            "the core options are not all declared by the core:\n{}",
            warnings.join("\n")
        );
    }
    Ok(())
}

/// The value of the field `name` of the host's "game loaded" log line.
fn game_loaded_field(game: &Running, name: &str) -> anyhow::Result<f64> {
    let log = game.log();
    let line = log
        .lines()
        .find(|line| line.contains("game loaded"))
        .with_context(|| format!("the log has no \"game loaded\" line:\n{log}"))?;
    line.split_whitespace()
        .find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
        .and_then(|value| value.parse().ok())
        .with_context(|| format!("no numeric `{name}` field in: {line}"))
}

/// Checks that the core reports the visible picture and display aspect the
/// test derives for it, in the geometry the host logged at load.
fn check_geometry(core: &Core, game: &Running) -> anyhow::Result<()> {
    let reported_size = (
        game_loaded_field(game, "width")? as u32,
        game_loaded_field(game, "height")? as u32,
    );
    ensure!(
        reported_size == core.visible,
        "{} reports a picture of {reported_size:?}, the test expects {:?}",
        core.name,
        core.visible
    );
    let (reported, expected) = (game_loaded_field(game, "aspect")?, core.display_aspect());
    ensure!(
        (reported - expected).abs() <= expected * ASPECT_TOLERANCE,
        "{} reports a display aspect of {reported}, the test derives {expected} from {:?} pixels \
         of {:?}",
        core.name,
        core.visible,
        core.pixel_aspect
    );
    Ok(())
}

/// Relative difference between aspects that moves the picture's edge by half
/// an output pixel: half a pixel over the output width. Cores compute their
/// aspect in floating point from clock rates, so the derived fraction is met
/// only approximately.
const ASPECT_TOLERANCE: f64 = 0.5 / harness::OUTPUT_SIZE.0 as f64;

/// The warnings the host logged about the core's options. The test of an
/// undeclared option proves that the filter matches the host's warning format:
/// without it, no warning would not mean none.
fn environment_warnings(game: &Running) -> Vec<String> {
    game.log()
        .lines()
        .filter(|line| line.contains("WARN") && line.contains("libretro::environment"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn mesen_runs_a_nes_game() -> anyhow::Result<()> {
    run(&MESEN)
}

#[test]
fn mesen_s_runs_a_snes_game() -> anyhow::Result<()> {
    run(&MESEN_S)
}

#[test]
fn mgba_runs_a_gba_game() -> anyhow::Result<()> {
    run(&MGBA)
}

#[test]
fn blastem_runs_a_mega_drive_game() -> anyhow::Result<()> {
    run(&BLASTEM)
}

/// A second output, and its size.
const EXTERNAL: &str = "HDMI-A-1";
const EXTERNAL_SIZE: (u32, u32) = (1920, 960);

/// Whether a screen of `size` pixels, `colour` at each, is fitted in the part
/// of the output that starts at `left` and is `width` x `height`.
fn shows_screen(
    frame: &Frame,
    (left, width, height): (u32, u32, u32),
    size: (u32, u32),
    colour: impl Fn(u32, u32) -> Rgb,
) -> bool {
    let rect = layout::fit(width, height, size.0 as f32 / size.1 as f32);
    // The centre of every cell of 10 pixels, which no scaling mixes with
    // another colour.
    (0..size.1).step_by(10).all(|y| {
        (0..size.0).step_by(10).all(|x| {
            let (x, y) = (x + 5, y + 5);
            frame.pixel(
                left + rect.x + x * rect.width / size.0,
                rect.y + y * rect.height / size.1,
            ) == colour(x, y)
        })
    })
}

/// Whether the only output shows the two screens of the 3DS side by side.
fn shows_n3ds(frame: &Frame, picture: n3ds::Picture) -> bool {
    let (width, height) = harness::OUTPUT_SIZE;
    let half = width / 2;
    shows_screen(frame, (0, half, height), n3ds::UPPER, |x, y| {
        picture.upper(x, y)
    }) && shows_screen(frame, (half, half, height), n3ds::LOWER, |x, y| {
        picture.lower(x, y)
    })
}

#[test]
fn azahar_runs_a_3ds_game() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let library = core_library("azahar")?;
    let arguments = manifest_arguments("azahar")?;
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let is_saved = || {
        std::fs::read(saves.join("core").join(n3ds::SAVE_FILE))
            .is_ok_and(|file| n3ds::is_saved(&file))
    };
    let launch = Launch {
        core: &library,
        system: "3ds",
        file_name: n3ds::FILE_NAME,
        content: &n3ds::cxi(),
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache: None,
    };
    let wait_for = |game: &Running, saved| {
        let picture = n3ds::Picture {
            saved,
            buttons: 0,
            touched: None,
        };
        session
            .capture_until(|frame| shows_n3ds(frame, picture))
            .map(drop)
            .with_context(|| format!("log:\n{}", game.log()))
    };

    let mut first = session.start_game(&launch)?;
    let client = first.connect()?;
    wait_for(&first, false)?;
    wait_until(is_saved, "the save file")?;
    client.pause()?;
    ensure!(client.state()? == "paused");
    client.resume()?;
    wait_for(&first, false)?;
    first.signal(Signal::TERM)?;
    ensure!(first.exit_code()? == 0, "log:\n{}", first.log());

    let mut second = session.start_game(&launch)?;
    second.connect()?;
    wait_for(&second, true)?;
    let (width, height) = EXTERNAL_SIZE;
    session.control(&format!("connect {EXTERNAL}:{width}x{height}"))?;
    second.spread_over(harness::OUTPUT, EXTERNAL)?;
    let picture = n3ds::Picture {
        saved: true,
        buttons: 0,
        touched: None,
    };
    session.capture_until(|frame| {
        let (width, height) = harness::OUTPUT_SIZE;
        shows_screen(frame, (0, width, height), n3ds::UPPER, |x, y| {
            picture.upper(x, y)
        })
    })?;
    session.capture_output_until(EXTERNAL, |frame| {
        shows_screen(frame, (0, width, height), n3ds::LOWER, |x, y| {
            picture.lower(x, y)
        })
    })?;
    second.signal(Signal::TERM)?;
    ensure!(second.exit_code()? == 0, "log:\n{}", second.log());

    for game in [&first, &second] {
        let warnings = environment_warnings(game);
        ensure!(warnings.is_empty(), "{}", warnings.join("\n"));
    }
    Ok(())
}

#[test]
fn an_option_the_core_does_not_declare_is_logged_and_the_game_starts() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let library = core_library(MGBA.name)?;
    let game = (MGBA.game)();
    let session = Session::start()?;
    let started = session.start_game(&Launch {
        core: &library,
        system: MGBA.system,
        file_name: game.file_name,
        content: &game.rom,
        options: &[
            "--option",
            "mgba_no_such_option=1",
            "--option",
            "mgba_color_correction=Sepia",
        ],
        cache: None,
    })?;
    started.connect()?;
    Picture::on_output(MGBA.display_aspect()).wait_for(&session, game.first, &started)?;

    let warnings = environment_warnings(&started).join("\n");
    ensure!(
        warnings.contains("mgba_no_such_option"),
        "log:\n{}",
        started.log()
    );
    ensure!(
        warnings.contains("mgba_color_correction") && warnings.contains("Sepia"),
        "log:\n{}",
        started.log()
    );
    Ok(())
}
