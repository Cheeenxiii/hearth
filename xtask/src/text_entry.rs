//! `cargo xtask text-entry`: text entry of the real shell under the real
//! compositor's headless backend, typed on by touch and by controller, with
//! its latency (`docs/design/keyboard.md`, "Latency").
//!
//! At each output size a fresh compositor drives one virtual output with a
//! touch screen, and the shell runs on it with text entry open
//! (`crates/hearth-shell/examples/text-entry.rs`). Fingers come from the
//! compositor's control socket, buttons from a fake InputPlumber. The
//! latency comes from the Wayland messages that the shell logs
//! (`WAYLAND_DEBUG`). Two spans are taken:
//!
//! - submission: from the shell receiving the press to its commit of the
//!   next frame, by the times of the log;
//! - output: from the compositor receiving the press to the end of the
//!   refresh that shows that frame, by the compositor's times in the press
//!   and in the frame's callback. It sends the callback as it composites the
//!   frame, which a display would show at the next refresh: one is added.
//!
//! Each press comes from rest, when the shell has no frame under way, so
//! that the next frame is the one the press asked for.
//!
//! Nothing here has a graphics processor: the shell draws in software, which
//! takes most of the time measured.

use std::fmt;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use hearth_test_inputplumber::{FakeInputPlumber, SystemBus};

use crate::shell_screens::layout::{FOCUS_FILL, Frame, Home, MARGIN_X};
use crate::shell_screens::{
    CONTROLLER, Guard, OUTPUT, PRESS, SHELL_MODE, SIZES, SOCKET_NAME, STILL, await_capture,
    build_dir, command, create, parse_size, press, qml_warnings, read_log, start_compositor,
    wait_until,
};
use crate::{recreate_dir, repo_root, run_command};

/// The keyboard's shares, and its size in the units of `Metrics`.
const COLUMNS: f64 = 12.0;
const ROWS: f64 = 5.0;
const KEYBOARD_WIDTH: f64 = 1600.0;
const KEYBOARD_HEIGHT: f64 = 520.0;
const KEYBOARD_BOTTOM: f64 = 100.0;

/// Past the fade of a key let go, the longest animation of the keyboard.
const REST: Duration = Duration::from_millis(250);
/// One refresh of the virtual output, in milliseconds.
const REFRESH_MS: f64 = 1000.0 / 60.0;
/// Past the hold that opens a letter's forms.
const HOLD: Duration = Duration::from_millis(700);
/// So many presses make a median.
const LEAST_PRESSES: usize = 5;
/// The budget from a press to its frame on the output, which the median
/// press keeps even here at `JUDGED`, the size of a handheld. The larger
/// sizes only report: software rendering is most of what they measure.
const BUDGET_MS: f64 = 50.0;
const JUDGED: (u32, u32) = (1280, 800);

