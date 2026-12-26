//! The tests of the PSP, with the game of `hearth-test-psp`.

use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail, ensure};
use hearth_games::GameButton;
use hearth_test_psp::{
    AGAIN, ASK, AUTOSAVE, COUNT, CRASH, FIRST, HEAVY, QUIT, SAVE_FILE, SAVED, SCREEN, SIGNATURE,
    WRITE, WRITTEN, disc, game, program,
};
use rustix::process::Signal;

use crate::controls::{self, Control};
use crate::games::{BLACK, Rgb};
use crate::machine::Machine;
use crate::support::harness::{self, Frame, Game, Launch, Session, wait_until};
use crate::video::layout;
use crate::{SERIAL, core_library, game_loaded_field, manifest_arguments};

pub const CORE: &str = "ppsspp";
const FILE_NAME: &str = "game.cso";

/// The power of a GPU, as the shell gives it to the game host, that draws three
/// times the console's screen, which covers the output's.
const GPU_POWER: &str = "1638";

/// The nub at rest.
const CENTRE: [u8; 2] = [0x80; 2];

/// Every control of the player's controller, the buttons of the console it
/// presses and where it puts the nub, from left to right and from top to bottom.
pub const CONTROLS: [(Control, u16, [u8; 2]); 24] = [
    (controls::SELECT, 0x0001, CENTRE),
    (controls::START, 0x0008, CENTRE),
    (controls::UP, 0x0010, CENTRE),
    (controls::RIGHT, 0x0020, CENTRE),
    (controls::DOWN, 0x0040, CENTRE),
    (controls::LEFT, 0x0080, CENTRE),
    (controls::L1, 0x0100, CENTRE),
    (controls::R1, 0x0200, CENTRE),
    (controls::NORTH, 0x1000, CENTRE),
    (controls::EAST, 0x2000, CENTRE),
    (controls::SOUTH, 0x4000, CENTRE),
    (controls::WEST, 0x8000, CENTRE),
    (controls::L2, 0, CENTRE),
    (controls::R2, 0, CENTRE),
    (controls::L3, 0, CENTRE),
    (controls::R3, 0, CENTRE),
    (controls::STICK_UP, 0, [0x80, 0]),
    (controls::STICK_DOWN, 0, [0x80, 0xFF]),
    (controls::STICK_LEFT, 0, [0, 0x80]),
    (controls::STICK_RIGHT, 0, [0xFF, 0x80]),
    (controls::RIGHT_STICK_UP, 0x0010, CENTRE),
    (controls::RIGHT_STICK_RIGHT, 0x0020, CENTRE),
    (controls::RIGHT_STICK_DOWN, 0x0040, CENTRE),
    (controls::RIGHT_STICK_LEFT, 0x0080, CENTRE),
];

/// The marks on the console, and the buttons they press.
pub const MARKS: [(GameButton, u32); 8] = [
    (GameButton::Select, 0x0001),
    (GameButton::Start, 0x0008),
    (GameButton::L, 0x0100),
    (GameButton::R, 0x0200),
    (GameButton::Triangle, 0x1000),
    (GameButton::Circle, 0x2000),
    (GameButton::Cross, 0x4000),
    (GameButton::Square, 0x8000),
];

/// The three colours of the screen, from the top.
fn screen(run: Rgb, buttons: u16, [x, y]: [u8; 2]) -> [Rgb; 3] {
    let [low, high] = buttons.to_le_bytes();
    [run, [low, high, x], [y, 0, 0]]
}

