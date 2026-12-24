//! Scenarios that run SwanStation, the PlayStation core, in the real game
//! host with a disc of the tests ([`hearth_test_ps1`]), on the real headless
//! compositor ([ADR 0022](../../../../../docs/adr/0022-libretro-cores.md),
//! "Acceptance"). The console starts with the free BIOS built into the core,
//! without its opening screen. The scenarios of this file run the game host;
//! [`controls`] and [`disc_change`] run the core in this process ([`console`]).
//!
//! `HEARTH_CORES_DIR` names the directory of the built cores, as for the
//! `cores` target. Run it with `cargo test -p hearth-emu --test cores-ps1`.

mod console;
mod controls;
mod disc_change;
#[path = "../../../src/discs.rs"]
mod discs;
#[path = "../../../src/video/layout.rs"]
#[allow(
    dead_code,
    reason = "the host's layout code, of which the test uses `fit`"
)]
mod layout;
#[path = "../../../src/libretro/mod.rs"]
#[allow(
    dead_code,
    unused_imports,
    reason = "the host's libretro code, of which the tests run a core"
)]
mod libretro;
mod pads;
// The paths below are relative to this file rather than to a directory `input`.
#[path = "."]
mod input {
    //! The host's controller code, without the evdev devices.
    #![allow(dead_code, reason = "the tests have no stylus")]
    #[path = "../../../src/input/layout.rs"]
    pub mod layout;
    #[path = "../../../src/input/pad.rs"]
    pub mod pad;
}
#[path = "../../support/mod.rs"]
#[allow(
    dead_code,
    reason = "the level 2 target uses all of the harness, this one its game, picture, sound and save parts"
)]
mod support;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, ensure};
use hearth_games::Engine;
use hearth_test_pipewire::dominant_frequency;
use hearth_test_ps1::disc::IMAGE_NAME;
use hearth_test_ps1::game::{self, Rgb, Television};
use rustix::process::Signal;

use crate::support::harness::{self, Frame, Game as Running, Launch, Session, wait_until};

/// One game at a time: they share a few CPU cores with software rendering
/// and real-time audio.
static SERIAL: Mutex<()> = Mutex::new(());

/// Upper bound for the game's first picture on a machine that renders in
/// software.
const BOOT_TIMEOUT: Duration = Duration::from_secs(30);

/// Time between two captures of the output, each of which takes the
/// compositor away from the game.
const CAPTURE_INTERVAL: Duration = Duration::from_millis(500);

/// What the player sees of the signal of a television.
struct Visible {
    television: Television,
    /// Lines of the core's cropped picture.
    lines: u32,
    /// Line of the game's frame buffer at the top of the cropped picture,
    /// negative where the picture starts below it.
    first: i32,
    frames_per_second: f64,
}

const NTSC: Visible = Visible {
    television: Television::Ntsc,
    lines: 224,
    first: 8,
    frames_per_second: 59.82,
};

const PAL: Visible = Visible {
    television: Television::Pal,
    lines: 268,
    first: -6,
    frames_per_second: 49.75,
};

/// The display aspect of a television, whatever the resolution.
const ASPECT: f32 = 4.0 / 3.0;

impl Visible {
    /// The colour on the output of the pixel `(x, y)` of the game's frame
    /// buffer, at its centre.
    fn pixel(&self, frame: &Frame, x: u32, y: u32) -> Rgb {
        let (width, height) = harness::OUTPUT_SIZE;
        let rect = layout::fit(width, height, ASPECT);
        let line = y.saturating_add_signed(-self.first);
        frame.pixel(
            rect.x + (2 * x + 1) * rect.width / (2 * game::WIDTH),
            rect.y + (2 * line + 1) * rect.height / (2 * self.lines),
        )
    }

    /// The first difference between `frame` and the game's pattern on
    /// `background` with no button pressed, or a pixel of the lines a
    /// television hides.
    fn difference(&self, frame: &Frame, background: Rgb) -> Option<String> {
        let (bars_x, bars_y) = game::BARS_AT;
        let bars = (0..).zip(game::BARS).map(|(bar, colour)| {
            let x = bars_x + bar * game::BAR_WIDTH + game::BAR_WIDTH / 2;
            (x, bars_y + game::BARS_HEIGHT / 2, colour)
        });
        let (buttons_x, buttons_y) = game::BUTTONS_AT;
        let half = game::BUTTON_SIZE / 2;
        let buttons = (0..16).map(|button| {
            let x = buttons_x + button * game::BUTTON_PITCH + half;
            (x, buttons_y + half, game::RELEASED)
        });
        let edges = [(2, 10), (316, 10), (2, 228), (316, 228)].map(|(x, y)| (x, y, background));
        let pattern = edges
            .into_iter()
            .chain(bars)
            .chain(buttons)
            .find_map(|(x, y, expected)| {
                let seen = self.pixel(frame, x, y);
                (!close(seen, expected))
                    .then(|| format!("({x}, {y}) of the game is {seen:?}, not {expected:?}"))
            });
        pattern.or_else(|| {
            (0..frame.height)
                .flat_map(|y| (0..frame.width).map(move |x| (x, y)))
                .find(|&(x, y)| close(frame.pixel(x, y), game::OVERSCAN))
                .map(|at| format!("{at:?} of the output shows a line a television hides"))
        })
    }