#[derive(clap::Args)]
pub struct Args {
    /// Directory for the captures and the logs.
    #[arg(long, default_value = "target/text-entry")]
    out: PathBuf,
    /// Output size to type at, one of those the design targets; repeat for
    /// more [default: all of them].
    #[arg(long = "size", value_name = "WIDTHxHEIGHT", value_parser = parse_size)]
    sizes: Vec<(u32, u32)>,
}

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    run_command(Command::new(env!("CARGO")).current_dir(&root).args([
        "build",
        "--locked",
        "-p",
        "hearth-compositor",
        "-p",
        "hearth-shell",
        "--bin",
        "hearth-compositor",
        "--example",
        "text-entry",
    ]))?;
    let out = root.join(&args.out);
    recreate_dir(&out)?;
    let work = tempfile::tempdir()?;
    let bus = SystemBus::start(work.path())?;
    let mut plumber = FakeInputPlumber::start(&bus)?;
    plumber.add_device()?;

    let sizes = if args.sizes.is_empty() {
        &SIZES[..]
    } else {
        &args.sizes
    };
    let mut failures = Vec::new();
    for &(width, height) in sizes {
        let size = format!("{width}x{height}");
        let console = |name: &str, args: &[&str]| {
            let runtime = work.path().join(format!("{size}-{name}"));
            Console::start(
                &build_dir(&root),
                &runtime,
                &out,
                (width, height),
                name,
                args,
                &bus,
            )
            .with_context(|| format!("{name} at {size}"))
        };
        for (name, args, type_on) in [
            ("name", &[][..], type_a_name as fn(&Console, &_) -> _),
            (
                "password",
                &["--password", "--text", "hearth-2"],
                type_a_password,
            ),
            ("french", &["--language", "fr_FR"], type_in_french),
        ] {
            let console = console(name, args)?;
            let typed: Result<()> = type_on(&console, &plumber);
            typed.with_context(|| format!("{name} at {size}"))?;
            let log = read_log(&console.shell_log)?;
            failures.extend(qml_warnings(&log));
            if name != "name" {
                continue;
            }
            for input in [Input::Touch, Input::Controller] {
                let presses = frames(&log, input);
                ensure!(
                    presses.len() >= LEAST_PRESSES,
                    "{size}: {} timed presses by {input}, see the shell's log",
                    presses.len()
                );
                let latency = Latency::of(&presses).context("no press")?;
                println!("{size}, {input}: {latency}");
                if (width, height) == JUDGED && latency.output.median > BUDGET_MS {
                    failures.push(format!(
                        "{size}: the median {input} takes over {BUDGET_MS} ms to show"
                    ));
                }
            }
        }
    }
    println!("captures in {}", out.display());
    if !failures.is_empty() {
        bail!("text entry failed:\n{}", failures.join("\n"));
    }
    Ok(())
}

/// Types "Hearth né" by controller, finger and a letter's forms, over the
/// two pages, and confirms.
fn type_a_name(console: &Console, plumber: &FakeInputPlumber) -> Result<()> {
    console.capture("open", (2, 4))?;
    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    // From G to H, then back for the measure's sake.
    for button in ["ui_right", "ui_left", "ui_right"] {
        click(plumber, button)?;
    }
    click(plumber, "ui_accept")?;
    for (row, column) in [(1, 2), (2, 0), (1, 3), (1, 4)] {
        console.tap(row, column)?;
    }
    console.touch("down", (2, 5))?;
    console.capture("pressed", (2, 5))?;
    console.touch("up", (2, 5))?;
    thread::sleep(REST);
    // Space, by its button.
    click(plumber, "ui_action")?;
    console.tap(3, 7)?;
    console.touch("down", (1, 2))?;
    thread::sleep(HOLD);
    console.touch("motion", (0, 3))?;
    console.capture("forms", (0, 3))?;
    console.touch("up", (0, 3))?;
    thread::sleep(REST);
    // To the symbols and back.
    click(plumber, "ui_r2")?;
    console.capture("symbols", (2, 5))?;
    click(plumber, "ui_r2")?;
    // Done, at the end of the last row.
    console.tap(4, 10)?;
    console.expect("entered Hearth né")
}

/// Types by the letters that AZERTY moves, an accent by controller, then
/// goes on to the next arrangement.
fn type_in_french(console: &Console, plumber: &FakeInputPlumber) -> Result<()> {
    console.capture("open", (2, 4))?;
    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    // A, z, q, w and m.
    for (row, column) in [(1, 0), (1, 1), (2, 0), (3, 2), (2, 9)] {
        console.tap(row, column)?;
    }
    // From g to e: the first direction only brings the focus back.
    for button in ["ui_up", "ui_up", "ui_left", "ui_left"] {
        click(plumber, button)?;
    }
    console.capture("hint", (1, 2))?;
    plumber.emit_intercepted(CONTROLLER, "ui_accept", 1.0)?;
    thread::sleep(HOLD);
    plumber.emit_intercepted(CONTROLLER, "ui_accept", 0.0)?;
    click(plumber, "ui_right")?;
    console.capture("forms", (0, 3))?;
    click(plumber, "ui_accept")?;
    // To QWERTZ, where z is on the right of t.
    console.touch("down", (4, 2))?;
    console.capture_when("arrangement", |_| true)?;
    console.touch("up", (4, 2))?;
    thread::sleep(REST);
    console.tap(1, 5)?;
    click(plumber, "ui_option")?;
    console.expect("entered Azqwméz")
}

