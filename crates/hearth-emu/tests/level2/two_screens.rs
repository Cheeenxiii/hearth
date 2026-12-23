//! A game of a console with two screens: the test core's tall picture, whose
//! upper half, red and green, is screen 0 and lower half, blue and white with
//! the frame count, is screen 1.

use std::thread;
use std::time::Duration;

use anyhow::ensure;

use crate::support::harness::{self, EXTERNAL, EXTERNAL_SIZE, Frame, Game, Session};
use crate::test_core::{TALL_CONTENT, TALL_GPU_CONTENT, TestGames as _};
use crate::{BLACK, BLUE, GREEN, RED, SERIAL, WHITE, runs_on, settled_states};

const SCREENS: [&str; 4] = ["--screen", "0,0,240x140", "--screen", "0,140,240x140"];
/// The size of each screen, in game pixels.
const SIZE: (u32, u32) = (240, 140);

/// Where a screen of the game is on an output: its top left corner and its
/// size, in the output's pixels.
#[derive(Clone, Copy)]
struct Place {
    at: (u32, u32),
    size: (u32, u32),
}

/// Side by side on the only output, each fitted in a half of 640x800.
const LEFT_HALF: Place = Place {
    at: (0, 213),
    size: (640, 373),
};
const RIGHT_HALF: Place = Place {
    at: (640, 213),
    size: (640, 373),
};
/// Alone on the output.
const WHOLE: Place = Place {
    at: (0, 26),
    size: (1280, 747),
};
/// Alone on the external output of 1920x960.
const WHOLE_EXTERNAL: Place = Place {
    at: (137, 0),
    size: (1646, 960),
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
    /// LCD in `channel`: some quarters of the game's pixels are lighter than
    /// others.
    fn shows_a_grid(self, frame: &Frame, channel: usize) -> bool {
        let (_, y) = self.pixel(0, 80);
        let light = [0, 1, 2, 3].map(|quarter| -> u32 {
            (30..110)
                .map(|column| (4 * column + quarter) * self.size.0 / (4 * SIZE.0))
                .map(|x| u32::from(frame.pixel(self.at.0 + x, y)[channel]))
                .sum()
        });
        let (darkest, lightest) = light.into_iter().fold((u32::MAX, 0), |(d, l), quarter| {
            (d.min(quarter), l.max(quarter))
        });
        lightest * 20 > darkest * 21
    }

    /// The frame count on screen 1.
    fn frame_count(self, frame: &Frame) -> u32 {
        (0..24)
            .filter(|bit| self.color(frame, bit * 10 + 5, 136) == WHITE)
            .map(|bit| 1 << bit)
            .sum()
    }
}

fn side_by_side(frame: &Frame) -> bool {
    LEFT_HALF.shows_screen_0(frame) && RIGHT_HALF.shows_screen_1(frame)
}

fn launch(session: &Session, content: &[u8], picture: &str) -> anyhow::Result<Game> {
    let mut options = vec!["--picture", picture];
    options.extend(SCREENS);
    session.launch_as("nds", content, &options)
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
    shares_the_only_output(TALL_CONTENT)
}

#[test]
fn a_two_screen_game_drawn_with_the_gpu_shares_the_only_output() -> anyhow::Result<()> {
    shares_the_only_output(TALL_GPU_CONTENT)
}

fn shares_the_only_output(content: &[u8]) -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = launch(&session, content, "sharp")?;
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
fn each_screen_settles_once_on_its_own_output() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    session.connect_external()?;
    let game = launch(&session, TALL_CONTENT, "original")?;
    game.spread_over(harness::OUTPUT, EXTERNAL)?;
    let client = game.connect()?;
    let settled = settled_states(&game)?;
    let on_built_in: Vec<_> = settled.iter().map(|state| state.built_in_panel).collect();
    ensure!(on_built_in == [true, false], "log:\n{}", game.log());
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
    let game = launch(&session, TALL_CONTENT, "sharp")?;
    let client = game.connect()?;
    session.capture_until(side_by_side)?;
    for _ in 0..2 {
        session.connect_external()?;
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

const MAGENTA: [u8; 3] = [255, 0, 255];

/// The command that puts a finger, or moves it, on the pixel (x, y) of screen
/// 1 as `place` shows it on an output of `size`.
fn finger(action: &str, output: &str, size: (u32, u32), place: Place, at: (u32, u32)) -> String {
    let (x, y) = place.pixel(at.0, at.1);
    let part = |position: u32, length: u32| f64::from(position) / f64::from(length);
    format!(
        "touch {output} {action} 0 {} {}",
        part(x, size.0),
        part(y, size.1)
    )
}

/// Whether the game draws its mark around the pixel (x, y) of screen 1, and
/// not 16 pixels beside it.
fn touched_at(frame: &Frame, place: Place, (x, y): (u32, u32)) -> bool {
    place.color(frame, x, y) == MAGENTA
        && place.color(frame, x - 7, y - 7) == MAGENTA
        && place.color(frame, x - 9, y) != MAGENTA
        && place.color(frame, x, y - 9) != MAGENTA
}

fn untouched(frame: &Frame, place: Place) -> bool {
    (0..15).all(|x| (0..9).all(|y| place.color(frame, 16 * x + 8, 16 * y + 8) != MAGENTA))
}

/// Touches screen 1 where `place` shows it, and beside it.
fn touch(session: &Session, output: &str, size: (u32, u32), place: Place) -> anyhow::Result<()> {
    let (first, second) = ((60, 40), (200, 120));
    session.control(&finger("down", output, size, place, first))?;
    session.capture_output_until(output, |frame| touched_at(frame, place, first))?;
    session.control(&finger("motion", output, size, place, second))?;
    session.capture_output_until(output, |frame| touched_at(frame, place, second))?;
    session.control(&format!("touch {output} up 0"))?;
    session.capture_output_until(output, |frame| {
        place.shows_screen_1(frame) && untouched(frame, place)
    })?;
    Ok(())
}

#[test]
fn a_finger_touches_screen_1_where_it_is_shown() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    session.control(&format!("touchscreen {}", harness::OUTPUT))?;
    let game = launch(&session, TALL_CONTENT, "sharp")?;
    let client = game.connect()?;
    session.capture_until(side_by_side)?;
    touch(&session, harness::OUTPUT, harness::OUTPUT_SIZE, RIGHT_HALF)?;

    // Screen 0 is no touch screen, and beside the picture is no screen.
    let upper = finger(
        "down",
        harness::OUTPUT,
        harness::OUTPUT_SIZE,
        LEFT_HALF,
        (60, 40),
    );
    let beside = format!("touch {} down 0 0.75 0.1", harness::OUTPUT);
    for command in [upper, beside] {
        session.control(&command)?;
        wait_running(&session, harness::OUTPUT, RIGHT_HALF)?;
        let frame = session.capture()?;
        ensure!(untouched(&frame, RIGHT_HALF) && untouched(&frame, LEFT_HALF));
        session.control(&format!("touch {} up 0", harness::OUTPUT))?;
    }

    // A touch screen that comes while the game runs, on another output.
    session.control(&format!("no-touchscreen {}", harness::OUTPUT))?;
    session.connect_external()?;
    session.control(&format!("touchscreen {EXTERNAL}"))?;
    game.spread_over(harness::OUTPUT, EXTERNAL)?;
    wait_running(&session, EXTERNAL, WHOLE_EXTERNAL)?;
    touch(&session, EXTERNAL, EXTERNAL_SIZE, WHOLE_EXTERNAL)?;
    ensure!(client.state()? == "running", "log:\n{}", game.log());
    Ok(())
}
