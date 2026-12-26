//! The capture of a game's sound, on a private PipeWire graph with the real WirePlumber: the
//! game, the other programs and the capture are processes of their own.

mod support;

use std::thread;
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use hearth_test_pipewire::{Recording, SAMPLE_RATE};

use support::{Console, RATE, has_exactly, wait_until};

/// The level at which `examples/player.rs` plays.
const LEVEL: f64 = 0.25;
/// That of a channel which stereo has no place for.
const MIXED_DOWN: f64 = LEVEL * std::f64::consts::FRAC_1_SQRT_2;

const SURROUND: &str = "FL FR FC LFE RL RR";
const SURROUND_SINK: &str = "receiver";

/// What the console plays, for a while.
fn on_the_console(recording: Recording) -> Result<Vec<f32>> {
    thread::sleep(Duration::from_millis(1500));
    let recorded = recording.stop()?;
    let end = recorded.duration();
    let half = Duration::from_millis(500);
    Ok(recorded.window(end.saturating_sub(half), end))
}

/// Waits until the left speaker of the console has `tones`, at the level of the player.
fn expect_on_the_console(console: &Console, tones: &[u32]) -> Result<()> {
    let expected: Vec<_> = tones.iter().map(|tone| (*tone, LEVEL)).collect();
    let file = console.directory.path().join("console.wav");
    wait_until(&format!("{tones:?} on the console"), || {
        let heard = on_the_console(console.graph.record(&file)?)?;
        Ok(heard.len() >= SAMPLE_RATE as usize / 2 - 1 && has_exactly(&heard, &expected))
    })
}

#[test]
fn every_node_of_the_game_is_heard_and_nothing_else() -> Result<()> {
    let console = Console::start()?;
    let game = console.play(&["FL=440", "FR=660"])?;
    // Another app that says it is the game: a client writes what it wants of itself.
    let pid = format!("pipewire.sec.pid={}", game.id());
    let _music = console.play_outside(&[
        "FL=2000",
        "FR=2000",
        &pid,
        &format!("application.process.id={}", game.id()),
        &format!("application.id={}", console.unit.name()),
        "node.name=player",
    ])?;
    let capture = console.capture("listen")?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;

    let mut second = console.play(&["FL=1000", "FR=1500"])?;
    capture.expect(
        &[(440, LEVEL), (1000, LEVEL)],
        &[(660, LEVEL), (1500, LEVEL)],
    )?;
    // The console still has all of it.
    expect_on_the_console(&console, &[440, 1000, 2000])?;

    second.kill()?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    let _third = console.play(&["MONO=1500"])?;
    capture.expect(
        &[(440, LEVEL), (1500, LEVEL)],
        &[(660, LEVEL), (1500, LEVEL)],
    )
}

#[test]
fn the_volume_of_the_console_does_not_count() -> Result<()> {
    let console = Console::start()?;
    let _game = console.play(&["FL=440", "FR=660"])?;
    let capture = console.capture("listen")?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    console.run("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "0"])?;
    let volume = console.run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    ensure!(volume.contains("0.00"), "{volume}");
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    console.run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "1"])?;
    let volume = console.run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    ensure!(volume.contains("MUTED"), "{volume}");
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])
}

#[test]
fn a_sound_that_is_taken_leaves_the_console_and_comes_back() -> Result<()> {
    let console = Console::start()?;
    let _game = console.play(&["FL=440", "FR=660"])?;
    let _music = console.play_outside(&["FL=2000", "FR=2000"])?;
    let mut capture = console.capture("listen")?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    expect_on_the_console(&console, &[440, 2000])?;

    capture.set_mode("take")?;
    expect_on_the_console(&console, &[2000])?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    // A stream that opens meanwhile goes the same way.
    let _second = console.play(&["FL=1000", "FR=1500"])?;
    capture.expect(
        &[(440, LEVEL), (1000, LEVEL)],
        &[(660, LEVEL), (1500, LEVEL)],
    )?;
    expect_on_the_console(&console, &[2000])?;

    capture.set_mode("listen")?;
    expect_on_the_console(&console, &[440, 1000, 2000])?;
    capture.expect(
        &[(440, LEVEL), (1000, LEVEL)],
        &[(660, LEVEL), (1500, LEVEL)],
    )
}

#[test]
fn a_capture_that_is_killed_gives_the_sound_back() -> Result<()> {
    let console = Console::start()?;
    let _game = console.play(&["FL=440", "FR=660"])?;
    let mut capture = console.capture("take")?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    expect_on_the_console(&console, &[])?;
    capture.process.kill()?;
    expect_on_the_console(&console, &[440])?;

    // Nor does it change where the game plays next, or what another capture gets.
    let capture = console.capture("listen")?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    expect_on_the_console(&console, &[440])?;
    let _second = console.play(&["FL=1000", "FR=1500"])?;
    expect_on_the_console(&console, &[440, 1000])
}

