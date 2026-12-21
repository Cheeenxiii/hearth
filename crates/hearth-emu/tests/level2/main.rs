//! Level 2 scenarios: the real game host, with a test core, on the real
//! headless compositor and a private PipeWire graph.
//!
//! The test core (`test_core.c`) draws four coloured quadrants, a marker
//! that is green when it found a complete save at its first frame, and its
//! frame count in binary; it plays a 1 kHz tone, writes its save from
//! frame 120 and then stamps every frame's number into it, so the save
//! never settles and is committed only by the 5 s deadline or a forced
//! commit. The 240x160 picture is shown at 5x on the 1280x800 output,
//! centred: source pixel (x, y) covers screen pixels from (40 + 5x, 5y).

mod game_client;
mod harness;
mod pipewire;
mod shell;

use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, ensure};
use rustix::process::Signal;

use crate::harness::{Frame, Session, wait_until};
use crate::pipewire::{dominant_frequency, rms};

/// Scenarios share a few CPU cores with software rendering and real-time
/// audio; one at a time keeps their timing meaningful.
static SERIAL: Mutex<()> = Mutex::new(());

const SCALE: u32 = 5;
const LEFT: u32 = 40;
const SAVE_SIZE: usize = 8192;
const STAMP_SIZE: usize = 4;
const SAVE_FRAME: u32 = 120;
/// Frames the test core runs past the first change of its save before the
/// deadline commits it: 5 s at 60 fps.
const DEADLINE_FRAMES: u32 = 300;
const TONE_HZ: u32 = 1000;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// The screen pixel at the centre of source pixel (x, y).
fn source(frame: &Frame, x: u32, y: u32) -> [u8; 3] {
    frame.pixel(LEFT + SCALE * x + SCALE / 2, SCALE * y + SCALE / 2)
}

/// The frame count the test core shows.
fn frame_count(frame: &Frame) -> u32 {
    (0..24)
        .filter(|bit| source(frame, bit * 10 + 5, 156) == WHITE)
        .map(|bit| 1 << bit)
        .sum()
}

fn shows_the_game(frame: &Frame) -> bool {
    source(frame, 60, 40) == RED
}

/// The test core's tone, within the pitch the audio rate control may
/// apply while it settles.
fn is_the_tone(samples: &[f32]) -> bool {
    dominant_frequency(samples, 900, 1100).is_some_and(|hz| hz.abs_diff(TONE_HZ) <= TONE_HZ / 100)
}

/// The frame after which the test core's save in the newest generation of
/// the container in `save_dir` was taken, if that save is complete.
fn saved_frame(save_dir: &Path) -> Option<u32> {
    let data = harness::saved_ram(save_dir)?;
    if data.len() != SAVE_SIZE {
        return None;
    }
    let (body, stamp) = data.split_at(SAVE_SIZE - STAMP_SIZE);
    let complete = body
        .iter()
        .enumerate()
        .all(|(i, &b)| b == (i * 7 + 1) as u8);
    complete.then(|| u32::from_le_bytes([stamp[0], stamp[1], stamp[2], stamp[3]]))
}