/// Runs frames until the game shows `expected` on its screen.
fn run_until(machine: &mut Machine, expected: [Rgb; 3]) -> anyhow::Result<()> {
    const LIMIT: usize = 600;
    let mut seen = None;
    for _ in 0..LIMIT {
        machine.run(1)?;
        // The picture is black while the core starts the game, on another thread.
        if let Some((width, pixels)) = machine.drawn()? {
            let (width, height) = (width as usize, pixels.len() / width as usize);
            let shown = [2, 5, 7].map(|eighth| pixels[(height * eighth / 8 * 2 + 1) * width / 2]);
            if shown == expected {
                return Ok(());
            }
            seen = Some(shown);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    bail!("expected {expected:02x?} within {LIMIT} frames, saw {seen:02x?}")
}

fn start() -> anyhow::Result<Machine> {
    let pads = vec![controls::controller(CORE)?];
    let mut machine = Machine::load(CORE, FILE_NAME, game(None), pads)?;
    run_until(&mut machine, screen(FIRST, 0, CENTRE))?;
    Ok(machine)
}

#[test]
fn psp_controls() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = start()?;
    for (control, buttons, nub) in CONTROLS {
        machine.player.pads[0].apply(control.event(true));
        run_until(&mut machine, screen(FIRST, buttons, nub))
            .with_context(|| format!("{control:?}"))?;
        machine.player.pads[0].apply(control.event(false));
        run_until(&mut machine, screen(FIRST, 0, CENTRE))
            .with_context(|| format!("{control:?} let go"))?;
    }
    Ok(())
}

#[test]
fn psp_speed_and_sound() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    controls::check_machine_speed_and_sound(&mut start()?, 59.94)
}

/// Where an output shows the picture.
fn picture() -> layout::Rect {
    let (width, height) = harness::OUTPUT_SIZE;
    layout::fit(width, height, SCREEN.0 as f32 / SCREEN.1 as f32)
}

/// Whether an output shows the picture at `rect`, black around it, with
/// `colours` from its top.
fn shows(frame: &Frame, rect: layout::Rect, colours: [Rgb; 3]) -> bool {
    let (left, right) = (rect.x, rect.right() - 1);
    let row = |eighths: u32| rect.y + rect.height * eighths / 8;
    let bands = [(0, 4), (4, 6), (6, 8)].map(|(first, last)| (row(first), row(last) - 1));
    let filled = bands.iter().zip(colours).all(|(&(first, last), colour)| {
        // The edges between two colours are mixed.
        let first = if first == rect.y { first } else { first + 2 };
        let last = if last == rect.bottom() - 1 {
            last
        } else {
            last - 2
        };
        [left, right]
            .iter()
            .all(|&x| frame.pixel(x, first) == colour && frame.pixel(x, last) == colour)
    });
    let around = [rect.y - 1, rect.bottom()];
    filled && around.iter().all(|&y| frame.pixel(left, y) == BLACK)
}

/// Whether the save file is there and whole.
fn is_saved(session: &Session) -> bool {
    session.save_dir().is_ok_and(|directory| {
        std::fs::read(directory.join("core").join(SAVE_FILE)).is_ok_and(|bytes| bytes == SIGNATURE)
    })
}

/// Starts the game host on the file as the shell does.
fn start_game(session: &Session, content: &[u8]) -> anyhow::Result<Game> {
    start_game_with(session, content, GPU_POWER, None)
}

fn start_game_with(
    session: &Session,
    content: &[u8],
    gpu_power: &str,
    cache: Option<&Path>,
) -> anyhow::Result<Game> {
    let mut arguments = manifest_arguments(CORE)?;
    arguments.extend(["--gpu-power", gpu_power].map(str::to_owned));
    session.start_game(&Launch {
        core: &core_library(CORE)?,
        system: "psp",
        file_name: FILE_NAME,
        content,
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache,
    })
}

#[test]
fn ppsspp_runs_a_psp_game_and_finds_its_save_again() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let content = game(None);
    // Without the power of the GPU, the game is drawn at its console's own size.
    for (run, gpu_power, scale) in [(FIRST, "unknown", 1), (AGAIN, GPU_POWER, 3)] {
        let mut game = start_game_with(&session, &content, gpu_power, None)?;
        game.connect()?;
        let size = ["width", "height"].map(|name| game_loaded_field(&game, name));
        let [Ok(width), Ok(height)] = size else {
            bail!("no size of the picture:\n{}", game.log());
        };
        ensure!(
            (width as u32, height as u32) == (SCREEN.0 * scale, SCREEN.1 * scale),
            "{width}x{height}"
        );
        let expected = |frame: &Frame| shows(frame, picture(), screen(run, 0, CENTRE));
        session
            .capture_until(expected)
            .with_context(|| format!("log:\n{}", game.log()))?;
        wait_until(|| is_saved(&session), "the save file")?;
        game.signal(Signal::TERM)?;
        ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
        ensure!(is_saved(&session), "the save is gone after the game");
        ensure!(
            !game.log().contains("core message"),
            "the core has something to say:\n{}",
            game.log()
        );
        let warnings = crate::environment_warnings(&game);
        ensure!(warnings.is_empty(), "{}", warnings.join("\n"));
    }
    Ok(())
}