    /// Waits until the output shows the game's pattern on `background`.
    fn wait_for(&self, session: &Session, background: Rgb, game: &Running) -> anyhow::Result<()> {
        let deadline = Instant::now() + BOOT_TIMEOUT;
        while let Some(difference) = self.difference(&session.capture()?, background) {
            ensure!(
                Instant::now() < deadline,
                "after {BOOT_TIMEOUT:?}, {difference}; log:\n{}",
                game.log()
            );
            thread::sleep(CAPTURE_INTERVAL);
        }
        Ok(())
    }
}

/// Whether two colours are the same but for the rounding of the console's 5
/// bits per channel, which the core puts out as RGB565.
fn close(a: Rgb, b: Rgb) -> bool {
    a.into_iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 8)
}

fn core_library() -> anyhow::Result<PathBuf> {
    let directory = std::env::var_os("HEARTH_CORES_DIR")
        .context("HEARTH_CORES_DIR is not set: it names the directory of the built cores")?;
    let library = PathBuf::from(directory).join("swanstation_libretro.so");
    ensure!(library.is_file(), "{} is missing", library.display());
    Ok(library)
}

fn manifest() -> anyhow::Result<Engine> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cores/swanstation/engine.toml");
    let manifest = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    Engine::parse("swanstation", &manifest).with_context(|| path.display().to_string())
}

/// The values the core's engine manifest gives for `flag`: the ones the shell
/// passes to the game host.
fn manifest_values(flag: &str) -> anyhow::Result<Vec<String>> {
    Ok(manifest()?
        .flag_values(flag)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// The arguments of the engine manifest that set the core.
fn manifest_arguments() -> anyhow::Result<Vec<String>> {
    let mut arguments = Vec::new();
    for flag in ["--option", "--controller"] {
        for value in manifest_values(flag)? {
            arguments.extend([flag.to_owned(), value]);
        }
    }
    Ok(arguments)
}

/// Checks the frame rate the core reported at load.
fn check_rate(game: &Running, expected: f64) -> anyhow::Result<()> {
    let log = game.log();
    let rate: f64 = log
        .lines()
        .find(|line| line.contains("game loaded"))
        .and_then(|line| {
            line.split_whitespace()
                .find_map(|word| word.strip_prefix("fps="))
        })
        .and_then(|rate| rate.parse().ok())
        .with_context(|| format!("no frame rate in the log:\n{log}"))?;
    ensure!(
        (rate - expected).abs() < 0.1,
        "{rate} frames per second, expected {expected}"
    );
    Ok(())
}

/// Checks that the game's tone is heard, at its pitch.
fn check_tone(session: &Session) -> anyhow::Result<()> {
    let recording = session.audio().record(&session.dir().join("tone.wav"))?;
    thread::sleep(Duration::from_secs(2));
    let capture = recording.stop()?;
    let samples = capture.window(Duration::from_millis(500), Duration::from_millis(1500));
    let frequency = dominant_frequency(&samples, 200, 800);
    ensure!(
        frequency.is_some_and(|frequency| frequency.abs_diff(game::TONE_FREQUENCY) <= 5),
        "heard {frequency:?} Hz, expected {}",
        game::TONE_FREQUENCY
    );
    Ok(())
}

/// Checks that the core declared every option and controller of the manifest.
fn check_arguments(game: &Running) -> anyhow::Result<()> {
    let log = game.log();
    let warnings: Vec<_> = log
        .lines()
        .filter(|line| line.contains("WARN") && line.contains("libretro::"))
        .collect();
    ensure!(warnings.is_empty(), "{}", warnings.join("\n"));
    Ok(())
}

fn run(visible: &Visible) -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let library = core_library()?;
    let arguments = manifest_arguments()?;
    let disc = game::disc(visible.television)?;
    let companions = [(IMAGE_NAME, disc.image.as_slice())];
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let launch = Launch {
        core: &library,
        system: "ps1",
        file_name: "game.cue",
        content: &disc.cue,
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache: None,
    };
    let is_saved = || hearth_test_save::saved_ram(&saves).is_some_and(|card| game::is_saved(&card));

    let mut first = session.start_game_with(&launch, &companions)?;
    let client = first.connect()?;
    check_rate(&first, visible.frames_per_second)?;
    visible.wait_for(&session, game::FIRST, &first)?;
    check_tone(&session)?;
    wait_until(is_saved, "the memory card to be committed")
        .with_context(|| format!("log:\n{}", first.log()))?;

    client.pause()?;
    ensure!(client.state()? == "paused");
    client.resume()?;
    ensure!(client.state()? == "running");
    visible.wait_for(&session, game::FIRST, &first)?;

    first.signal(Signal::TERM)?;
    first.wait_notification("STOPPING=1")?;
    ensure!(first.exit_code()? == 0, "log:\n{}", first.log());
    ensure!(is_saved(), "the memory card is gone after SIGTERM");

    let second = session.start_game_with(&launch, &companions)?;
    second.connect()?;
    visible.wait_for(&session, game::AGAIN, &second)?;

    check_arguments(&first)?;
    check_arguments(&second)
}

/// The disc of a `.chd` file plays as the one of a sheet does.
#[test]
fn swanstation_runs_a_disc_in_one_file() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.start_game(&Launch {
        core: &core_library()?,
        system: "ps1",
        file_name: "game.chd",
        content: &game::disc(Television::Ntsc)?.chd(),
        options: &manifest_arguments()?
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        cache: None,
    })?;
    game.connect()?;
    NTSC.wait_for(&session, game::FIRST, &game)
}

#[test]
fn swanstation_runs_an_american_disc() -> anyhow::Result<()> {
    run(&NTSC)
}

#[test]
fn swanstation_runs_a_european_disc() -> anyhow::Result<()> {
    run(&PAL)
}