#[test]
fn a_game_is_shown_and_heard() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    ensure!(client.state()? == "running");

    let frame = session.capture_until(shows_the_game)?;
    ensure!((frame.width, frame.height) == harness::OUTPUT_SIZE);
    for (x, y, colour) in [
        (60, 40, RED),
        (180, 40, GREEN),
        (60, 120, BLUE),
        (180, 120, WHITE),
    ] {
        ensure!(
            source(&frame, x, y) == colour,
            "source pixel ({x}, {y}) is not {colour:?}"
        );
    }
    // Pillarbox bars, and blocks of exactly 5x5 screen pixels.
    ensure!(frame.pixel(LEFT - 1, 400) == BLACK && frame.pixel(1240, 400) == BLACK);
    ensure!(frame.pixel(LEFT, 0) == RED && frame.pixel(LEFT + SCALE * 120 - 1, 0) == RED);
    ensure!(frame.pixel(LEFT + SCALE * 120, 0) == GREEN);
    ensure!(source(&frame, 16, 16) == BLACK, "no save was there to load");

    let first = frame_count(&frame);
    let later = frame_count(&session.capture_until(|f| frame_count(f) > first + 30)?);
    ensure!(later > first);

    let dump = session.audio().dump()?;
    ensure!(
        dump.contains("\"media.role\": \"Game\""),
        "no stream with media.role Game"
    );
    ensure!(
        dump.contains("\"application.id\": \"hearth-emu\""),
        "no stream of hearth-emu"
    );
    let recording = session.audio().record(&session.dir().join("play.wav"))?;
    thread::sleep(Duration::from_millis(1500));
    let capture = recording.stop()?;
    let start = capture.sound_start(0.05).unwrap_or(Duration::ZERO);
    let tone = capture.window(
        start + Duration::from_millis(300),
        start + Duration::from_millis(800),
    );
    ensure!(rms(&tone) > 0.1, "the tone is missing: rms {}", rms(&tone));
    ensure!(is_the_tone(&tone), "the tone is not 1 kHz");
    Ok(())
}

#[test]
fn pause_stops_the_game_and_its_sound() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let launched = Instant::now();
    let game = session.launch()?;
    let client = game.connect()?;
    let saves = session.save_dir()?;
    session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?;

    let recording = session.audio().record(&session.dir().join("pause.wav"))?;
    let recording_start = Instant::now();
    thread::sleep(Duration::from_millis(800));
    ensure!(
        saved_frame(&saves).is_none(),
        "the save was committed before the pause"
    );
    let watch = client.watch_state()?;
    client.pause()?;
    let paused_at = recording_start.elapsed();
    ensure!(client.state()? == "paused");
    ensure!(watch.next(harness::TIMEOUT)? == "paused");

    // The save is durable once Pause() returns, as of the last frame run.
    let frozen = saved_frame(&saves).context("no save after the pause")?;
    // The picture stays, frozen on that frame.
    session.capture_until(|f| frame_count(f) == frozen)?;
    thread::sleep(Duration::from_millis(500));
    let still = session.capture()?;
    ensure!(
        shows_the_game(&still) && frame_count(&still) == frozen,
        "the game ran while paused"
    );
    // Play time stops with the game, and pausing twice is harmless.
    let played = client.play_time()?;
    ensure!(
        (1..=launched.elapsed().as_secs()).contains(&played),
        "play time {played} s"
    );
    client.pause()?;
    // Longer than the property's one-second resolution.
    thread::sleep(Duration::from_millis(1100));
    ensure!(client.play_time()? == played, "play time ran while paused");

    let resumed_at = recording_start.elapsed();
    client.resume()?;
    ensure!(client.state()? == "running");
    // Captures stall the headless compositor while it encodes them, and the
    // game with it: none is taken while the sound is measured.
    thread::sleep(Duration::from_millis(1000));
    let capture = recording.stop()?;
    session.capture_until(|f| frame_count(f) > frozen + 30)?;

    let ms = Duration::from_millis;
    let before = capture.window(paused_at - ms(500), paused_at - ms(100));
    ensure!(
        rms(&before) > 0.1,
        "no tone before the pause: rms {}",
        rms(&before)
    );
    // Buffered audio is discarded at pause, not played out.
    let during = capture.window(paused_at + ms(100), resumed_at);
    ensure!(
        rms(&during) < 0.001,
        "sound while paused: rms {}",
        rms(&during)
    );
    let after = capture.window(resumed_at + ms(300), resumed_at + ms(700));
    ensure!(
        rms(&after) > 0.1,
        "no tone after resuming: rms {}",
        rms(&after)
    );
    ensure!(is_the_tone(&after), "the tone is not 1 kHz after resuming");
    Ok(())
}