/// Shows a password whole with the eye, hides it, and cancels.
fn type_a_password(console: &Console, plumber: &FakeInputPlumber) -> Result<()> {
    console.capture("open", (2, 4))?;
    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    let eye = (4, 7);
    console.touch("down", eye)?;
    console.capture("shown", eye)?;
    console.touch("up", eye)?;
    console.tap(eye.0, eye.1)?;
    click(plumber, "ui_back")?;
    console.expect("cancelled")
}

/// Presses a button and lets the shell come to rest.
fn click(plumber: &FakeInputPlumber, button: &str) -> Result<()> {
    press(plumber, button)?;
    thread::sleep(REST);
    Ok(())
}

/// A compositor, the shell with text entry open on it, and their files.
struct Console {
    /// Before the compositor, which it needs until its end.
    _shell: Guard,
    _compositor: Guard,
    control: PathBuf,
    out: PathBuf,
    /// The size and what is typed, which name the files.
    name: String,
    shell_log: PathBuf,
    answers: PathBuf,
    size: (u32, u32),
}

impl Console {
    fn start(
        bin: &Path,
        runtime: &Path,
        out: &Path,
        size: (u32, u32),
        name: &str,
        args: &[&str],
        bus: &SystemBus,
    ) -> Result<Console> {
        fs::create_dir(runtime)?;
        fs::set_permissions(runtime, fs::Permissions::from_mode(0o700))?;
        let output = format!("{}x{}", size.0, size.1);
        let name = format!("{output}-{name}");
        let control = runtime.join("control");
        let log = out.join(format!("{name}-compositor.log"));
        let compositor = start_compositor(bin, runtime, &control, &output, bus, &log)?;
        command(&control, &format!("touchscreen {OUTPUT}"))?;
        let shell_log = out.join(format!("{name}-shell.log"));
        let answers = runtime.join("answers");
        let shell = Guard(
            Command::new(bin.join("examples/text-entry"))
                .args(args)
                .env("XDG_RUNTIME_DIR", runtime)
                .env("WAYLAND_DISPLAY", SOCKET_NAME)
                .env("WAYLAND_DEBUG", "client")
                .env("QT_QPA_PLATFORM", "wayland")
                .env("QT_FORCE_STDERR_LOGGING", "1")
                .env_remove("JOURNAL_STREAM")
                .stdin(Stdio::null())
                .stdout(create(&answers)?)
                .stderr(create(&shell_log)?)
                .spawn()
                .context("cannot start the text-entry example")?,
        );
        Ok(Console {
            _shell: shell,
            _compositor: compositor,
            control,
            out: out.to_owned(),
            name,
            shell_log,
            answers,
            size,
        })
    }

    /// Captures the screen once it is still and a cell of the keyboard is
    /// lit.
    fn capture(&self, screen: &str, (row, column): (u8, u8)) -> Result<()> {
        self.capture_when(screen, |frame: &Frame| {
            let (x, y) = self.point(Home::new(frame).px(1.0), (row, column));
            // Beside the character.
            let beside = Home::new(frame).px(40.0);
            frame.colour(x - beside, y) == Some(FOCUS_FILL)
        })
    }

    fn capture_when(&self, screen: &str, ready: impl Fn(&Frame) -> bool) -> Result<()> {
        let path = self.out.join(format!("{}-{screen}.png", self.name));
        await_capture(&self.control, OUTPUT, &path, STILL, &ready)
            .with_context(|| format!("waiting for {screen}"))?;
        Ok(())
    }

    /// A finger touches and leaves a cell of the keyboard.
    fn tap(&self, row: u8, column: u8) -> Result<()> {
        self.touch("down", (row, column))?;
        thread::sleep(PRESS);
        self.touch("up", (row, column))?;
        thread::sleep(REST);
        Ok(())
    }

    fn touch(&self, phase: &str, cell: (u8, u8)) -> Result<()> {
        let (width, height) = self.size;
        let (x, y) = self.point(f64::from(height) / 1080.0, cell);
        let place = match phase {
            "up" => String::new(),
            _ => format!(" {} {}", x / f64::from(width), y / f64::from(height)),
        };
        command(&self.control, &format!("touch {OUTPUT} {phase} 1{place}"))
    }

