//! A game drawn with the GPU: the test core's picture, drawn by the core in the
//! rendering context the host gives it.

use std::thread;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use rustix::process::Signal;

use crate::support::harness::{Game, Session};
use crate::test_core::{GPU_CONTENT, LARGE_GPU_CONTENT, OFF_FRAME, TestGames as _};
use crate::{BLUE, GREEN, RED, SERIAL, WHITE, frame_count, saved_frame, source};

/// The core gets its context before its first frame, and loses it, still
/// current, before its game is unloaded.
fn ensure_context_outlives_the_game(game: &Game) -> anyhow::Result<()> {
    let log = game.log();
    let at = |line: &str| {
        log.find(line)
            .with_context(|| format!("no \"{line}\":\n{log}"))
    };
    let given = at("context given: OpenGL ES 3")?;
    let lost = at("context lost: OpenGL ES 3")?;
    ensure!(given < lost && lost < at("game unloaded")?, "log:\n{log}");
    Ok(())
}

#[test]
fn a_game_drawn_with_the_gpu_is_shown_paused_and_closed() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_with(GPU_CONTENT)?;
    let client = game.connect()?;
    let frame = session.capture_until(|frame| frame_count(frame) > 10)?;
    for (x, y, colour) in [
        (60, 40, RED),
        (180, 40, GREEN),
        (60, 120, BLUE),
        (180, 120, WHITE),
    ] {
        ensure!(source(&frame, x, y) == colour, "source pixel ({x}, {y})");
    }

    client.pause()?;
    thread::sleep(Duration::from_millis(200));
    let paused = session.capture()?;
    thread::sleep(Duration::from_millis(200));
    ensure!(
        source(&paused, 60, 40) == RED && session.capture()? == paused,
        "the picture changed while paused"
    );
    client.resume()?;
    let shown = frame_count(&paused);
    session.capture_until(|frame| frame_count(frame) > shown + 10)?;

    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    ensure_context_outlives_the_game(&game)
}

#[test]
fn a_frame_larger_than_the_framebuffer_ends_the_game_with_its_save_written() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_with(LARGE_GPU_CONTENT)?;
    let status = game.wait_own_exit()?;
    ensure!(status.code() == Some(4), "{status}; log:\n{}", game.log());
    let saved = saved_frame(&session.save_dir()?);
    ensure!(saved == Some(OFF_FRAME), "the save is from frame {saved:?}");
    ensure_context_outlives_the_game(&game)
}
