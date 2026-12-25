//! Players' controllers that go during a game: the dialog about them over the
//! game, and the game again once one takes the place of the last of them. In
//! French, whose strings are longer.

use std::path::Path;

use anyhow::{Result, bail};
use hearth_test_inputplumber::FakeInputPlumber;

use super::layout::Home;
use super::{
    CONTROLLER, Captures, Console, FRENCH, GAME_MODE, MOVING, SHELL_MODE, STILL, Session,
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
    session.localed.set_locale(FRENCH)?;
    let mut plumber = FakeInputPlumber::start(session.bus)?;
    let mut last = plumber.add_device()?;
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

    let pid = captures.shell.0.id();
    for round in 0..60 {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status"))?;
        let used: Vec<_> = status
            .lines()
            .filter(|l| l.starts_with("Rss") || l.starts_with("VmHWM"))
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        println!("round {round}: {used:?}");
        plumber.remove_device(last)?;
        std::thread::sleep(std::time::Duration::from_millis(600));
        last = plumber.add_device()?;
        std::thread::sleep(std::time::Duration::from_millis(600));
    }
    println!("{}", std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))?);
    if let Some(status) = shell.0.try_wait()? {
        bail!("the shell exited with {status}; see its log");
    }
    drop(shell);
    drop(compositor);
    Ok(qml_warnings(&read_log(&shell_log)?))
}