#[test]
fn ppsspp_draws_at_the_scale_of_each_level() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    Machine::check_levels(CORE, FILE_NAME, &game(None), SCREEN)
}

#[test]
fn ppsspp_goes_down_a_level_in_play() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    Machine::check_levels_go_down(CORE, FILE_NAME, &game(None), SCREEN)
}

/// A game that quits ends the game host as the player would.
#[test]
fn a_game_that_quits_ends() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_game(&session, &game(Some(&QUIT)))?;
    let status = game.wait_own_exit()?;
    ensure!(status.success(), "{status}; log:\n{}", game.log());
    ensure!(is_saved(&session), "the save is gone");
    Ok(())
}

/// A crash, which the shell tells the player, is not the end of the game.
#[test]
fn a_game_that_crashes_is_a_crash() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_game(&session, &game(Some(&CRASH)))?;
    let status = game.wait_own_exit()?;
    ensure!(
        status.signal() == Some(libc::SIGABRT) && game.log().contains("The game crashed"),
        "{status}; log:\n{}",
        game.log()
    );
    ensure!(is_saved(&session), "the save is gone");
    Ok(())
}

/// A disc whose program is not one is refused, as any file the core cannot play.
#[test]
fn a_disc_without_a_program_is_refused() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_game(&session, &disc::cso(&[0xA5; 0x1000]))?;
    ensure!(game.exit_code()? == 2, "log:\n{}", game.log());
    Ok(())
}

/// A host that cannot open its window unloads the game before a first frame.
#[test]
fn a_psp_game_closes_before_its_first_frame() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    drop(Machine::load(CORE, FILE_NAME, game(None), Vec::new())?);
    Ok(())
}

/// The disc plays in every kind of file that the library imports.
#[test]
fn a_psp_game_runs_from_an_image_and_a_chd_file() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let image = disc::iso(&program(None));
    let chd = disc::chd(&image);
    for (name, content) in [("game.iso", image), ("game.chd", chd)] {
        let pads = vec![controls::controller(CORE)?];
        let mut machine = Machine::load(CORE, name, content, pads)?;
        run_until(&mut machine, screen(FIRST, 0, CENTRE)).context(name)?;
    }
    Ok(())
}

#[test]
fn a_psp_game_pauses_and_resumes() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = start_game(&session, &game(Some(&COUNT)))?;
    let client = game.connect()?;
    let picture = picture();
    let count = |frame: &Frame| frame.pixel(picture.x, picture.y);
    let runs = || -> anyhow::Result<Rgb> {
        let before = count(&session.capture()?);
        session
            .capture_until(|frame| ![BLACK, before].contains(&count(frame)))
            .map(|frame| count(&frame))
    };
    runs()?;
    client.pause()?;
    // The last frame may still be on its way to the screen.
    std::thread::sleep(Duration::from_millis(200));
    let paused = count(&session.capture()?);
    std::thread::sleep(Duration::from_millis(200));
    ensure!(count(&session.capture()?) == paused, "it runs while paused");
    client.resume()?;
    runs()?;
    Ok(())
}