    /// The middle of a cell on the output.
    fn point(&self, unit: f64, (row, column): (u8, u8)) -> (f64, f64) {
        let (output_width, output_height) = (f64::from(self.size.0), f64::from(self.size.1));
        let width = (KEYBOARD_WIDTH * unit).min(output_width - 2.0 * MARGIN_X * unit);
        let height = KEYBOARD_HEIGHT * unit;
        let left = (output_width - width) / 2.0;
        let top = output_height - KEYBOARD_BOTTOM * unit - height;
        (
            left + width * (f64::from(column) + 0.5) / COLUMNS,
            top + height * (f64::from(row) + 0.5) / ROWS,
        )
    }

    fn expect(&self, answer: &str) -> Result<()> {
        wait_until(
            || Ok(!fs::read_to_string(&self.answers)?.is_empty()),
            "the text",
        )?;
        let answers = fs::read_to_string(&self.answers)?;
        ensure!(
            answers.trim_end() == answer,
            "expected `{answer}`, got `{answers}`"
        );
        Ok(())
    }
}

/// What a player types with.
#[derive(Clone, Copy)]
enum Input {
    Touch,
    Controller,
}

impl Input {
    /// The compositor's time of a press of this kind, when a message brings
    /// one to the shell.
    fn time_in(self, message: &str) -> Option<f64> {
        let (event, time) = match self {
            Self::Touch => ("wl_touch", argument(message, "down", 1)?),
            Self::Controller => {
                let pressed = argument(message, "action", 1)? == "1";
                let time = argument(message, "action", 2)?;
                ("hearth_shell_v1", pressed.then_some(time)?)
            }
        };
        message
            .starts_with(event)
            .then_some(time)
            .and_then(|time| time.parse().ok())
    }
}

/// An argument of a message, by its rank, when the message is `name`.
fn argument<'a>(message: &'a str, name: &str, rank: usize) -> Option<&'a str> {
    let (object, arguments) = message.split_once('(')?;
    let (_, event) = object.split_once('.')?;
    let arguments = arguments.strip_suffix(')')?;
    (event == name)
        .then(|| arguments.split(", ").nth(rank))
        .flatten()
}

impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Touch => "touch",
            Self::Controller => "button",
        })
    }
}

/// The spans of a press, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Press {
    /// From the shell's receipt to its commit of the frame.
    submitted: f64,
    /// From the compositor's receipt to the end of the refresh that shows it.
    shown: f64,
}

/// The presses of a kind that found the shell at rest, in a log of
/// `WAYLAND_DEBUG=client`, each with the frame that followed. The shell asks
/// for a frame's callback as it begins to submit it, so it is at rest once every
/// callback asked for has come.
fn frames(log: &str, input: Input) -> Vec<Press> {
    let messages: Vec<_> = log.lines().filter_map(message).collect();
    let mut presses = Vec::new();
    let mut awaited = Vec::new();
    for (index, &(received, text)) in messages.iter().enumerate() {
        if let Some(callback) = callback_of(text) {
            awaited.push(callback);
        }
        awaited.retain(|callback| done(text, callback).is_none());
        let Some(pressed) = input.time_in(text).filter(|_| awaited.is_empty()) else {
            continue;
        };
        let mut after = messages[index + 1..].iter();
        let callback = after.find_map(|(_, text)| callback_of(text));
        let submitted = after
            .find(|(_, text)| text.starts_with("-> wl_surface") && text.ends_with(".commit()"));
        let composited =
            callback.and_then(|callback| after.find_map(|(_, text)| done(text, callback)));
        if let (Some((submitted, _)), Some(composited)) = (submitted, composited) {
            presses.push(Press {
                submitted: submitted - received,
                shown: composited - pressed + REFRESH_MS,
            });
        }
    }
    presses
}

/// The callback that a surface's `frame` request creates.
fn callback_of(message: &str) -> Option<&str> {
    message
        .strip_prefix("-> wl_surface")
        .and_then(|request| argument(request, "frame", 0))
        .and_then(|callback| callback.strip_prefix("new id "))
}

