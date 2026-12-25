//! The tests of a machine with its player, on the self-test drive (ADR 0061):
//! a player who answers everything, once with a slip, passes them all, and the
//! program leaves the place to the shell. Again in French, whose strings are
//! longer, with a button that acts as another.

use std::f64::consts::PI;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use hearth_test_inputplumber::{
    FakeInputPlumber, GamepadAxis, GamepadButton, capabilities, report,
};

use super::layout::{Frame, Home};
use super::{
    CONTROLLER, ENGLISH, FRENCH, GAME_MODE, MOVING, OUTPUT, Session, await_capture, press,
    qml_warnings, read_log, wait_until,
};

/// The program ignores a press this soon after a screen came, and counts time by
/// quarters of a second.
const READING: Duration = Duration::from_secs(1);

/// What the player does for one control, by its name in the report.
enum Answer {
    Button(GamepadButton),
    Trigger(GamepadAxis),
    /// By its two axes.
    Stick(GamepadAxis, GamepadAxis),
    Home,
}

/// The controls in the order they are asked for.
const ANSWERS: [(&str, Answer); 19] = [
    ("bottom", Answer::Button(GamepadButton::South)),
    ("right", Answer::Button(GamepadButton::East)),
    ("left", Answer::Button(GamepadButton::West)),
    ("top", Answer::Button(GamepadButton::North)),
    ("dpad-up", Answer::Button(GamepadButton::DpadUp)),
    ("dpad-down", Answer::Button(GamepadButton::DpadDown)),
    ("dpad-left", Answer::Button(GamepadButton::DpadLeft)),
    ("dpad-right", Answer::Button(GamepadButton::DpadRight)),
    ("select", Answer::Button(GamepadButton::Select)),
    ("start", Answer::Button(GamepadButton::Start)),
    ("l1", Answer::Button(GamepadButton::L1)),
    ("r1", Answer::Button(GamepadButton::R1)),
    ("l2", Answer::Trigger(GamepadAxis::L2)),
    ("r2", Answer::Trigger(GamepadAxis::R2)),
    (
        "left-stick",
        Answer::Stick(GamepadAxis::LeftX, GamepadAxis::LeftY),
    ),
    (
        "right-stick",
        Answer::Stick(GamepadAxis::RightX, GamepadAxis::RightY),
    ),
    ("l3", Answer::Button(GamepadButton::L3)),
    ("r3", Answer::Button(GamepadButton::R3)),
    ("home", Answer::Home),
];
/// Pressed instead of the first control: once, a slip, or each time it is asked
/// for, as a button that acts as another.
const OTHER: (&str, GamepadButton) = ("top", GamepadButton::North);
/// The controls whose prompts are captured: a button and a stick.
const CAPTURED: [&str; 2] = ["dpad-up", "left-stick"];

/// Captures the tests; returns what the checks found.
pub fn capture_all(session: &Session, plumber: &FakeInputPlumber) -> Result<Vec<String>> {
    plumber.set_debug_capabilities(capabilities());
    plumber.add_motors(CONTROLLER)?;
    let _compositor = session.start_compositor()?;
    let mut failures = Vec::new();
    for (locale, suffix, wrong) in [(ENGLISH, "", 1), (FRENCH, "-french", 2)] {
        session.localed.set_locale(locale)?;
        failures.extend(go_through(session, plumber, suffix, wrong)?);
    }
    Ok(failures)
}

