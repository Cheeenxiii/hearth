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
mod game_boy;
mod games;
#[path = "../../src/video/layout.rs"]
#[allow(
    dead_code,
    reason = "the host's layout code, of which the test uses `fit`"
)]
mod layout;
#[path = "../../src/libretro/mod.rs"]
#[allow(
    dead_code,
    unused_imports,
    reason = "the host's libretro code, of which the controls tests run a core"
)]
mod libretro;
mod machine;
#[path = "../../src/multitap.rs"]
#[allow(dead_code, reason = "the tests name a game by its digest")]
mod multitap;
mod saves;
// The paths below are relative to this file rather than to a directory `input`.
#[path = "."]
mod input {
    //! The host's controller code, without the evdev devices.
    #![allow(
        dead_code,
        reason = "the tests feed events and read buttons, not sticks"
    )]
    #[path = "../../src/input/layout.rs"]
    pub mod layout;
    #[path = "../../src/input/pad.rs"]
    pub mod pad;
}
#[path = "../support/mod.rs"]
#[allow(
    dead_code,
    reason = "the level 2 target uses all of the harness, this one its game, picture and save parts"
)]
mod support;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, ensure};
use hearth_games::Engine;
use rustix::process::Signal;

use crate::games::{BLACK, Game, Rgb};
use crate::support::harness::{self, Frame, Game as Running, Launch, Session, wait_until};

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

const SAMEBOY: Core = Core {
    name: "sameboy",
    system: "gb",
    game: games::game_boy,
    visible: (160, 144),
    pixel_aspect: (1, 1),
};

const SAMEBOY_COLOR: Core = Core {
    system: "gbc",
    game: games::game_boy_color,
    ..SAMEBOY
};

fn core_library(name: &str) -> anyhow::Result<PathBuf> {
    let directory = std::env::var_os("HEARTH_CORES_DIR")
        .context("HEARTH_CORES_DIR is not set: it names the directory of the built cores")?;
    let library = PathBuf::from(directory).join(format!("{name}_libretro.so"));
    ensure!(library.is_file(), "{} is missing", library.display());
    Ok(library)
}

/// The directory `cores/<name>` of the repository.
fn core_directory(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cores")
        .join(name)
}

/// The values the core's engine manifest, `cores/<name>/engine.toml`, gives for
/// `flag`: the ones the shell passes to the game host.
fn manifest_values(name: &str, flag: &str) -> anyhow::Result<Vec<String>> {
    Ok(manifest(name)?
        .flag_values(flag)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// The engine manifest of the core `name`.
fn manifest(name: &str) -> anyhow::Result<Engine> {
    let path = core_directory(name).join("engine.toml");
    let manifest = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    Engine::parse(name, &manifest).with_context(|| path.display().to_string())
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
    let mut arguments = Vec::new();
    for flag in ["--option", "--button", "--stick-moves-dpad"] {
        for value in manifest_values(core.name, flag)? {
            arguments.extend([flag.to_owned(), value]);
        }
    }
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

#[test]
fn sameboy_runs_a_game_boy_game() -> anyhow::Result<()> {
    run(&SAMEBOY)
}

#[test]
fn sameboy_runs_a_game_boy_color_game() -> anyhow::Result<()> {
    run(&SAMEBOY_COLOR)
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
