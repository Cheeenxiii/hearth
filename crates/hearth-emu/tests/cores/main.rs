//! The acceptance tests of each core Hearth ships
//! ([ADR 0022](../../../../docs/adr/0022-libretro-cores.md), "Acceptance"),
//! with games written here. The scenarios of this file run the core in the real
//! game host on the real headless compositor, with the games of [`games`];
//! [`controls`], [`saves`] and [`nds`] run it in this process, with games of
//! their own.
//!
//! The cores are the ones `cargo xtask cores build` makes: the directory
//! named by `HEARTH_CORES_DIR` holds `<core>_libretro.so` for each. This
//! target is not part of `cargo test --workspace`; run it with
//! `cargo test -p hearth-emu --test cores`. A missing variable fails the
//! tests, since a core that is not run is a core that is not accepted.

mod controls;
mod game_boy;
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
#[path = "../../src/multitap.rs"]
#[allow(dead_code, reason = "the tests name a game by its digest")]
mod multitap;
mod n3ds;
mod nds;
mod psp;
mod saves;
#[path = "../../src/touch.rs"]
#[allow(
    dead_code,
    reason = "the host's touch screen, of which the test uses the stylus"
)]
mod touch;
#[path = "../../src/video"]
#[allow(
    dead_code,
    reason = "where the host puts a core's picture, and the context it gives a core that draws with \
              the GPU, but its windows"
)]
mod video {
    pub mod hardware;
    pub mod headless;
    pub mod layout;
    pub mod split;
    pub mod timer;
}
// The paths below are relative to this file rather than to a directory.
#[path = "."]
mod input {
    //! The host's controller code, without the evdev devices.
    #![allow(
        dead_code,
        reason = "the tests feed events and read buttons and the right stick"
    )]
    #[path = "../../src/input/layout.rs"]
    pub mod layout;
    #[path = "../../src/input/pad.rs"]
    pub mod pad;

    pub use layout::{Button, Position};
    pub use pad::{Pad, Stick};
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
use crate::video::layout::{self, Rect};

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

/// The dots of the Master System are those of the NES.
const GEARSYSTEM: Core = Core {
    name: "gearsystem",
    system: "sms",
    game: games::master_system,
    visible: (256, 192),
    pixel_aspect: EIGHT_SEVENTHS,
};

