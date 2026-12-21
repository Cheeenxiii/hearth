//! Scenarios that run each core Hearth ships in the real game host, with a
//! game this test writes ([`games`]), on the real headless compositor
//! ([ADR 0021](../../../../docs/adr/0021-libretro-cores.md), "Acceptance").
//!
//! The cores are the ones `cargo xtask cores build` makes: the directory
//! named by `HEARTH_CORES_DIR` holds `<core>_libretro.so` for each. This
//! target is not part of `cargo test --workspace`; run it with
//! `cargo test -p hearth-emu --test cores`. A missing variable fails the
//! tests, since a core that is not run is a core that is not accepted.

mod games;
#[path = "../../src/video/layout.rs"]
#[allow(
    dead_code,
    reason = "the host's layout code, of which the test uses `fit`"
)]
mod layout;
#[path = "../support/mod.rs"]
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
    /// Display aspect ratio the core reports for its picture.
    aspect: f32,
}

const MESEN: Core = Core {
    name: "mesen",
    system: "nes",
    game: games::nes,
    // 8:7 pixels, 256x224 of them once the overscan is cropped.
    aspect: 128.0 / 105.0 * 240.0 / 224.0,
};

const MESEN_S: Core = Core {
    name: "mesen-s",
    system: "snes",
    game: games::snes,
    aspect: 1.306_122,
};

const MGBA: Core = Core {
    name: "mgba",
    system: "gba",
    game: games::gba,
    aspect: 240.0 / 160.0,
};

const BLASTEM: Core = Core {
    name: "blastem",
    system: "md",
    game: games::md,
    aspect: 1.306_122_7,
};

fn core_library(name: &str) -> anyhow::Result<PathBuf> {
    let directory = std::env::var_os("HEARTH_CORES_DIR")
        .context("HEARTH_CORES_DIR is not set: it names the directory of the built cores")?;
    let library = PathBuf::from(directory).join(format!("{name}_libretro.so"));
    ensure!(library.is_file(), "{} is missing", library.display());
    Ok(library)
}

/// The `--option` values of the core's engine manifest, `cores/<name>/engine.toml`:
/// the ones the shell passes to the game host.
fn manifest_options(name: &str) -> anyhow::Result<Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cores")
        .join(name)
        .join("engine.toml");
    let manifest = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let engine = Engine::parse(name, &manifest).with_context(|| path.display().to_string())?;
    Ok(engine
        .flag_values("--option")
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// Where the picture is on the output, and the bars around it.
struct Picture {
    rect: layout::Rect,
}

impl Picture {
    /// The host shows a picture of display aspect `aspect` as large as the
    /// output allows, centred.
    fn on_output(aspect: f32) -> Picture {
        let (width, height) = harness::OUTPUT_SIZE;
        Picture {
            rect: layout::fit(width, height, aspect),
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
    let options = manifest_options(core.name)?;
    let game = (core.game)();
    let picture = Picture::on_output(core.aspect);
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let launch = Launch {
        core: &library,
        system: core.system,
        file_name: game.file_name,
        content: &game.rom,
        options: &options
            .iter()
            .flat_map(|option| ["--option", option.as_str()])
            .collect::<Vec<_>>(),
    };

    let mut first = session.start_game(&launch)?;
    let client = first.connect()?;
    ensure!(client.state()? == "running");
    let fps = frame_rate(&first)?;
    ensure!(
        (59.0..=61.0).contains(&fps),
        "{fps} frames per second is not NTSC's"
    );
    picture.wait_for(&session, game.first, &first)?;

    wait_until(
        || harness::saved_ram(&saves).is_some_and(|ram| game.is_saved(&ram)),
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
        harness::saved_ram(&saves).is_some_and(|ram| game.is_saved(&ram)),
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

/// The frame rate the core reported at load, from the host's log.
fn frame_rate(game: &Running) -> anyhow::Result<f64> {
    let log = game.log();
    let rate = log
        .split_once("fps: ")
        .and_then(|(_, rest)| rest.split(',').next())
        .and_then(|fps| fps.parse().ok());
    rate.with_context(|| format!("the log has no frame rate:\n{log}"))
}

/// The warnings the host logged about the core's options.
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
    })?;
    started.connect()?;
    Picture::on_output(MGBA.aspect).wait_for(&session, game.first, &started)?;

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