/// What the game writes in a frame is in the file when the host has run it, and the
/// game goes no further on its own: a pause leaves no write under way.
#[test]
fn a_psp_game_writes_nothing_between_two_frames() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = Machine::load(CORE, FILE_NAME, game(Some(&WRITE)), Vec::new())?;
    let file = machine.save_directory().join(SAVE_FILE);
    let written = || std::fs::metadata(&file).map_or(0, |file| file.len());
    for _ in 0..30 {
        machine.run(1)?;
        let after = written();
        ensure!(after % WRITTEN == 0, "half a write: {after} bytes");
        std::thread::sleep(Duration::from_millis(10));
        ensure!(written() == after, "the game went on");
    }
    ensure!(written() >= 3 * WRITTEN, "it hardly wrote: {}", written());
    Ok(())
}

/// So is what the console's own function saves, which many games save with.
///
/// The console encrypts the data, after 16 bytes to read them with.
#[test]
fn a_save_of_the_console_is_whole_after_its_frame() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = Machine::load(CORE, FILE_NAME, game(Some(&AUTOSAVE)), Vec::new())?;
    let directory = machine.save_directory().join(SAVED);
    for _ in 0..300 {
        machine.run(1)?;
        if directory.exists() {
            let read = |name| std::fs::read(directory.join(name)).context(name);
            let data = read("DATA.BIN")?;
            ensure!(
                data.len() == 16 + SIGNATURE.len(),
                "{} bytes of data",
                data.len()
            );
            ensure!(read("PARAM.SFO")?.starts_with(b"\0PSF"));
            return Ok(());
        }
    }
    bail!("no save")
}

/// The console's own dialogs, which many games save with, are written in letters
/// that Hearth has the core draw from a free font.
#[test]
fn a_dialog_of_the_console_can_be_read() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let cache = tempfile::tempdir()?;
    let mut game = start_game_with(&session, &game(Some(&ASK)), GPU_POWER, Some(cache.path()))?;
    game.connect()?;
    // The question with its answers, and the buttons to press, in pixels of the
    // console.
    let texts = [(150, 105, 180, 60), (180, 255, 130, 16)];
    session
        .capture_until(|frame| texts.iter().all(|&text| has_letters(frame, text)))
        .with_context(|| format!("log:\n{}", game.log()))?;

    // What the core learnt to draw the dialog with is no part of the saves.
    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    ensure!(
        cache
            .path()
            .join("shaders/HRTH00001.glshadercache")
            .is_file()
    );
    ensure!(!session.save_dir()?.join("core/PSP/SYSTEM/CACHE").exists());
    Ok(())
}

/// Whether some of the rectangle, but not most of it, is white.
fn has_letters(frame: &Frame, (x, y, width, height): (u32, u32, u32, u32)) -> bool {
    let picture = picture();
    let scale = |length: u32| length * picture.width / 480;
    let white = (0..scale(height))
        .flat_map(|row| (0..scale(width)).map(move |column| (column, row)))
        .filter(|(column, row)| {
            let colour = frame.pixel(picture.x + scale(x) + column, picture.y + scale(y) + row);
            colour.iter().all(|&level| level > 0xE0)
        })
        .count();
    let share = white as f32 / (scale(width) * scale(height)) as f32;
    (0.01..0.5).contains(&share)
}

/// The game that the level 3 scenario plays costs the GPU far more while Triangle is held, and
/// shows the same picture.
#[test]
fn a_psp_game_draws_far_more_while_a_button_is_held() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let pads = vec![controls::controller(CORE)?];
    let mut machine = Machine::load(CORE, FILE_NAME, game(Some(&HEAVY)), pads)?;
    let lasts = |machine: &mut Machine, buttons| -> anyhow::Result<Duration> {
        run_until(machine, screen(FIRST, buttons, CENTRE))?;
        let begun = Instant::now();
        for _ in 0..10 {
            machine.run(1)?;
            // Reading the picture waits for the GPU.
            machine.drawn()?;
        }
        Ok(begun.elapsed())
    };
    let light = lasts(&mut machine, 0)?;
    machine.player.pads[0].apply(controls::NORTH.event(true));
    let heavy = lasts(&mut machine, 0x1000)?;
    ensure!(heavy > light * 5, "{light:?}, then {heavy:?}");
    Ok(())
}