/// The compositor's time in the `done` event of `callback`.
fn done(message: &str, callback: &str) -> Option<f64> {
    let (object, _) = message.split_once('.')?;
    (object == callback)
        .then(|| argument(message, "done", 0)?.parse().ok())
        .flatten()
}

/// The time in milliseconds and the text of a line libwayland logged, such
/// as `[ 123.456] {Default Queue} -> wl_surface#4.commit()`; versions before
/// 1.23 name no queue and write `wl_surface@4`.
fn message(line: &str) -> Option<(f64, &str)> {
    let (time, text) = line.strip_prefix('[')?.split_once(']')?;
    let text = text.trim_start();
    let text = match text.strip_prefix('{') {
        Some(queued) => queued.split_once('}')?.1.trim_start(),
        None => text,
    };
    Some((time.trim().parse().ok()?, text))
}

#[derive(Debug, PartialEq)]
struct Spread {
    median: f64,
    worst: f64,
}

impl Spread {
    fn of(mut values: Vec<f64>) -> Option<Spread> {
        values.sort_by(f64::total_cmp);
        Some(Spread {
            median: *values.get(values.len() / 2)?,
            worst: *values.last()?,
        })
    }
}

struct Latency {
    presses: usize,
    submission: Spread,
    output: Spread,
}

impl Latency {
    fn of(presses: &[Press]) -> Option<Latency> {
        Some(Latency {
            presses: presses.len(),
            submission: Spread::of(presses.iter().map(|press| press.submitted).collect())?,
            output: Spread::of(presses.iter().map(|press| press.shown).collect())?,
        })
    }
}

impl fmt::Display for Latency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} presses, submitted after {:.1} ms (at worst {:.1}), on the output after {:.1} ms (at worst {:.1})",
            self.presses,
            self.submission.median,
            self.submission.worst,
            self.output.median,
            self.output.worst
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_from_rest_is_timed_to_its_frame() {
        let log = "\
2026-12-22T07:34:00Z  INFO hearth_shell: home shown
[    100.000]  -> wl_surface@18.frame(new id wl_callback@24)
[    101.000] wl_touch@12.down(12, 5000, wl_surface@18, 1, 96.7, 533.3)
[    102.000]  -> wl_surface@18.commit()
[    103.000] wl_callback@24.done(5002)
[    160.000] wl_touch@12.up(14, 5059, 1)
[    401.000] wl_touch@12.down(16, 5300, wl_surface@18, 1, 96.7, 533.3)
[    408.000]  -> wl_surface@18.frame(new id wl_callback@25)
[    409.500]  -> wl_surface@18.commit()
[    411.000] wl_callback@24.done(0)
[    412.500] wl_callback@25.done(5311)
";
        let press = Press {
            submitted: 8.5,
            shown: 11.0 + REFRESH_MS,
        };
        assert_eq!(frames(log, Input::Touch), [press]);
        assert_eq!(frames(log, Input::Controller), []);
    }

    #[test]
    fn the_messages_of_newer_libraries_are_read_too() {
        let log = "\
[ 200.000] {Default Queue} hearth_shell_v1#16.action(0, 1, 5000)
[ 201.000] {Default Queue}  -> wl_surface#18.frame(new id wl_callback#24)
[ 204.000] {Default Queue}  -> wl_surface#18.commit()
[ 206.000] {Default Queue} wl_callback#24.done(5006)
[ 260.000] {Default Queue} hearth_shell_v1#16.action(0, 0, 5060)
";
        let press = Press {
            submitted: 4.0,
            shown: 6.0 + REFRESH_MS,
        };
        assert_eq!(frames(log, Input::Controller), [press]);
    }

    #[test]
    fn the_middle_and_the_worst_press_sum_up_a_kind() {
        assert_eq!(Spread::of(vec![]), None);
        let spread = Spread {
            median: 2.0,
            worst: 9.0,
        };
        assert_eq!(Spread::of(vec![9.0, 1.0, 2.0]), Some(spread));
    }
}
