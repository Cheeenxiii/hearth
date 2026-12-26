//! The level at which a game is drawn, from what its last starts showed (ADR 0048). The
//! software renderer stands for a GPU: only the direction of a change is checked, since the
//! speed of the machine that runs the test varies.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use rustix::process::Signal;

use crate::support::harness::{Game, Session, wait_until};
use crate::test_core::{GPU_CONTENT, HEAVY_GPU_CONTENT, TestGames as _};
use crate::{SERIAL, frame_count, shows_the_game};

/// The part of a start that is left out.
const LEFT_OUT: Duration = Duration::from_secs(10);
/// A stretch of play, and what a busy machine adds.
const ONE_STRETCH: Duration = Duration::from_secs(15 + 2);
/// The stretches that a level more takes.
const ENOUGH: usize = 20;

/// The scale that the game host chose, and the one that the driver's report gives.
fn scales(game: &Game) -> anyhow::Result<(u32, u32)> {
    let log = game.log();
    let line = log
        .lines()
        .find(|line| line.contains("level chosen"))
        .with_context(|| format!("no level chosen:\n{log}"))?;
    let field = |name: &str| {
        line.split_ascii_whitespace()
            .find_map(|field| field.strip_prefix(name)?.parse().ok())
            .with_context(|| format!("no {name} in {line}"))
    };
    Ok((field("scale=")?, field("reported=")?))
}

/// Plays `content` on a GPU of which nothing is known until a stretch is remembered, then has
/// the engine remember [`ENOUGH`] stretches with time to spare: whether this machine has it is
/// not what is tested. Returns the scale of the next start.
fn next_scale(session: &Session, content: &[u8]) -> anyhow::Result<u32> {
    let cache = tempfile::tempdir()?;
    let mut game = session.launch_at_a_level(content, "unknown", cache.path())?;
    game.connect()?;
    ensure!(scales(&game)? == (1, 1), "log:\n{}", game.log());
    session.capture_until(shows_the_game)?;
    thread::sleep(LEFT_OUT + ONE_STRETCH);
    close(&mut game)?;

    let remembered = only_file(&cache.path().join("levels"))?;
    let text = fs::read_to_string(&remembered)?;
    let mut table: toml::Table = text.parse()?;
    let stretches = table
        .get_mut("games")
        .and_then(toml::Value::as_table_mut)
        .and_then(|games| games.iter_mut().next())
        .and_then(|(_, game)| game.get_mut("stretches"))
        .with_context(|| format!("no stretches of play:\n{text}"))?;
    ensure!(
        stretches
            .as_str()
            .is_some_and(|measured| !measured.is_empty()),
        "nothing was measured:\n{text}\n{}",
        game.log()
    );
    *stretches = "+".repeat(ENOUGH).into();
    fs::write(&remembered, table.to_string())?;

    let game = session.launch_at_a_level(content, "unknown", cache.path())?;
    game.connect()?;
    session.capture_until(shows_the_game)?;
    Ok(scales(&game)?.0)
}

fn close(game: &mut Game) -> anyhow::Result<()> {
    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    Ok(())
}

fn only_file(directory: &Path) -> anyhow::Result<PathBuf> {
    let files = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    ensure!(files.len() == 1, "{files:?}");
    Ok(files[0].path())
}

/// It is so late that it does not wait for the next start, which remembers.
#[test]
fn a_game_far_too_heavy_goes_down_a_level_in_play() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let cache = tempfile::tempdir()?;
    let mut game = session.launch_at_a_level(HEAVY_GPU_CONTENT, "100", cache.path())?;
    game.connect()?;
    ensure!(scales(&game)? == (2, 2), "log:\n{}", game.log());
    thread::sleep(LEFT_OUT);
    wait_until(
        || game.log().contains("level lowered in play scale=1"),
        "a lighter level",
    )
    .with_context(|| game.log())?;
    let shown = frame_count(&session.capture()?);
    session.capture_until(|frame| shows_the_game(frame) && frame_count(frame) > shown)?;
    close(&mut game)?;

    let game = session.launch_at_a_level(HEAVY_GPU_CONTENT, "100", cache.path())?;
    game.connect()?;
    ensure!(scales(&game)? == (1, 2), "log:\n{}", game.log());
    Ok(())
}

#[test]
fn a_game_with_time_to_spare_goes_up_a_level_at_its_next_start() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let scale = next_scale(&Session::start()?, GPU_CONTENT)?;
    ensure!(scale == 2, "it starts at {scale}");
    Ok(())
}
