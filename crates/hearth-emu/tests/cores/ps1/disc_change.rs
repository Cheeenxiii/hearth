//! Another disc put in the drive while [`hearth_test_ps1::two_discs`] runs.

use std::time::Duration;

use anyhow::{Context, ensure};
use hearth_engine::DiscStatus;
use hearth_test_ps1::game::Rgb;
use hearth_test_ps1::two_discs::{COLOURS, OPEN, discs};

use crate::console::Console;
use crate::discs::{self, Changer, Set};
use crate::libretro::Memory;
use crate::{SERIAL, close};

/// Frames for the drive to start and to read the disc.
const READ_FRAMES: usize = 360;
/// A frame of the console, and those that the lid stays open for.
const FRAME: Duration = Duration::from_nanos(16_683_350);
const LID_FRAMES: usize = 180;

fn shows(console: &Console, colour: Rgb) -> anyhow::Result<()> {
    let shown = console.players.picture.pixel((4, 16));
    ensure!(close(shown, colour), "{shown:?} in place of {colour:?}");
    Ok(())
}

fn run(console: &mut Console, changer: &mut Changer, frames: usize) -> anyhow::Result<()> {
    for _ in 0..frames {
        changer.before_frame(&mut console.core, FRAME);
        console.run(1)?;
    }
    Ok(())
}

#[test]
fn a_game_reads_the_disc_the_player_changes_to() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set(&discs()?, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    let status = |disc, error| DiscStatus {
        discs: 2,
        disc,
        error,
    };
    assert_eq!(changer.status(), status(1, false));
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[0])?;
    let card = console
        .core
        .memory_mut(Memory::SaveRam)
        .context("no memory card")?;
    for (byte, value) in card.iter_mut().zip((0..=u8::MAX).cycle()) {
        *byte = value;
    }
    let card = card.to_vec();

    changer.choose(2);
    run(&mut console, &mut changer, LID_FRAMES - 10)?;
    shows(&console, OPEN)?;
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[1])?;
    assert_eq!(changer.status(), status(2, false));
    assert_eq!(console.core.memory(Memory::SaveRam), Some(card.as_slice()));
    Ok(())
}

#[test]
fn a_disc_that_is_gone_gives_way_to_the_one_before() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set(&discs()?, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    run(&mut console, &mut changer, READ_FRAMES)?;
    console.remove_disc(2)?;
    changer.choose(2);
    run(&mut console, &mut changer, LID_FRAMES + READ_FRAMES)?;
    shows(&console, COLOURS[0])?;
    let status = changer.status();
    assert_eq!((status.disc, status.error), (1, true));
    Ok(())
}

#[test]
fn a_game_starts_with_another_disc_than_the_first() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set_from(&discs()?, 2, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    assert_eq!(changer.status().disc, 2);
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[1])
}

#[test]
fn a_game_whose_last_disc_is_gone_starts_with_the_first() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set_without(&discs()?, 2, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    assert_eq!(changer.status().disc, 1);
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[0])
}
