//! A console with a touch screen and no controller: home shows without asking
//! for one, and a finger scrolls the recent row, opens the library, scrolls it
//! and goes back. A game asks for a controller, until a tap. Once there is one,
//! the finger opens "Who's playing?" and goes back.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use hearth_test_inputplumber::FakeInputPlumber;

use super::layout::{Frame, Home, ROW_SLOTS};
use super::{
    CONTROLLER, Captures, Console, ENGLISH, OUTPUT, PRESS, SHELL_MODE, STILL, Session, command,
    first_boot, fixture, press, qml_warnings, read_log,
};

/// The largest interface, for a library that scrolls at each size.
const LARGER: &str = "interface-size = \"larger\"\n";
/// The library with more games than the recent row holds.
pub const GAMES: usize = fixture::TITLES.len();
/// The recent row, with the Library tile.
const TILES: usize = ROW_SLOTS + 1;
/// The most drags that cross the recent row, on the narrowest output.
const DRAGS: usize = 12;
/// Longer than a console waits for its controllers before it misses them.
const GRACE: Duration = Duration::from_secs(6);
/// Longer than Qt takes for a tap by default.
const LONG_PRESS: Duration = Duration::from_millis(1200);
/// Long enough for a drag to lose its speed.
const REST: Duration = Duration::from_millis(200);
/// The moves of a drag.
const MOVES: u32 = 8;

/// A place on the output, as fractions of its width and height.
type Place = (f64, f64);

/// Captures home, the row scrolled to its end, the library, what a game asks
/// for, "Who's playing?" and buttons that take over from the finger; returns
/// what the checks found.
pub fn capture_all(
    session: &Session,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    first_boot::complete(data)?;
    fs::write(data.join("settings.toml"), LARGER).context("cannot write the settings")?;
    session.localed.set_locale(ENGLISH)?;
    let mut plumber = FakeInputPlumber::start(session.bus)?;
    let Console {
        compositor,
        mut shell,
        control,
        notify: _notify,
        shell_log,
    } = session.start(data, catalog, engines)?;
    command(&control, &format!("touchscreen {OUTPUT}"))?;
    let mut captures = Captures {
        session,
        shell: &mut shell,
        control: &control,
        last: None,
    };
    let finger = Finger { control: &control };
    let mut failures = Vec::new();
    let shows_home = |frame: &Frame| Home::larger(frame).shows_open_home(frame);

    captures.take("start", STILL, &shows_home, "home without a controller")?;
    thread::sleep(GRACE);
    captures.last = None;
    let home = captures.take("home", STILL, &shows_home, "home past the grace")?;
    let layout = Home::larger(&home);
    failures.extend(layout.check_row(&home, 0, TILES));

    let (left, right) = (layout.row_place(0.2), layout.row_place(0.8));
    let at_the_end = |frame: &Frame| layout.shows_row_end(frame, TILES);
    let mut row = home;
    for _ in 0..DRAGS {
        if at_the_end(&row) {
            break;
        }
        finger.drag(right, left)?;
        row = captures.take("home-scrolled", STILL, &shows_home, "the row to scroll")?;
    }
    ensure!(at_the_end(&row), "the row did not reach its end");
    failures.extend(layout.check_no_focus(&row));

    finger.tap(layout.last_tile(TILES))?;
    let shows_library = |frame: &Frame| !shows_home(frame) && layout.shows_library(frame);
    let library = captures.take("library", STILL, &shows_library, "the library")?;
    failures.extend(layout.check_library_title(&library));
    finger.drag((0.5, 0.8), (0.5, 0.3))?;
    let scrolled = captures.take(
        "library-scrolled",
        STILL,
        &|frame| layout.check_library_unfocused(frame).is_empty(),
        "the grid to scroll",
    )?;
    let back = layout.hint(&scrolled, 1).context("no hint of back")?;
    finger.tap(back)?;
    captures.take("home-again", STILL, &shows_home, "home after the library")?;
    finger.tap(layout.last_tile(TILES))?;
    let focus_back =
        |frame: &Frame| shows_library(frame) && !layout.check_library_unfocused(frame).is_empty();
    captures.take(
        "library-again",
        STILL,
        &focus_back,
        "the library on its focus",
    )?;
    finger.tap(back)?;
    captures.take("home-after", STILL, &shows_home, "home again")?;

    for _ in 0..DRAGS {
        if captures
            .last
            .as_ref()
            .is_some_and(|row| layout.shows_row_start(row))
        {
            break;
        }
        finger.drag(left, right)?;
        captures.take(
            "home-scrolled-back",
            STILL,
            &shows_home,
            "the row to scroll",
        )?;
    }
    ensure!(
        captures
            .last
            .as_ref()
            .is_some_and(|row| layout.shows_row_start(row)),
        "the row did not come back to its start"
    );
    finger.drag_and_return(right, left)?;
    captures.last = None;
    captures.take(
        "home-returned",
        STILL,
        &shows_home,
        "home under a finger that came back",
    )?;
    finger.press(layout.first_tile())?;
    captures.take(
        "game-without-controller",
        STILL,
        &|frame| !shows_home(frame),
        "the game to ask for a controller",
    )?;
    finger.tap((0.5, 0.5))?;
    let closed = captures.take("home-closed", STILL, &shows_home, "home after the tap")?;
    failures.extend(layout.check_row(&closed, 0, TILES));

    plumber.add_device()?;
    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    finger.tap(layout.first_tile())?;
    let who_plays = captures.take(
        "who-plays",
        STILL,
        &|frame| !shows_home(frame),
        "Who's playing?",
    )?;
    finger.tap(layout.hint(&who_plays, 1).context("no hint of back")?)?;
    captures.take("home-last", STILL, &shows_home, "home after Who's playing?")?;

    // A button takes over from a finger still down, then from the row that
    // goes on after one.
    finger.move_down(right, left)?;
    press(&plumber, "ui_right")?;
    finger.up()?;
    let taken = captures.take("home-taken-over", STILL, &shows_home, "the focus")?;
    failures.extend(layout.check_focus_at_margin(&taken));
    finger.move_down(right, left)?;
    finger.up()?;
    press(&plumber, "ui_left")?;
    let taken = captures.take("home-taken-again", STILL, &shows_home, "the focus")?;
    failures.extend(layout.check_row(&taken, 0, TILES));

    if let Some(status) = shell.0.try_wait()? {
        bail!("the shell exited with {status}; see its log");
    }
    drop(shell);
    drop(compositor);
    failures.extend(qml_warnings(&read_log(&shell_log)?));
    Ok(failures)
}

