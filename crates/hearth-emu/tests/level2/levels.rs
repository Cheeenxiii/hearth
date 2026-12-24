//! The level at which a game is drawn, from what its last starts showed (ADR 0048). The
//! software renderer stands for a GPU: only the direction of a change is checked, since the
//! speed of the machine that runs the test varies.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use rustix::process::Signal;

use crate::support::harness::{Game, Session};
use crate::test_core::{GPU_CONTENT, HEAVY_GPU_CONTENT, TestGames as _};
use crate::{SERIAL, shows_the_game};

/// The part of a start that is left out, a stretch of play, and what a busy machine adds.
const ONE_STRETCH: Duration = Duration::from_secs(10 + 15 + 2);
/// The stretches that a level more takes, which are more than a level less does.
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

/// Plays `content` for one stretch, on a GPU for which the first start is at the scale
/// `first`, then has the engine remember [`ENOUGH`] stretches like it. Returns the scale of
/// the next start.
fn next_scale(content: &[u8], gpu_power: &str, first: u32) -> anyhow::Result<u32> {
    let session = Session::start()?;
    let cache = tempfile::tempdir()?;
    let mut game = session.launch_at_a_level(content, gpu_power, cache.path())?;
    game.connect()?;
    ensure!(scales(&game)? == (first, first), "log:\n{}", game.log());
    session.capture_until(shows_the_game)?;
    thread::sleep(ONE_STRETCH);
    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());

    let remembered = only_file(&cache.path().join("levels"))?;
    let text = fs::read_to_string(&remembered)?;
    let mut table: toml::Table = text.parse()?;
    let stretches = table
        .get_mut("games")
        .and_then(toml::Value::as_table_mut)
        .and_then(|games| games.iter_mut().next())
        .and_then(|(_, game)| game.get_mut("stretches"))
        .with_context(|| format!("no stretches of play:\n{text}"))?;
    let measured = stretches.as_str().unwrap_or_default().to_owned();
    ensure!(measured.len() == 1, "{measured:?}; log:\n{}", game.log());
    *stretches = measured.repeat(ENOUGH).into();
    fs::write(&remembered, table.to_string())?;

    let game = session.launch_at_a_level(content, gpu_power, cache.path())?;
    game.connect()?;
    session.capture_until(shows_the_game)?;
    let (scale, reported) = scales(&game)?;
    ensure!(reported == first, "log:\n{}", game.log());
    Ok(scale)
}

fn only_file(directory: &Path) -> anyhow::Result<PathBuf> {
    let files = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    ensure!(files.len() == 1, "{files:?}");
    Ok(files[0].path())
}

#[test]
fn a_game_far_too_heavy_goes_down_a_level_at_its_next_start() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let scale = next_scale(HEAVY_GPU_CONTENT, "100", 2)?;
    ensure!(scale == 1, "it starts at {scale}");
    Ok(())
}

#[test]
fn a_light_game_goes_up_a_level_at_its_next_start() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let scale = next_scale(GPU_CONTENT, "unknown", 1)?;
    ensure!(scale == 2, "it starts at {scale}");
    Ok(())
}
