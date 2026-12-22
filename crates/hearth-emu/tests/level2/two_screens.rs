//! A game of a console with two screens: the test core's tall picture, whose
//! upper half, red and green, is screen 0 and lower half, blue and white with
//! the frame count, is screen 1.

use std::thread;
use std::time::Duration;

use anyhow::ensure;

use crate::support::harness::{self, Frame, Game, Session};
use crate::test_core::{TALL_CONTENT, TestGames as _};
use crate::{
    BLACK, BLUE, EXTERNAL, EXTERNAL_SPEC, GREEN, RED, SERIAL, WHITE, repeats_with, runs_on,
};

const SCREENS: [&str; 4] = ["--screen", "0,0,240x160", "--screen", "0,160,240x160"];
/// The size of each screen, in game pixels.
const SIZE: (u32, u32) = (240, 160);

/// Where a screen of the game is on an output: its top left corner and its
/// size, in the output's pixels.
#[derive(Clone, Copy)]
struct Place {
    at: (u32, u32),
    size: (u32, u32),
}

/// Side by side on the only output, each fitted in a half of 640x800.
const LEFT_HALF: Place = Place {
    at: (0, 186),
    size: (640, 427),
};
const RIGHT_HALF: Place = Place {
    at: (640, 186),
    size: (640, 427),
};
/// Alone on the output.
const WHOLE: Place = Place {
    at: (40, 0),
    size: (1200, 800),
};
/// Alone on the external output of 1920x960.
const WHOLE_EXTERNAL: Place = Place {
    at: (240, 0),
    size: (1440, 960),
};

impl Place {
    /// The output's pixel at the centre of pixel (x, y) of the screen.
    fn pixel(self, x: u32, y: u32) -> (u32, u32) {
        (
            self.at.0 + (2 * x + 1) * self.size.0 / (2 * SIZE.0),
            self.at.1 + (2 * y + 1) * self.size.1 / (2 * SIZE.1),
        )
    }

    fn color(self, frame: &Frame, x: u32, y: u32) -> [u8; 3] {
        let (x, y) = self.pixel(x, y);
        frame.pixel(x, y)
    }

    fn shows_screen_0(self, frame: &Frame) -> bool {
        self.color(frame, 60, 80) == RED && self.color(frame, 180, 80) == GREEN
    }

    fn shows_screen_1(self, frame: &Frame) -> bool {
        self.color(frame, 60, 80) == BLUE && self.color(frame, 180, 80) == WHITE
    }

    /// Whether a flat part of the screen, at the left, shows the grid of an
    /// LCD in `channel`: gaps at the period of the game's pixels.
    fn shows_a_grid(self, frame: &Frame, channel: usize) -> bool {
        let (left, y) = self.pixel(30, 80);
        let (right, _) = self.pixel(110, 80);
        let along: Vec<f32> = (left..right)
            .map(|x| f32::from(frame.pixel(x, y)[channel]))
            .collect();
        repeats_with(&along, (self.size.0 / SIZE.0) as usize)
    }

    /// The frame count on screen 1.
    fn frame_count(self, frame: &Frame) -> u32 {
        (0..24)
            .filter(|bit| self.color(frame, bit * 10 + 5, 156) == WHITE)
            .map(|bit| 1 << bit)
            .sum()
    }
}

fn side_by_side(frame: &Frame) -> bool {
    LEFT_HALF.shows_screen_0(frame) && RIGHT_HALF.shows_screen_1(frame)
}

fn launch(session: &Session, picture: &str) -> anyhow::Result<Game> {
    let mut options = vec!["--picture", picture];
    options.extend(SCREENS);
    session.launch_as("nds", TALL_CONTENT, &options)
}

/// Waits until screen 1, at `place` on `output`, counts frames.
fn wait_running(session: &Session, output: &str, place: Place) -> anyhow::Result<()> {
    let before = place
        .frame_count(&session.capture_output_until(output, |frame| place.shows_screen_1(frame))?);
    session.capture_output_until(output, |frame| {
        place.shows_screen_1(frame) && place.frame_count(frame) > before + 10
    })?;
    Ok(())
}

#[test]
fn a_two_screen_game_shares_the_only_output() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = launch(&session, "sharp")?;
    let client = game.connect()?;
    let frame = session.capture_until(side_by_side)?;
    // Neither screen shows a line of the other.
    let last_row = LEFT_HALF.at.1 + LEFT_HALF.size.1 - 1;
    ensure!(frame.pixel(100, last_row) == RED && frame.pixel(100, last_row + 1) == BLACK);
    ensure!(
        frame.pixel(740, RIGHT_HALF.at.1) == BLUE && frame.pixel(740, RIGHT_HALF.at.1 - 1) == BLACK
    );
    wait_running(&session, harness::OUTPUT, RIGHT_HALF)?;

    client.pause()?;
    thread::sleep(Duration::from_millis(200));
    let paused = session.capture()?;
    thread::sleep(Duration::from_millis(200));
    ensure!(side_by_side(&paused) && session.capture()? == paused);
    client.resume()?;
    wait_running(&session, harness::OUTPUT, RIGHT_HALF)
}

#[test]
fn a_two_screen_game_fills_two_outputs_with_the_screen_it_was_made_for() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    session.control(&format!("connect {EXTERNAL_SPEC}"))?;
    // "Original screen" waits until both screens are placed.
    let game = launch(&session, "original")?;
    game.spread_over(harness::OUTPUT, EXTERNAL)?;
    let client = game.connect()?;
    session.capture_until(|frame| WHOLE.shows_a_grid(frame, 0))?;
    runs_on(&session, EXTERNAL, |frame| {
        WHOLE_EXTERNAL.shows_a_grid(frame, 2)
    })?;
    ensure!(client.state()? == "running", "log:\n{}", game.log());
    Ok(())
}

#[test]
fn a_second_output_is_added_and_removed_during_a_two_screen_game() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = launch(&session, "sharp")?;
    let client = game.connect()?;
    session.capture_until(side_by_side)?;
    for _ in 0..2 {
        session.control(&format!("connect {EXTERNAL_SPEC}"))?;
        game.spread_over(harness::OUTPUT, EXTERNAL)?;
        session.capture_until(|frame| WHOLE.shows_screen_0(frame))?;
        wait_running(&session, EXTERNAL, WHOLE_EXTERNAL)?;

        session.control(&format!("disconnect {EXTERNAL}"))?;
        session.capture_until(side_by_side)?;
        wait_running(&session, harness::OUTPUT, RIGHT_HALF)?;
    }
    ensure!(client.state()? == "running", "log:\n{}", game.log());
    Ok(())
}

#[test]
fn a_core_whose_picture_is_not_the_screens_is_refused() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_as("nds", crate::test_core::CONTENT, &SCREENS)?;
    ensure!(game.exit_code()? == 1, "log:\n{}", game.log());
    Ok(())
}