/// A finger on the touch screen of the output.
struct Finger<'a> {
    control: &'a Path,
}

impl Finger<'_> {
    fn tap(&self, place: Place) -> Result<()> {
        self.at("down", place)?;
        self.up()
    }

    /// A tap of a finger that stays a while.
    fn press(&self, place: Place) -> Result<()> {
        self.at("down", place)?;
        thread::sleep(LONG_PRESS);
        self.up()
    }

    /// Moves from one place to another, and rests there before it lifts, so
    /// that nothing goes on by itself.
    fn drag(&self, from: Place, to: Place) -> Result<()> {
        self.move_down(from, to)?;
        thread::sleep(REST);
        self.up()
    }

    /// Goes away and lifts where it landed.
    fn drag_and_return(&self, from: Place, to: Place) -> Result<()> {
        self.move_down(from, to)?;
        self.at("motion", from)?;
        self.up()
    }

    fn move_down(&self, from: Place, to: Place) -> Result<()> {
        self.at("down", from)?;
        for step in 1..=MOVES {
            let part = f64::from(step) / f64::from(MOVES);
            let along = |from: f64, to: f64| from + (to - from) * part;
            self.at("motion", (along(from.0, to.0), along(from.1, to.1)))?;
        }
        Ok(())
    }

    fn at(&self, phase: &str, (x, y): Place) -> Result<()> {
        command(self.control, &format!("touch {OUTPUT} {phase} 1 {x} {y}"))?;
        thread::sleep(PRESS);
        Ok(())
    }

    fn up(&self) -> Result<()> {
        command(self.control, &format!("touch {OUTPUT} up 1"))?;
        thread::sleep(PRESS);
        Ok(())
    }
}