/// The pixels of the Game Gear fill a 4:3 screen.
const GEARSYSTEM_GAME_GEAR: Core = Core {
    system: "gg",
    game: games::game_gear,
    visible: (160, 144),
    pixel_aspect: (6, 5),
    ..GEARSYSTEM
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

/// Both screens, one above the other.
const MELONDS_DS: Core = Core {
    name: "melonds-ds",
    system: "nds",
    game: nds::plain,
    visible: (256, 384),
    pixel_aspect: (1, 1),
};

/// The directory of the built cores, `usr/lib/libretro` under the one that
/// `cargo xtask cores build` installs them in.
fn cores_directory() -> anyhow::Result<PathBuf> {
    std::env::var_os("HEARTH_CORES_DIR")
        .map(PathBuf::from)
        .context("HEARTH_CORES_DIR is not set: it names the directory of the built cores")
}

fn core_library(name: &str) -> anyhow::Result<PathBuf> {
    let library = cores_directory()?.join(format!("{name}_libretro.so"));
    ensure!(library.is_file(), "{} is missing", library.display());
    Ok(library)
}

/// Where the build installed the directory `path` of the image.
fn built_directory(path: &str) -> anyhow::Result<PathBuf> {
    let cores = cores_directory()?;
    let root = cores
        .ancestors()
        .nth(3)
        .with_context(|| format!("{} is not usr/lib/libretro", cores.display()))?;
    let directory = root.join(path.trim_start_matches('/'));
    ensure!(directory.is_dir(), "{} is missing", directory.display());
    Ok(directory)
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

/// Everything the core's engine manifest always passes to the game host, but
/// for the core itself; its data is taken from where they were both built. What
/// the shell fills in is the harness's to give.
fn manifest_arguments(name: &str) -> anyhow::Result<Vec<String>> {
    let mut arguments = Vec::new();
    for (flag, value) in manifest(name)?.fixed_flags() {
        let value = match flag {
            "--core" => continue,
            "--system-dir" => built_directory(value)?.display().to_string(),
            _ => value.to_owned(),
        };
        arguments.extend([flag.to_owned(), value]);
    }
    Ok(arguments)
}

/// Where the core's engine manifest says the screens of a console with two of
/// them are in its picture.
fn manifest_screens(name: &str) -> anyhow::Result<Vec<Rect>> {
    manifest_values(name, "--screen")?
        .iter()
        .map(|screen| screen.parse().map_err(anyhow::Error::msg))
        .collect()
}

/// The outputs a scenario runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outputs {
    One,
    Two,
}

/// Where a screen of the console is.
struct Place {
    output: &'static str,
    rect: Rect,
}

/// Where the screens of the console are on the outputs, screen 0 first, and
/// the bars around them. Each rectangle is the host's own `layout::fit`: `fit`
/// is tested by its unit tests, and here only that the host applies it to the
/// core's picture.
struct Picture {
    screens: Vec<Place>,
}

impl Picture {
    /// The host shows a picture as large as its window allows, centred. The
    /// windows of two screens share an output side by side, or have one each.
    fn new(core: &Core, outputs: Outputs) -> anyhow::Result<Picture> {
        let (width, height) = harness::OUTPUT_SIZE;
        let place = |output, x, (width, height), aspect: f64| {
            let mut rect = layout::fit(width, height, aspect as f32);
            rect.x += x;
            Place { output, rect }
        };
        let aspects: Vec<_> = manifest_screens(core.name)?
            .iter()
            .map(|screen| f64::from(screen.width) / f64::from(screen.height))
            .collect();
        let half = (width / 2, height);
        let screens = match (&aspects[..], outputs) {
            (&[upper, lower], Outputs::One) => vec![
                place(harness::OUTPUT, 0, half, upper),
                place(harness::OUTPUT, width / 2, half, lower),
            ],
            (&[upper, lower], Outputs::Two) => vec![
                place(harness::OUTPUT, 0, (width, height), upper),
                place(harness::EXTERNAL, 0, harness::EXTERNAL_SIZE, lower),
            ],
            _ => vec![place(
                harness::OUTPUT,
                0,
                (width, height),
                core.display_aspect(),
            )],
        };
        Ok(Picture { screens })
    }

    /// Waits until every screen shows its colour of `colours`.
    fn wait_for(&self, session: &Session, colours: &[Rgb], game: &Running) -> anyhow::Result<()> {
        ensure!(
            colours.len() == self.screens.len(),
            "{} colours for {} screens",
            colours.len(),
            self.screens.len()
        );
        let mut outputs: Vec<_> = self.screens.iter().map(|place| place.output).collect();
        outputs.dedup();
        for output in outputs {
            let shown: Vec<_> = self
                .screens
                .iter()
                .zip(colours)
                .filter(|(place, _)| place.output == output)
                .map(|(place, &colour)| (place.rect, colour))
                .collect();
            session
                .capture_output_until(output, |frame| shows(frame, &shown))
                .or_else(|error| {
                    let seen = session
                        .capture_output(output)
                        .map(|frame| describe(&frame, &shown));
                    Err(error)
                        .with_context(|| format!("{output} shows {seen:?}; log:\n{}", game.log()))
                })?;
        }
        Ok(())
    }
}

/// Whether `frame` is each colour inside its rectangle and black elsewhere.
fn shows(frame: &Frame, shown: &[(Rect, Rgb)]) -> bool {
    (0..frame.height).all(|y| {
        (0..frame.width).all(|x| {
            let expected = shown
                .iter()
                .find(|(rect, _)| {
                    (rect.x..rect.right()).contains(&x) && (rect.y..rect.bottom()).contains(&y)
                })
                .map_or(BLACK, |&(_, colour)| colour);
            frame.pixel(x, y) == expected
        })
    })
}

/// The colours at the centre of each rectangle and in its first corner, with
/// the one expected, and in the corner of the output, for a message.
fn describe(frame: &Frame, shown: &[(Rect, Rgb)]) -> String {
    let screens: Vec<_> = shown
        .iter()
        .map(|(rect, colour)| {
            format!(
                "{colour:?} expected at {rect}: centre {:?}, corner {:?}",
                frame.pixel(rect.x + rect.width / 2, rect.y + rect.height / 2),
                frame.pixel(rect.x, rect.y),
            )
        })
        .collect();
    format!("{}; bar {:?}", screens.join("; "), frame.pixel(0, 0))
}

fn run(core: &Core, outputs: Outputs) -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let library = core_library(core.name)?;
    let arguments = manifest_arguments(core.name)?;
    let game = (core.game)();
    let picture = Picture::new(core, outputs)?;
    let session = Session::start()?;
    if outputs == Outputs::Two {
        session.connect_external()?;
    }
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
    if outputs == Outputs::Two {
        first.spread_over(harness::OUTPUT, harness::EXTERNAL)?;
    }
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
    run(&MESEN, Outputs::One)
}

#[test]
fn mesen_s_runs_a_snes_game() -> anyhow::Result<()> {
    run(&MESEN_S, Outputs::One)
}

#[test]
fn mgba_runs_a_gba_game() -> anyhow::Result<()> {
    run(&MGBA, Outputs::One)
}

#[test]
fn blastem_runs_a_mega_drive_game() -> anyhow::Result<()> {
    run(&BLASTEM, Outputs::One)
}

#[test]
fn gearsystem_runs_a_master_system_game() -> anyhow::Result<()> {
    run(&GEARSYSTEM, Outputs::One)
}

#[test]
fn gearsystem_runs_a_game_gear_game() -> anyhow::Result<()> {
    run(&GEARSYSTEM_GAME_GEAR, Outputs::One)
}

#[test]
fn melonds_ds_runs_a_nintendo_ds_game() -> anyhow::Result<()> {
    run(&MELONDS_DS, Outputs::One)
}

#[test]
fn melonds_ds_runs_a_nintendo_ds_game_on_two_outputs() -> anyhow::Result<()> {
    run(&MELONDS_DS, Outputs::Two)
}

#[test]
fn sameboy_runs_a_game_boy_game() -> anyhow::Result<()> {
    run(&SAMEBOY, Outputs::One)
}

#[test]
fn sameboy_runs_a_game_boy_color_game() -> anyhow::Result<()> {
    run(&SAMEBOY_COLOR, Outputs::One)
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
    Picture::new(&MGBA, Outputs::One)?.wait_for(&session, game.first, &started)?;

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