#[test]
fn sigterm_writes_the_save_and_exits_normally() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch()?;
    game.connect()?;
    let saves = session.save_dir()?;
    // Past frame 124, when the save is complete in memory, and before the
    // deadline commits it.
    let shown = frame_count(&session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?);
    ensure!(
        saved_frame(&saves).is_none(),
        "the save was committed early"
    );
    game.signal(Signal::TERM)?;
    game.wait_notification("STOPPING=1")?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    let saved = saved_frame(&saves).context("no save after SIGTERM")?;
    ensure!(
        saved >= shown,
        "the save is from frame {saved}, before {shown}"
    );
    Ok(())
}

#[test]
fn a_save_survives_a_crash_during_play() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let mut game = session.launch()?;
    game.connect()?;
    // Written during play, without any pause or stop, by the deadline: the
    // save never settles.
    wait_until(|| saved_frame(&saves).is_some(), "the save")?;
    game.signal(Signal::KILL)?;
    game.wait_exit()?;
    let saved = saved_frame(&saves).context("the save is gone")?;
    let deadline = SAVE_FRAME + DEADLINE_FRAMES;
    ensure!(
        saved.abs_diff(deadline) <= 2,
        "committed after frame {saved}, not at the deadline"
    );
    // A file the core wrote itself lands in the engine's core directory.
    let core_file = std::fs::read(saves.join("core/core.sav"))?;
    ensure!(core_file.len() == SAVE_SIZE - STAMP_SIZE);

    let game = session.launch()?;
    game.connect()?;
    let frame = session.capture_until(shows_the_game)?;
    ensure!(
        source(&frame, 16, 16) == GREEN,
        "the saved game was not loaded"
    );
    Ok(())
}

#[test]
fn a_pause_whose_save_cannot_be_written_reports_it_and_the_game_goes_on() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    // A directory where the first generation goes: every commit fails.
    let saves = session.save_dir()?;
    std::fs::create_dir_all(saves.join("save.0/occupied"))?;
    let game = session.launch()?;
    let client = game.connect()?;
    ensure!(client.save_error()?.is_empty());
    session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?;

    client.pause()?;
    ensure!(client.state()? == "paused");
    ensure!(client.save_error()? == "failed", "log:\n{}", game.log());
    ensure!(saved_frame(&saves).is_none());

    client.resume()?;
    let resumed = session.capture()?;
    session.capture_until(|f| frame_count(f) > frame_count(&resumed) + 30)?;
    ensure!(client.save_error()? == "failed");

    client.pause()?;
    ensure!(client.save_error()? == "failed", "log:\n{}", game.log());
    std::fs::remove_dir_all(saves.join("save.0"))?;
    client.pause()?;
    ensure!(client.state()? == "paused");
    ensure!(client.save_error()?.is_empty(), "log:\n{}", game.log());
    saved_frame(&saves).context("the retry did not write the save")?;
    Ok(())
}

#[test]
fn a_game_that_ends_with_its_save_unwritten_exits_with_status_7() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let saves = session.save_dir()?;
    std::fs::create_dir_all(saves.join("save.0/occupied"))?;
    let mut game = session.launch()?;
    game.connect()?;
    session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?;
    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 7, "log:\n{}", game.log());
    Ok(())
}

#[test]
fn content_the_core_refuses_exits_with_status_2() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_with(b"not a game")?;
    ensure!(game.exit_code()? == 2, "log:\n{}", game.log());
    ensure!(!game.unit_dir().join("run/game.sock").exists());
    Ok(())
}

#[test]
fn losing_the_compositor_writes_the_save_and_exits_with_status_6() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut session = Session::start()?;
    let mut game = session.launch()?;
    game.connect()?;
    let saves = session.save_dir()?;
    let shown = frame_count(&session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?);
    ensure!(
        saved_frame(&saves).is_none(),
        "the save was committed early"
    );
    session.kill_compositor()?;
    ensure!(game.exit_code()? == 6, "log:\n{}", game.log());
    let saved = saved_frame(&saves).context("no save after losing the compositor")?;
    ensure!(
        saved >= shown,
        "the save is from frame {saved}, before {shown}"
    );
    Ok(())
}
