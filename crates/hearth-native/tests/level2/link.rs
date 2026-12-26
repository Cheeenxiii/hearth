//! What an app is told over its socket. The app is this test: the socket is in
//! the `/run` of the unit, which its engine's root shows.

use std::io::{BufRead as _, BufReader, ErrorKind, Write as _};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use hearth_test_unit::Unit;

use crate::harness::Console;
use crate::{TestResult, play_forever};

/// The app's end of its socket.
struct App {
    stream: UnixStream,
    lines: BufReader<UnixStream>,
}

impl App {
    fn connect(unit: &Unit) -> anyhow::Result<App> {
        let socket = format!("/proc/{}/root/run/hearth/app.sock", unit.first()?);
        let stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let lines = BufReader::new(stream.try_clone()?);
        Ok(App { stream, lines })
    }

    fn say(&mut self, line: &str) -> TestResult {
        // In one write: the engine may close the connection as soon as it has read the line.
        Ok(self.stream.write_all(format!("{line}\n").as_bytes())?)
    }

    /// The next line; an empty one once the connection is closed. The kernel calls that a
    /// reset when the engine left a part of what the app said unread.
    fn hear(&mut self) -> anyhow::Result<String> {
        let mut line = String::new();
        match self.lines.read_line(&mut line) {
            Err(error) if error.kind() != ErrorKind::ConnectionReset => Err(error.into()),
            _ => Ok(line.trim_end().to_owned()),
        }
    }
}

/// Starts an app that runs until it is told to end.
fn open_app(console: &mut Console) -> anyhow::Result<Unit> {
    let recipe = include_str!("recipe.toml").replace("type = \"game\"", "type = \"app\"");
    console.write("game/recipe.toml", &recipe)?;
    play_forever(
        console,
        "echo $HEARTH_APP > ~/socket; while :; do sleep 0.02; done & echo > ~/started; wait",
    )
}

#[test]
fn an_app_follows_the_buttons_of_the_controller() -> TestResult {
    let mut console = Console::new()?;
    let unit = open_app(&mut console)?;
    let socket = std::fs::read_to_string(console.path("saves/ann/home/socket"))?;
    assert_eq!(socket, "/run/hearth/app.sock\n");
    let mut app = App::connect(&unit)?;
    assert_eq!(app.hear()?, "button_labels xbox");
    assert_eq!(app.hear()?, "confirm_button bottom");
    let control = unit.control()?;
    zbus::block_on(control.set_button_labels("nintendo"))?;
    assert_eq!(app.hear()?, "button_labels nintendo");
    zbus::block_on(control.set_confirm_button("right"))?;
    assert_eq!(app.hear()?, "confirm_button right");

    // A new connection takes the place of the one before.
    let mut again = App::connect(&unit)?;
    assert_eq!(app.hear()?, "");
    assert_eq!(again.hear()?, "button_labels nintendo");
    Ok(())
}

#[test]
fn what_an_app_has_no_reason_to_say_closes_its_connection() -> TestResult {
    let mut console = Console::new()?;
    let unit = open_app(&mut console)?;
    let endless = "x".repeat(64);
    for line in ["hello", "ready", "pause-notice\npause-notice", &endless] {
        let mut app = App::connect(&unit)?;
        app.hear()?;
        app.hear()?;
        app.say(line)?;
        assert_eq!(app.hear()?, "", "after {line}");
    }
    Ok(())
}

#[test]
fn connections_that_come_and_go_cost_the_engine_nothing() -> TestResult {
    let mut console = Console::new()?;
    let unit = open_app(&mut console)?;
    for _ in 0..50 {
        drop(App::connect(&unit)?);
    }
    let mut app = App::connect(&unit)?;
    assert_eq!(app.hear()?, "button_labels xbox");
    let ticks = || processor_ticks(&unit.first()?);
    let before = ticks()?;
    std::thread::sleep(Duration::from_secs(1));
    let spent = ticks()? - before;
    assert!(spent < 20, "{spent} ticks in a second");
    Ok(())
}

/// The processor time that a process spent, in hundredths of a second.
fn processor_ticks(pid: &str) -> anyhow::Result<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let (_, fields) = stat.rsplit_once(')').context("no name")?;
    let mut times = fields.split_whitespace().skip(11).map(str::parse::<u64>);
    let user = times.next().context("no user time")??;
    let system = times.next().context("no system time")??;
    Ok(user + system)
}

#[test]
fn a_pause_waits_for_an_app_that_asked_to_be_told() -> TestResult {
    let mut console = Console::new()?;
    let unit = open_app(&mut console)?;
    let mut app = App::connect(&unit)?;
    app.hear()?;
    app.hear()?;
    let control = unit.control()?;
    let pause = || -> anyhow::Result<Duration> {
        let asked = Instant::now();
        zbus::block_on(control.pause())?;
        assert_eq!(zbus::block_on(control.state())?, "paused");
        Ok(asked.elapsed())
    };
    let resume = || zbus::block_on(control.resume());

    // It did not ask.
    assert!(pause()? < Duration::from_millis(500));
    resume()?;

    app.say("pause-notice")?;
    let mut ready = App {
        stream: app.stream.try_clone()?,
        lines: app.lines,
    };
    let answers = std::thread::spawn(move || -> anyhow::Result<App> {
        assert_eq!(ready.hear()?, "pause");
        ready.say("ready")?;
        assert_eq!(ready.hear()?, "resume");
        Ok(ready)
    });
    // The line that asks may be read after the call that follows it.
    std::thread::sleep(Duration::from_millis(200));
    assert!(pause()? < Duration::from_millis(500));
    resume()?;
    let mut app = answers.join().ok().context("the app failed")??;

    // An app that does not answer holds up the pause for a second.
    let held_up = |waited: Duration| {
        let waited = waited.as_secs_f32();
        assert!((1.0..1.6).contains(&waited), "{waited} s");
    };
    held_up(pause()?);
    resume()?;
    // Its late answer is not one to the next pause.
    let late = std::thread::spawn(move || -> anyhow::Result<App> {
        for line in ["pause", "resume", "pause"] {
            assert_eq!(app.hear()?, line);
        }
        app.say("ready")?;
        Ok(app)
    });
    held_up(pause()?);
    let _app = late.join().ok().context("the app failed")??;
    Ok(())
}