#[test]
fn an_output_with_more_channels_can_come_and_go() -> Result<()> {
    let console = Console::start()?;
    let _game = console.play(&[
        "FL=440", "FR=660", "FC=1000", "LFE=120", "RL=1500", "RR=2000",
    ])?;
    let mut capture = console.capture("listen")?;
    let both = [(1000, MIXED_DOWN), (120, MIXED_DOWN / 2.0)];
    let left = [&[(440, LEVEL), (1500, MIXED_DOWN)], &both[..]].concat();
    let right = [&[(660, LEVEL), (2000, MIXED_DOWN)], &both[..]].concat();
    capture.expect(&left, &right)?;

    console.graph.add_sink_of(SURROUND_SINK, SURROUND)?;
    wait_until("six channels on the receiver", || {
        Ok(console.linked_to(SURROUND_SINK)?.len() == 6)
    })?;
    capture.expect(&left, &right)?;

    capture.set_mode("take")?;
    wait_until("nothing on the receiver", || {
        Ok(console.linked_to(SURROUND_SINK)?.is_empty())
    })?;
    capture.expect(&left, &right)?;

    capture.set_mode("listen")?;
    wait_until("six channels on the receiver", || {
        Ok(console.linked_to(SURROUND_SINK)?.len() == 6)
    })?;
    console.graph.remove_sink(SURROUND_SINK)?;
    capture.expect(&left, &right)?;
    expect_the_front_on_the_console(&console)
}

fn expect_the_front_on_the_console(console: &Console) -> Result<()> {
    wait_until("the game on the first output", || {
        Ok(!console
            .linked_to(hearth_test_pipewire::SINK_NAME)?
            .is_empty())
    })
}

#[test]
fn the_time_jumps_over_a_silence() -> Result<()> {
    let console = Console::start()?;
    let capture = console.capture("listen")?;
    thread::sleep(Duration::from_millis(500));
    ensure!(
        capture.take_blocks().is_empty(),
        "blocks without a game that plays"
    );
    let mut game = console.play(&["FL=440", "FR=660"])?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    game.kill()?;
    thread::sleep(Duration::from_millis(500));
    let last = capture.take_blocks().pop().context("no block")?;
    let _again = console.play(&["FL=440", "FR=660"])?;
    let mut next = None;
    wait_until("the sound again", || {
        next = capture.take_blocks().into_iter().next();
        Ok(next.is_some())
    })?;
    let next = next.context("no block")?;
    ensure!(!next.follows, "the first block follows the silence");
    ensure!(
        next.time - last.time > 400_000_000,
        "from {} to {}",
        last.time,
        next.time
    );
    Ok(())
}

/// The time of each block is that of its first frame, and one that follows is a block later.
#[test]
fn the_sound_comes_soon_and_on_time() -> Result<()> {
    let console = Console::start()?;
    let mut game = console.play_timed(&["FL=0", "FR=0", "clicks"])?;
    let capture = console.capture("listen")?;
    thread::sleep(Duration::from_secs(4));
    let blocks = capture.take_blocks();
    let writes = game.stop()?;

    let mut delays = Vec::new();
    for block in &blocks {
        let Some(frame) = block
            .samples
            .chunks_exact(2)
            .position(|frame| frame[0] > 0.5)
        else {
            continue;
        };
        let written = writes
            .iter()
            .rev()
            .find(|written| **written < block.arrival)
            .context("a click from nowhere")?;
        let heard = block.time + frame as u64 * 1_000_000_000 / RATE as u64;
        delays.push((block.arrival - written, written.abs_diff(heard)));
    }
    ensure!(delays.len() > 20, "{} clicks", delays.len());
    delays.sort_unstable();
    let (median, _) = delays[delays.len() / 2];
    println!(
        "from the game's write to the block: {} µs, 9 in 10 under {} µs; {} frames a block",
        median / 1000,
        delays[delays.len() * 9 / 10].0 / 1000,
        blocks.last().map_or(0, |block| block.samples.len() / 2)
    );
    // Within the cycle in which the game wrote it.
    ensure!(median < 5_300_000, "{median} ns");
    delays.sort_unstable_by_key(|(_, error)| *error);
    let (_, error) = delays[delays.len() / 2];
    ensure!(error < 5_300_000, "the time is {error} ns off");

    let (mut frames, mut first) = (0, None);
    for block in &blocks {
        if !block.follows {
            (frames, first) = (0, None);
        }
        let start = *first.get_or_insert(block.time);
        let expected = start + frames * 1_000_000_000 / RATE as u64;
        ensure!(
            block.time.abs_diff(expected) < 20_000_000,
            "{} instead of {expected}",
            block.time
        );
        frames += block.samples.len() as u64 / 2;
    }
    Ok(())
}

#[test]
fn the_capture_ends_with_the_sound_server() -> Result<()> {
    let console = Console::start()?;
    let game = console.play(&["FL=440", "FR=660"])?;
    let capture = console.capture("take")?;
    capture.expect(&[(440, LEVEL)], &[(660, LEVEL)])?;
    drop(game);
    drop(console);
    wait_until("the end of the capture", || Ok(capture.has_ended()))
}