/// Answers every test, the first control after this many wrong presses.
fn go_through(
    session: &Session,
    plumber: &FakeInputPlumber,
    suffix: &str,
    wrong: usize,
) -> Result<Vec<String>> {
    let capture = |screen: &str, shows: &dyn Fn(&Home, &Frame) -> bool| {
        let path = session
            .out
            .join(format!("{}-{screen}{suffix}.png", session.name));
        // The seconds left change all the time.
        await_capture(&session.control(), OUTPUT, &path, MOVING, &|frame| {
            shows(&Home::new(frame), frame)
        })
        .with_context(|| format!("waiting for {screen}{suffix}"))
    };

    let state = session.out.join(format!("{}-state{suffix}", session.name));
    fs::create_dir_all(&state)?;
    let written = state.join("self-test.toml");
    let log = session.log_path(&format!("self-test{suffix}"));
    let mut program = session.start_self_test(&state, &log)?;
    capture("welcome", &Home::shows_hint)?;
    thread::sleep(READING);
    press(plumber, "ui_accept")?;
    capture("picture", &Home::shows_test_pattern)?;
    thread::sleep(READING);
    press(plumber, "ui_left")?;
    press(plumber, "ui_accept")?;
    // From "Neither", the last answer: left, then right.
    capture("sound", &Home::shows_hint)?;
    thread::sleep(READING);
    for _ in 0..3 {
        press(plumber, "ui_left")?;
    }
    press(plumber, "ui_accept")?;
    thread::sleep(READING);
    press(plumber, "ui_left")?;
    let rumbles = plumber.rumbles(CONTROLLER);
    press(plumber, "ui_accept")?;
    capture("vibration", &Home::shows_hint)?;
    plumber.wait_rumbles(CONTROLLER, rumbles + 1)?;
    thread::sleep(READING);
    press(plumber, "ui_left")?;
    // Its release goes to the first control: the controller's input is raw by then.
    plumber.emit_intercepted(CONTROLLER, "ui_accept", 1.0)?;

    plumber.wait_mode(CONTROLLER, GAME_MODE)?;
    for _ in 0..wrong {
        thread::sleep(READING);
        plumber.emit_report(CONTROLLER, &report(&[OTHER.1], &[]))?;
        plumber.emit_report(CONTROLLER, &report(&[], &[]))?;
    }
    if wrong == 1 {
        capture("again", &Home::shows_prompt)?;
    }
    for (name, answer) in ANSWERS.iter().skip(wrong - 1) {
        // The one before is judged by then.
        wait_until(
            || Ok(asked(&report_of(&written)?).as_deref() == Some(*name)),
            &format!("the tests to ask for {name}"),
        )?;
        if CAPTURED.contains(name) {
            capture(name, &Home::shows_prompt)?;
        }
        thread::sleep(READING);
        give(plumber, answer)?;
    }
    capture("end", &Home::shows_hint)?;
    check(&report_of(&written)?, wrong)?;
    thread::sleep(READING);
    press(plumber, "ui_accept")?;
    wait_until(
        || Ok(program.0.try_wait()?.is_some_and(|status| status.success())),
        "the tests to end",
    )?;
    let compositor = session.log_path("compositor");
    wait_until(
        || {
            Ok(read_log(&compositor)?
                .matches("home frame retained")
                .count()
                == wrong)
        },
        "the last picture of the tests to stay for the shell",
    )?;
    fs::remove_dir_all(&state)?;
    Ok(qml_warnings(&read_log(&log)?))
}

fn give(plumber: &FakeInputPlumber, answer: &Answer) -> Result<()> {
    let send = |pressed: &[GamepadButton], axes: &[(GamepadAxis, f64)]| {
        plumber.emit_report(CONTROLLER, &report(pressed, axes))
    };
    match answer {
        Answer::Button(button) => send(&[*button], &[])?,
        Answer::Trigger(trigger) => send(&[], &[(*trigger, 1.0)])?,
        Answer::Stick(x, y) => {
            // Up, then clockwise past the left, and back through the middle.
            for step in 0..=16 {
                let angle = f64::from(step) * PI / 8.0;
                send(&[], &[(*x, angle.sin()), (*y, -angle.cos())])?;
            }
            send(&[], &[(*x, 0.0), (*y, -0.5)])?;
        }
        Answer::Home => return press(plumber, "ui_guide"),
    }
    send(&[], &[])
}

/// The report that the program wrote.
fn report_of(path: &Path) -> Result<toml::Table> {
    Ok(toml::from_str(&fs::read_to_string(path)?)?)
}

/// The text of this key in each outcome that has it, with its verdict.
fn each<'a>(report: &'a toml::Table, key: &str) -> Vec<(&'a toml::Value, &'a str)> {
    let outcomes = report.get("outcomes").and_then(toml::Value::as_array);
    outcomes
        .into_iter()
        .flatten()
        .filter_map(|outcome| Some((outcome.get(key)?, outcome.get("verdict")?.as_str()?)))
        .collect()
}

/// The first control that nothing answered yet.
fn asked(report: &toml::Table) -> Option<String> {
    let (part, _) = each(report, "part")
        .into_iter()
        .find(|(_, verdict)| *verdict == "blocked")?;
    part.as_str().map(str::to_owned)
}

fn check(report: &toml::Table, wrong: usize) -> Result<()> {
    ensure!(
        report.get("finished") == Some(&toml::Value::from(true)),
        "the report does not tell that the tests ended"
    );
    let verdicts = |key: &str| -> Vec<_> { each(report, key).iter().map(|(_, v)| *v).collect() };
    let first = if wrong > 1 { "failed" } else { "passed" };
    // The picture, the two speakers and the vibration come before the controls.
    let mut expected = ["passed"; 4 + ANSWERS.len()];
    expected[4] = first;
    ensure!(
        verdicts("test") == expected,
        "the verdicts are {:?}",
        verdicts("test")
    );
    ensure!(
        each(report, "answered") == [(&toml::Value::from(vec![OTHER.0]), first)],
        "the wrong buttons told are {:?}",
        each(report, "answered")
    );
    ensure!(
        verdicts("controller").len() == 1 + ANSWERS.len(),
        "the report does not name the controller of the vibration and of each control"
    );
    Ok(())
}
