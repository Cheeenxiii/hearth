//! Players' controllers that go during a game: the dialog about them over the
//! game, and the game again once one takes the place of the last of them. In
//! French after the first capture, whose strings are longer.

use std::path::Path;

use anyhow::{Result, bail};
use hearth_test_inputplumber::FakeInputPlumber;

use super::layout::Home;
use super::{
    CONTROLLER, Captures, Console, ENGLISH, FRENCH, GAME_MODE, MOVING, SHELL_MODE, STILL, Session,
    first_boot, fixture, press, qml_warnings, read_log,
};

/// Captures the dialog about one controller, then two; returns what the checks
/// found.
pub fn capture_all(
    session: &Session,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    first_boot::complete(data)?;
    session.localed.set_locale(ENGLISH)?;
    let mut plumber = FakeInputPlumber::start(session.bus)?;
    plumber.add_device()?;
    let others = [plumber.add_device()?, plumber.add_device()?];
    let Console {
        compositor,
        mut shell,
        control,
        notify: _notify,
        shell_log,
    } = session.start(data, catalog, engines)?;
    let mut captures = Captures {
        session,
        shell: &mut shell,
        control: &control,
        last: None,
    };

    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    captures.take(
        "home",
        STILL,
        &|frame| Home::new(frame).shows_home(frame),
        "home",
    )?;
    press(&plumber, "ui_accept")?;
    captures.take(
        "who-plays",
        STILL,
        &|frame| {
            Home::new(frame)
                .check_who_plays(frame, fixture::PROFILES.len(), 0)
                .is_empty()
        },
        "Who's playing?",
    )?;
    press(&plumber, "ui_accept")?;
    captures.take(
        "game",
        MOVING,
        &|frame| Home::new(frame).shows_the_game(frame),
        "the game",
    )?;
    plumber.wait_mode(CONTROLLER, GAME_MODE)?;

    let mut dialog = |screen: &str| {
        captures.take(
            screen,
            MOVING,
            &|frame| Home::new(frame).shows_dialog(frame),
            "the dialog about the controllers that went",
        )
    };
    plumber.remove_device(others[1])?;
    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    dialog("one")?;
    session.localed.set_locale(FRENCH)?;
    plumber.remove_device(others[0])?;
    dialog("two")?;
    for _ in others {
        plumber.add_device()?;
    }
    plumber.wait_mode(CONTROLLER, GAME_MODE)?;
    captures.take(
        "game-back",
        MOVING,
        &|frame| Home::new(frame).shows_the_game(frame),
        "the game with its controllers back",
    )?;
    if let Some(status) = shell.0.try_wait()? {
        bail!("the shell exited with {status}; see its log");
    }
    drop(shell);
    drop(compositor);
    Ok(qml_warnings(&read_log(&shell_log)?))
}
