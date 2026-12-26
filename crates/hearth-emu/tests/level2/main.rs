//! Level 2 scenarios: the real game host, with a test core, on the real
//! headless compositor and a private PipeWire graph.
//!
//! The test core (`test_core.c`) draws four coloured quadrants, a marker
//! that is green when it found a complete save at its first frame, a marker
//! that is yellow when the rumble interface was answered and refused a
//! controller that is not there, and its frame count in binary; it plays a
//! 1 kHz tone, writes its save from frame 120 and then stamps every frame's
//! number into it, so the save never settles and is committed only by the 5 s deadline or a forced
//! commit. The 240x160 picture is shown at 5x on the 1280x800 output,
//! centred: source pixel (x, y) covers screen pixels from (40 + 5x, 5y).

mod hardware;
mod levels;
#[path = "../support/mod.rs"]
mod support;
mod test_core;
mod two_screens;

use std::io::ErrorKind;
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, ensure};
use inotify::{EventMask, Inotify, WatchMask};
use rustix::process::Signal;

use crate::support::game_client::GameClient;
use crate::support::harness::{self, EXTERNAL, Frame, Game, Session, wait_until};
use crate::test_core::TestGames as _;
use hearth_test_pipewire::{dominant_frequency, rms};

/// Scenarios share a few CPU cores with software rendering and real-time
/// audio; one at a time keeps their timing meaningful.
static SERIAL: Mutex<()> = Mutex::new(());

const SCALE: u32 = 5;
const LEFT: u32 = 40;
const SAVE_SIZE: usize = 8192;
const STAMP_SIZE: usize = 4;
const SAVE_FRAME: u32 = 120;
/// Frames the test core runs past the first change of its save before the
/// deadline commits it: 5 s at 60 fps.
const DEADLINE_FRAMES: u32 = 300;
const TONE_HZ: u32 = 1000;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const YELLOW: [u8; 3] = [255, 255, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// The screen pixel at the centre of source pixel (x, y).
fn source(frame: &Frame, x: u32, y: u32) -> [u8; 3] {
    frame.pixel(LEFT + SCALE * x + SCALE / 2, SCALE * y + SCALE / 2)
}

/// The frame count the test core shows.
fn frame_count(frame: &Frame) -> u32 {
    (0..24)
        .filter(|bit| source(frame, bit * 10 + 5, 156) == WHITE)
        .map(|bit| 1 << bit)
        .sum()
}

fn shows_the_game(frame: &Frame) -> bool {
    source(frame, 60, 40) == RED
}

/// The test core's tone, within the pitch the audio rate control may
/// apply while it settles.
fn is_the_tone(samples: &[f32]) -> bool {
    dominant_frequency(samples, 900, 1100).is_some_and(|hz| hz.abs_diff(TONE_HZ) <= TONE_HZ / 100)
}

/// The frame after which the test core's save in the newest generation of
/// the container in `save_dir` was taken, if that save is complete.
fn saved_frame(save_dir: &Path) -> Option<u32> {
    let data = hearth_test_save::saved_ram(save_dir)?;
    if data.len() != SAVE_SIZE {
        return None;
    }
    let (body, stamp) = data.split_at(SAVE_SIZE - STAMP_SIZE);
    let complete = body
        .iter()
        .enumerate()
        .all(|(i, &b)| b == (i * 7 + 1) as u8);
    complete.then(|| u32::from_le_bytes([stamp[0], stamp[1], stamp[2], stamp[3]]))
}

#[test]
fn a_game_is_shown_and_heard() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    ensure!(client.state()? == "running");

    let frame = session.capture_until(shows_the_game)?;
    ensure!((frame.width, frame.height) == harness::OUTPUT_SIZE);
    for (x, y, colour) in [
        (60, 40, RED),
        (180, 40, GREEN),
        (60, 120, BLUE),
        (180, 120, WHITE),
    ] {
        ensure!(
            source(&frame, x, y) == colour,
            "source pixel ({x}, {y}) is not {colour:?}"
        );
    }
    // Pillarbox bars, and blocks of exactly 5x5 screen pixels.
    ensure!(frame.pixel(LEFT - 1, 400) == BLACK && frame.pixel(1240, 400) == BLACK);
    ensure!(frame.pixel(LEFT, 0) == RED && frame.pixel(LEFT + SCALE * 120 - 1, 0) == RED);
    ensure!(frame.pixel(LEFT + SCALE * 120, 0) == GREEN);
    ensure!(source(&frame, 16, 16) == BLACK, "no save was there to load");
    ensure!(
        source(&frame, 36, 16) == YELLOW,
        "the rumble interface was not answered, or a controller was found"
    );

    let first = frame_count(&frame);
    let later = frame_count(&session.capture_until(|f| frame_count(f) > first + 30)?);
    ensure!(later > first);

    let dump = session.audio().dump()?;
    ensure!(
        dump.contains("\"media.role\": \"Game\""),
        "no stream with media.role Game"
    );
    ensure!(
        dump.contains("\"application.id\": \"hearth-emu\""),
        "no stream of hearth-emu"
    );
    let recording = session.audio().record(&session.dir().join("play.wav"))?;
    thread::sleep(Duration::from_millis(1500));
    let capture = recording.stop()?;
    let start = capture.sound_start(0.05).unwrap_or(Duration::ZERO);
    let tone = capture.window(
        start + Duration::from_millis(300),
        start + Duration::from_millis(800),
    );
    ensure!(rms(&tone) > 0.1, "the tone is missing: rms {}", rms(&tone));
    ensure!(is_the_tone(&tone), "the tone is not 1 kHz");
    Ok(())
}

#[test]
fn a_game_does_not_start_with_a_flash() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_with(test_core::BLANK_CONTENT)?;
    game.connect()?;
    let first = session.capture_until(|f| shows_the_game(f) || source(f, 60, 40)[0] > 100)?;
    ensure!(shows_the_game(&first), "white came before the game");
    Ok(())
}

#[test]
fn a_multitap_is_connected_only_for_the_games_made_for_one() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let file = tempfile::NamedTempFile::new()?;
    // The key is the SHA-1 of `test_core::CONTENT`.
    std::fs::write(
        &file,
        "[[multitap]]\ndevices = [1, 513]\n\
         games.227f601e8c1a555006115239cdc38e382e7bdf47 = \"Game\"\n",
    )?;
    let path = file.path().to_str().context("a path that is not UTF-8")?;
    let connected = |content| -> anyhow::Result<bool> {
        let game = session.launch_as("snes", content, &["--multitaps", path])?;
        game.connect()?;
        let log = game.log();
        Ok(log.contains("port 1 has device 1\n") && log.contains("port 2 has device 513\n"))
    };
    ensure!(connected(test_core::CONTENT)?);
    ensure!(!connected(test_core::TALL_CONTENT)?);
    Ok(())
}

#[test]
fn pause_stops_the_game_and_its_sound() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let launched = Instant::now();
    let game = session.launch()?;
    let client = game.connect()?;
    let saves = session.save_dir()?;
    session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?;

    let recording = session.audio().record(&session.dir().join("pause.wav"))?;
    thread::sleep(Duration::from_millis(800));
    ensure!(
        saved_frame(&saves).is_none(),
        "the save was committed before the pause"
    );
    let watch = client.watch_state()?;
    client.pause()?;
    let paused_at = Instant::now();
    ensure!(client.state()? == "paused");
    ensure!(watch.next(harness::TIMEOUT)? == "paused");

    // The save is durable once Pause() returns, as of the last frame run.
    let frozen = saved_frame(&saves).context("no save after the pause")?;
    // The picture stays, frozen on that frame.
    session.capture_until(|f| frame_count(f) == frozen)?;
    thread::sleep(Duration::from_millis(500));
    let still = session.capture()?;
    ensure!(
        shows_the_game(&still) && frame_count(&still) == frozen,
        "the game ran while paused"
    );
    // Play time stops with the game, and pausing twice is harmless.
    let played = client.play_time()?;
    ensure!(
        (1..=launched.elapsed().as_secs()).contains(&played),
        "play time {played} s"
    );
    client.pause()?;
    // Longer than the property's one-second resolution.
    thread::sleep(Duration::from_millis(1100));
    ensure!(client.play_time()? == played, "play time ran while paused");

    let resumed_at = Instant::now();
    client.resume()?;
    ensure!(client.state()? == "running");
    // Captures stall the headless compositor while it encodes them, and the
    // game with it: none is taken while the sound is measured.
    thread::sleep(Duration::from_millis(1000));
    let capture = recording.stop()?;
    session.capture_until(|f| frame_count(f) > frozen + 30)?;

    // The recorder's first sample and the test's clock are not aligned, so
    // the pause is located in the recording: it is the longest silence. The
    // check below detects sound played after Pause() returned for longer than
    // the latency between Pause() returning and the sound stopping, plus the
    // latency of the restart after Resume(), minus one block. Time the
    // recorder lost may have been part of the silence; a longer loss could
    // hide sound that was played.
    let ms = Duration::from_millis;
    let block = ms(10);
    let (silence_start, silence_end) = capture
        .longest_silence(block, 0.001)
        .context("the recording has no silence")?;
    ensure!(
        silence_start >= ms(400),
        "the silence starts at {silence_start:?}, less than 400 ms into the recording"
    );
    ensure!(
        capture.duration() >= silence_end + ms(500),
        "the silence ends at {silence_end:?}, less than 500 ms before the end of the recording"
    );
    let paused_for = resumed_at.duration_since(paused_at);
    ensure!(
        capture.lost() < ms(400),
        "the recording lost {:?}, too much to judge the pause",
        capture.lost()
    );
    ensure!(
        silence_end - silence_start + capture.lost() + block >= paused_for,
        "sound while paused: the silence lasts {:?}, the pause {paused_for:?}, \
         and the recording lost {:?}",
        silence_end - silence_start,
        capture.lost()
    );
    let before = capture.window(silence_start.saturating_sub(ms(400)), silence_start);
    ensure!(
        rms(&before) > 0.1,
        "no tone before the pause: rms {}",
        rms(&before)
    );
    let after = capture.window(silence_end + ms(100), silence_end + ms(500));
    ensure!(
        rms(&after) > 0.1,
        "no tone after resuming: rms {}",
        rms(&after)
    );
    ensure!(is_the_tone(&after), "the tone is not 1 kHz after resuming");
    Ok(())
}

/// The time after which the service manager ends a game without a sign of life,
/// as `hearth-emu` asks for it.
const WATCHDOG: Duration = Duration::from_secs(10);

#[test]
fn a_running_and_a_paused_game_ping_the_watchdog_they_ask_for() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    game.wait_notification("WATCHDOG_USEC=10000000")?;
    for paused in [false, true] {
        if paused {
            client.pause()?;
        }
        // One sign of life may have been sent before the pause.
        for _ in 0..3 {
            let ping = game.notification(Instant::now() + WATCHDOG / 2)?;
            ensure!(ping.as_deref() == Some("WATCHDOG=1"), "{ping:?}");
        }
    }
    Ok(())
}

#[test]
fn a_game_that_never_ends_a_frame_stops_pinging_the_watchdog() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_with(test_core::HANGING_CONTENT)?;
    game.wait_notification("READY=1")?;
    game.wait_notification("WATCHDOG_USEC=10000000")?;
    game.show()?;
    // The game hangs at its second second.
    let hung = Instant::now() + WATCHDOG;
    while let Some(ping) = game.notification(Instant::now() + WATCHDOG)? {
        ensure!(ping == "WATCHDOG=1" && Instant::now() < hung, "{ping:?}");
    }
    Ok(())
}

#[test]
fn sigterm_writes_the_save_and_exits_normally() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch()?;
    game.connect()?;
    let saves = session.save_dir()?;
    // Past frame 124, when the save is complete in memory, and before the
    // deadline commits it.
    let shown = frame_count(&session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?);
    ensure!(
        saved_frame(&saves).is_none(),
        "the save was committed early"
    );
    game.signal(Signal::TERM)?;
    game.wait_notification("STOPPING=1")?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    let saved = saved_frame(&saves).context("no save after SIGTERM")?;
    ensure!(
        saved >= shown,
        "the save is from frame {saved}, before {shown}"
    );
    Ok(())
}

#[test]
fn a_game_that_turns_the_console_off_ends_as_a_closed_one() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_with(test_core::OFF_CONTENT)?;
    game.connect()?;
    game.wait_notification("STOPPING=1")?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    // The save is complete from frame 124 on and the deadline has not passed:
    // it was written on the way out, and no frame ran after the last.
    let saved = saved_frame(&session.save_dir()?);
    ensure!(
        saved == Some(test_core::OFF_FRAME),
        "the save is from frame {saved:?}; log:\n{}",
        game.log()
    );
    Ok(())
}

#[test]
fn sigterm_while_the_game_waits_for_its_placement_exits_normally() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    // With no output the compositor places no toplevel and sends no `enter`.
    session.control(&format!("disconnect {}", harness::OUTPUT))?;
    let mut game = session.launch_with_options(&["--picture", "original"])?;
    wait_until(
        || {
            game.log()
                .contains("waiting for the compositor to place the game")
        },
        "the game to wait for its placement",
    )?;
    game.signal(Signal::TERM)?;
    let received = game.notifications_until("STOPPING=1")?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    ensure!(
        !received.iter().any(|line| line == "READY=1"),
        "notifications: {received:?}"
    );
    Ok(())
}

#[test]
fn a_request_during_the_wait_for_placement_is_answered_after_it() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    session.control(&format!("disconnect {}", harness::OUTPUT))?;
    let game = session.launch_with_options(&["--picture", "original"])?;
    wait_until(
        || {
            game.log()
                .contains("waiting for the compositor to place the game")
        },
        "the game to wait for its placement",
    )?;
    thread::scope(|scope| -> anyhow::Result<()> {
        let socket = game.control_socket();
        let paused = scope.spawn(move || -> anyhow::Result<String> {
            let client = GameClient::connect(socket)?;
            client.pause()?;
            client.state()
        });
        // The request reaches the game and waits there: nothing answers it
        // while the game has no output.
        thread::sleep(Duration::from_secs(1));
        ensure!(
            !paused.is_finished(),
            "Pause() was answered before placement"
        );
        session.control(&format!(
            "connect {}:{}x{}",
            harness::OUTPUT,
            harness::OUTPUT_SIZE.0,
            harness::OUTPUT_SIZE.1
        ))?;
        // Placed on the output it binds, the game reports ready and only
        // then answers the request that waited.
        game.wait_notification("READY=1")?;
        let state = paused
            .join()
            .map_err(|_| anyhow::anyhow!("the client thread panicked"))??;
        ensure!(state == "paused", "state {state}; log:\n{}", game.log());
        Ok(())
    })
}

#[test]
fn a_save_survives_a_crash_during_play() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let mut game = session.launch()?;
    game.connect()?;
    // Written during play, without any pause or stop, by the deadline: the
    // save never settles.
    wait_until(|| saved_frame(&saves).is_some(), "the save")?;
    game.signal(Signal::KILL)?;
    game.wait_exit()?;
    let saved = saved_frame(&saves).context("the save is gone")?;
    let deadline = SAVE_FRAME + DEADLINE_FRAMES;
    ensure!(
        saved.abs_diff(deadline) <= 2,
        "committed after frame {saved}, not at the deadline"
    );
    // A file the core wrote itself lands in the engine's core directory.
    let core_file = std::fs::read(saves.join("core/core.sav"))?;
    ensure!(core_file.len() == SAVE_SIZE - STAMP_SIZE);

    let game = session.launch()?;
    game.connect()?;
    let frame = session.capture_until(shows_the_game)?;
    ensure!(
        source(&frame, 16, 16) == GREEN,
        "the saved game was not loaded"
    );
    Ok(())
}

#[test]
fn a_pause_whose_save_cannot_be_written_reports_it_and_the_game_goes_on() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    // A directory where the first generation goes: every commit fails.
    let saves = session.save_dir()?;
    std::fs::create_dir_all(saves.join("save.0/occupied"))?;
    let game = session.launch()?;
    let client = game.connect()?;
    ensure!(client.save_error()?.is_empty());
    session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?;

    client.pause()?;
    ensure!(client.state()? == "paused");
    ensure!(client.save_error()? == "failed", "log:\n{}", game.log());
    ensure!(saved_frame(&saves).is_none());

    client.resume()?;
    let resumed = session.capture()?;
    session.capture_until(|f| frame_count(f) > frame_count(&resumed) + 30)?;
    ensure!(client.save_error()? == "failed");

    client.pause()?;
    ensure!(client.save_error()? == "failed", "log:\n{}", game.log());
    std::fs::remove_dir_all(saves.join("save.0"))?;
    client.pause()?;
    ensure!(client.state()? == "paused");
    ensure!(client.save_error()?.is_empty(), "log:\n{}", game.log());
    saved_frame(&saves).context("the retry did not write the save")?;
    Ok(())
}

#[test]
fn a_game_that_ends_with_its_save_unwritten_exits_with_status_7() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let saves = session.save_dir()?;
    std::fs::create_dir_all(saves.join("save.0/occupied"))?;
    let mut game = session.launch()?;
    game.connect()?;
    session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?;
    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 7, "log:\n{}", game.log());
    Ok(())
}

#[test]
fn files_the_core_writes_as_it_unloads_are_synced_when_the_save_cannot_be_written()
-> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let saves = session.save_dir()?;
    std::fs::create_dir_all(saves.join("save.0/occupied"))?;
    let mut game = session.launch()?;
    game.connect()?;
    session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?;
    let core_dir = saves.join("core");
    let mut accesses = Inotify::init()?;
    accesses.watches().add(
        &core_dir,
        WatchMask::ACCESS | WatchMask::CLOSE_WRITE | WatchMask::OPEN,
    )?;
    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 7, "log:\n{}", game.log());

    let written = std::fs::read(core_dir.join("unload.sav"))?;
    ensure!(written.len() == SAVE_SIZE - STAMP_SIZE);
    // A sync of everything the core wrote lists the directory and opens each
    // file. The watcher, which may not get to run before the process exits,
    // opens the file it was told of and lists nothing.
    let events = queued_events(&mut accesses)?;
    let mut later = events.iter();
    ensure!(
        later.any(|e| *e == (EventMask::CLOSE_WRITE, "unload.sav".into()))
            && later.any(|e| *e == (EventMask::ACCESS | EventMask::ISDIR, String::new()))
            && later.any(|e| *e == (EventMask::OPEN, "unload.sav".into())),
        "the file was not synced after the core wrote it: {events:?}"
    );
    Ok(())
}

/// The events `inotify` holds now, each with the name of its file, empty for
/// the watched directory itself.
fn queued_events(inotify: &mut Inotify) -> anyhow::Result<Vec<(EventMask, String)>> {
    let mut buffer = [0; 4096];
    let mut events = Vec::new();
    loop {
        match inotify.read_events(&mut buffer) {
            Ok(read) => events.extend(read.map(|event| {
                let name = event.name.map(|name| name.to_string_lossy().into_owned());
                (event.mask, name.unwrap_or_default())
            })),
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(events),
            Err(error) => return Err(error.into()),
        }
    }
}

#[test]
fn content_the_core_refuses_exits_with_status_2() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_with(b"not a game")?;
    ensure!(game.exit_code()? == 2, "log:\n{}", game.log());
    ensure!(!game.unit_dir().join("run/game.sock").exists());
    Ok(())
}

#[test]
fn losing_the_compositor_writes_the_save_and_exits_with_status_6() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut session = Session::start()?;
    let mut game = session.launch()?;
    game.connect()?;
    let saves = session.save_dir()?;
    let shown = frame_count(&session.capture_until(|f| frame_count(f) > SAVE_FRAME + 10)?);
    ensure!(
        saved_frame(&saves).is_none(),
        "the save was committed early"
    );
    session.kill_compositor()?;
    ensure!(game.exit_code()? == 6, "log:\n{}", game.log());
    let saved = saved_frame(&saves).context("no save after losing the compositor")?;
    ensure!(
        saved >= shown,
        "the save is from frame {saved}, before {shown}"
    );
    Ok(())
}

/// The bar pixels at the left and right edge, near the top and the bottom.
fn bars(frame: &Frame) -> [[u8; 3]; 4] {
    [
        frame.pixel(20, 20),
        frame.pixel(20, 780),
        frame.pixel(1260, 20),
        frame.pixel(1260, 780),
    ]
}

/// Whether `frame` shows the blurred fill beside the picture: darker than
/// the picture, of the colours of the corners it came from.
fn shows_the_blurred_fill(frame: &Frame) -> bool {
    let [top_left, bottom_left, top_right, bottom_right] = bars(frame);
    // 0.4 of the full brightness, with a little rounding.
    let dark = |p: [u8; 3]| p.iter().all(|&c| c <= 104) && p.iter().any(|&c| c > 20);
    [top_left, bottom_left, top_right, bottom_right]
        .into_iter()
        .all(dark)
        && top_left[0] > top_left[2] + 20
        && bottom_left[2] > bottom_left[0] + 20
        && top_right[1] > top_right[0] + 20
}

fn fills_the_screen(frame: &Frame) -> bool {
    frame.pixel(5, 20) == RED
        && frame.pixel(1275, 20) == GREEN
        && frame.pixel(5, 700) == BLUE
        && frame.pixel(1275, 700) == WHITE
}

fn has_black_bars(frame: &Frame) -> bool {
    bars(frame) == [BLACK; 4] && shows_the_game(frame)
}

#[test]
fn a_blurred_surround_fills_the_bars_with_the_darkened_frame() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_with_options(&["--surround", "blurred"])?;
    let client = game.connect()?;
    ensure!(client.surround()? == "blurred");

    let frame = session.capture_until(shows_the_game)?;
    ensure!(
        shows_the_blurred_fill(&frame),
        "the bars are {:?}; log:\n{}",
        bars(&frame),
        game.log()
    );
    // The picture itself is unchanged, with its sharp edges.
    ensure!(frame.pixel(LEFT, 0) == RED && frame.pixel(LEFT + SCALE * 120, 0) == GREEN);
    ensure!(source(&frame, 180, 120) == WHITE);
    Ok(())
}

#[test]
fn filling_the_screen_stretches_the_picture_to_the_toplevel() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_with_options(&["--fill-screen", "true"])?;
    let client = game.connect()?;
    ensure!(client.fill_screen()?);

    let frame = session.capture_until(fills_the_screen)?;
    ensure!(frame.pixel(1275, 400) != BLACK && frame.pixel(5, 400) != BLACK);
    Ok(())
}

/// The frame count of a paused game, once the last frame emulated before
/// the pause has reached the screen: two captures in a row agree.
fn settled_frame_count(session: &Session) -> anyhow::Result<u32> {
    let mut count = frame_count(&session.capture()?);
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(100));
        let next = frame_count(&session.capture()?);
        if next == count {
            return Ok(count);
        }
        count = next;
    }
    anyhow::bail!("the frame count did not settle")
}

#[test]
fn a_setting_written_while_running_is_drawn_and_the_game_keeps_its_rate() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    session.capture_until(has_black_bars)?;

    // The runner's speed varies, so the rate after the write is compared
    // with the rate before it, measured the same way.
    let before = frame_rate(&session)?;
    client.set_surround("blurred")?;
    ensure!(client.state()? == "running");
    session.capture_until(shows_the_blurred_fill)?;
    let after = frame_rate(&session)?;
    ensure!(after > 0.0, "the game stalled after the write");
    ensure!(
        after >= before / 2.0,
        "{after:.1} fps after the write, {before:.1} before"
    );
    Ok(())
}

/// The game's frames per second of wall time over two captures 2 s apart;
/// captures stall the compositor, so this is only comparable with itself.
fn frame_rate(session: &Session) -> anyhow::Result<f64> {
    let start = Instant::now();
    let first = frame_count(&session.capture()?);
    thread::sleep(Duration::from_secs(2));
    let last = frame_count(&session.capture()?);
    Ok(f64::from(last.saturating_sub(first)) / start.elapsed().as_secs_f64())
}

#[test]
fn settings_written_while_paused_change_the_paused_picture() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    session.capture_until(has_black_bars)?;
    ensure!(client.surround()? == "black" && client.picture()? == "sharp");
    ensure!(!client.fill_screen()?);

    client.pause()?;
    let frozen = settled_frame_count(&session)?;
    client.set_surround("blurred")?;
    ensure!(client.state()? == "paused" && client.surround()? == "blurred");
    // The compositor takes the committed frame a moment after the write
    // returned, so the captures wait for it.
    session.capture_until(shows_the_blurred_fill)?;

    client.set_fill_screen(true)?;
    session.capture_until(fills_the_screen)?;
    client.set_fill_screen(false)?;
    session.capture_until(shows_the_blurred_fill)?;
    client.set_surround("black")?;
    session.capture_until(has_black_bars)?;
    ensure!(
        frame_count(&session.capture()?) == frozen,
        "the game ran while paused"
    );

    // Drawing again did not disturb the pacing: the game runs on, and a
    // change while it runs is drawn too.
    client.resume()?;
    session.capture_until(|f| frame_count(f) > frozen + 30)?;
    client.set_surround("blurred")?;
    let after = session.capture_until(shows_the_blurred_fill)?;
    session.capture_until(|f| frame_count(f) > frame_count(&after) + 30)?;
    Ok(())
}

#[test]
fn soft_filtering_blends_the_edges_of_source_pixels() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    // Two screen pixels before the edge between the red and green quadrants.
    let near_edge = |frame: &Frame| frame.pixel(LEFT + SCALE * 120 - 2, 20);
    let sharp = session.capture_until(shows_the_game)?;
    ensure!(near_edge(&sharp) == RED, "sharp is {:?}", near_edge(&sharp));

    client.set_picture("soft")?;
    ensure!(client.picture()? == "soft");
    let soft = session.capture_until(|f| near_edge(f)[1] > 20)?;
    ensure!(
        near_edge(&soft)[1] > 20,
        "soft is {:?}; log:\n{}",
        near_edge(&soft),
        game.log()
    );
    Ok(())
}

#[test]
fn an_invalid_setting_is_refused_and_the_current_one_is_written_at_once() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    session.capture_until(has_black_bars)?;

    for refused in [
        client.set_picture("crisp"),
        client.set_picture("Sharp"),
        client.set_surround("blur"),
        client.set_surround(""),
    ] {
        ensure!(
            matches!(&refused, Err(zbus::Error::FDO(error))
                if matches!(**error, zbus::fdo::Error::InvalidArgs(_))),
            "{refused:?}"
        );
    }
    ensure!(client.picture()? == "sharp" && client.surround()? == "black");
    ensure!(has_black_bars(&session.capture()?));

    client.set_picture("sharp")?;
    client.set_surround("black")?;
    client.set_fill_screen(false)?;
    Ok(())
}

#[test]
fn a_disc_chosen_while_paused_goes_in_once_resumed() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_list(test_core::DISCS_CONTENT)?;
    let client = game.connect()?;
    ensure!((client.discs()?, client.disc()?) == (3, 1));
    for refused in [client.set_disc(0), client.set_disc(4)] {
        ensure!(
            matches!(&refused, Err(zbus::Error::FDO(error))
                if matches!(**error, zbus::fdo::Error::InvalidArgs(_))),
            "{refused:?}"
        );
    }

    client.pause()?;
    client.set_disc(2)?;
    ensure!(client.disc()? == 2);
    thread::sleep(Duration::from_millis(200));
    ensure!(!game.log().contains("lid open"), "the game cannot see it");
    let resumed = Instant::now();
    client.resume()?;
    wait_until(
        || game.log().contains("lid closed on disc 2"),
        "disc 2 to go in",
    )?;
    ensure!(resumed.elapsed() >= Duration::from_millis(2_900));

    client.set_disc(3)?;
    ensure!(!client.disc_error()?);
    wait_until(
        || client.disc_error().is_ok_and(|failed| failed),
        "the change to fail",
    )?;
    ensure!(client.disc()? == 2, "the disc before is back");
    ensure!(game.log().matches("lid closed on disc 2").count() == 2);
    client.set_disc(2)?;
    ensure!(!client.disc_error()?);
    Ok(())
}

/// Kills the game once its save is written, as a power cut does.
fn cut_power(game: &mut Game, client: &GameClient) -> anyhow::Result<()> {
    client.pause()?;
    game.signal(Signal::KILL)?;
    game.wait_exit()?;
    Ok(())
}

#[test]
fn a_game_starts_with_the_last_disc_read_in_the_drive() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_list(test_core::DISCS_CONTENT)?;
    let client = game.connect()?;
    ensure!(!game.log().contains("starts with disc"), "{}", game.log());
    client.set_disc(2)?;
    wait_until(
        || game.log().contains("lid closed on disc 2"),
        "disc 2 to go in",
    )?;
    client.set_disc(3)?;
    cut_power(&mut game, &client)?;

    let game = session.launch_list(test_core::DISCS_CONTENT)?;
    let client = game.connect()?;
    ensure!(
        game.log().contains("starts with disc 2: HEARTH-TEST 2\n"),
        "{}",
        game.log()
    );
    ensure!(client.disc()? == 2, "disc 3 had not gone in");
    Ok(())
}

#[test]
fn a_game_starts_with_its_first_disc_when_the_last_one_is_damaged() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = session.launch_list(b"HEARTH-TEST 1\nHEARTH-TEST DISCS\nHEARTH-TEST DISCS")?;
    let client = game.connect()?;
    client.set_disc(2)?;
    wait_until(
        || game.log().contains("lid closed on disc 2"),
        "disc 2 to go in",
    )?;
    cut_power(&mut game, &client)?;

    let game = session.launch_list(test_core::DISCS_CONTENT)?;
    let client = game.connect()?;
    ensure!(game.log().contains("starts with disc 3"), "{}", game.log());
    ensure!(client.disc()? == 1);
    Ok(())
}

#[test]
fn a_game_of_one_disc_has_none_to_change() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch()?;
    let client = game.connect()?;
    ensure!((client.discs()?, client.disc()?) == (0, 0));
    ensure!(client.set_disc(1).is_err());
    Ok(())
}

// "Original screen" (ADR 0024). The headless compositor's GLES is software
// rendering: it has timer queries, and every level takes longer than a
// quarter of a frame on it, so the game host settles the lightest level here.
// The properties below hold at every level; `video::original`'s own tests
// draw each level, and the thresholds on real GPUs are unverified until
// level 3 and a device.

/// A game of the NES, whose picture is shown at 5x vertically.
const NES: &str = "nes";
const MEGA_DRIVE: &str = "md";
/// Columns of the red quadrant clear of the test core's markers, and as wide
/// as a whole number of periods of any mask.
const QUADRANT: std::ops::Range<u32> = 300..600;
/// Rows of the red quadrant below the markers.
const QUADRANT_ROWS: std::ops::Range<u32> = 140..380;
/// Lines of the game's picture and of the tall one.
const GAME_LINES: u32 = 160;
const TALL_LINES: u32 = 280;
const SETTLED: &str = "original screen settled";

fn red_along(frame: &Frame, y: u32) -> Vec<f32> {
    QUADRANT.map(|x| f32::from(frame.pixel(x, y)[0])).collect()
}

/// The red of each row of the quadrant, averaged over its columns.
fn red_by_row(frame: &Frame) -> Vec<f32> {
    QUADRANT_ROWS
        .map(|y| red_along(frame, y).iter().sum::<f32>() / QUADRANT.len() as f32)
        .collect()
}

fn range_of(values: &[f32]) -> f32 {
    let high = values.iter().cloned().fold(f32::MIN, f32::max);
    let low = values.iter().cloned().fold(f32::MAX, f32::min);
    high - low
}

/// The rows at which a dark scanline starts, if the rows have a flat
/// colour with dark ones between.
fn dark_rows(frame: &Frame) -> Vec<usize> {
    let rows = red_by_row(frame);
    let high = rows.iter().cloned().fold(f32::MIN, f32::max);
    let low = rows.iter().cloned().fold(f32::MAX, f32::min);
    if high < 1.1 * low {
        return Vec::new();
    }
    let middle = (high + low) / 2.0;
    (1..rows.len())
        .filter(|&i| rows[i] < middle && rows[i - 1] >= middle)
        .collect()
}

fn has_scanlines(frame: &Frame) -> bool {
    dark_rows(frame).len() > 20
}

/// Whether the values repeat with `period` and are not flat.
fn repeats_with(values: &[f32], period: usize) -> bool {
    range_of(values) > 20.0
        && values
            .iter()
            .zip(&values[period..])
            .all(|(a, b)| (a - b).abs() < 0.1 * range_of(values))
}

/// The brightest row of a scanline in the quadrant.
fn brightest_row(frame: &Frame) -> u32 {
    let top = QUADRANT_ROWS.start;
    let rows = red_by_row(frame);
    let (index, _) = rows
        .iter()
        .take(5)
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap_or((0, &0.0));
    top + index as u32
}

/// What a game host logs when it settles "Original screen".
#[derive(Debug, PartialEq, Eq)]
struct Settled {
    screen: String,
    level: String,
    built_in_panel: bool,
    subpixel: String,
}

/// The value of the field `name` of a log line, without quotes.
fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(&format!(" {name}="))?;
    rest.split(' ').next().map(|value| value.trim_matches('"'))
}

fn settled_states(game: &harness::Game) -> anyhow::Result<Vec<Settled>> {
    let log = game.log();
    log.lines()
        .filter(|line| line.contains(SETTLED))
        .map(|line| {
            let get = |name| {
                field(line, name)
                    .map(str::to_owned)
                    .with_context(|| format!("no field {name} in: {line}"))
            };
            Ok(Settled {
                screen: get("screen")?,
                level: get("level")?,
                built_in_panel: get("built_in_panel")? == "true",
                subpixel: get("subpixel")?,
            })
        })
        .collect()
}

/// Whether the game is on screen, drawn without the television's scanlines.
fn shows_a_plain_picture(frame: &Frame) -> bool {
    let reds = red_by_row(frame);
    reds.iter().sum::<f32>() / reds.len() as f32 > 60.0 && !has_scanlines(frame)
}

/// The level that a television game settled at, and where it came from.
fn television_level(game: &harness::Game) -> anyhow::Result<(String, String)> {
    let log = game.log();
    let line = log
        .lines()
        .find(|line| line.contains("television level"))
        .with_context(|| format!("no level was logged; log:\n{log}"))?;
    let get = |name| {
        field(line, name)
            .map(str::to_owned)
            .with_context(|| format!("no field {name} in: {line}"))
    };
    Ok((get("level")?, get("source")?))
}

#[test]
fn the_level_of_a_television_is_remembered_in_the_engine_s_cache() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let cache = tempfile::tempdir()?;
    let options = ["--picture", "original"];

    let entries = || -> anyhow::Result<usize> {
        Ok(std::fs::read_dir(cache.path().join("original-screen"))?.count())
    };

    let first = session.launch_cached(NES, &options, cache.path())?;
    first.connect()?;
    let (level, source) = television_level(&first)?;
    ensure!(source == "measurement", "log:\n{}", first.log());
    ensure!(
        entries()? == 1,
        "the first run left no entry, perhaps because the GPU could not be timed; log:\n{}",
        first.log()
    );
    drop(first);

    let second = session.launch_cached(NES, &options, cache.path())?;
    second.connect()?;
    ensure!(
        television_level(&second)? == (level, "memory".to_owned()),
        "log:\n{}",
        second.log()
    );
    ensure!(entries()? == 1, "the second run changed the entries");
    drop(second);

    // Another television system is another key, so it is measured.
    let third = session.launch_cached(MEGA_DRIVE, &options, cache.path())?;
    third.connect()?;
    ensure!(
        television_level(&third)?.1 == "measurement",
        "log:\n{}",
        third.log()
    );
    ensure!(entries()? == 2, "log:\n{}", third.log());
    Ok(())
}

#[test]
fn a_television_without_a_cache_is_measured_every_time() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    for _ in 0..2 {
        let game = session.launch_as(NES, test_core::CONTENT, &["--picture", "original"])?;
        game.connect()?;
        ensure!(
            television_level(&game)?.1 == "measurement",
            "log:\n{}",
            game.log()
        );
    }
    Ok(())
}

#[test]
fn the_television_draws_scanlines_with_the_period_of_the_game_lines() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(NES, test_core::CONTENT, &["--picture", "original"])?;
    game.connect()?;
    // The player never sees the game without its screen: from the moment
    // the shell shows it, no frame is a plain picture.
    let deadline = Instant::now() + harness::TIMEOUT;
    let frame = loop {
        let frame = session.capture()?;
        ensure!(!shows_a_plain_picture(&frame), "a plain picture was shown");
        if has_scanlines(&frame) {
            break frame;
        }
        ensure!(Instant::now() < deadline, "the game was not shown");
        thread::sleep(Duration::from_millis(20));
    };
    for _ in 0..30 {
        let later = session.capture()?;
        ensure!(!shows_a_plain_picture(&later), "a plain picture was shown");
    }

    let line = harness::OUTPUT_SIZE.1 / GAME_LINES;
    let starts = dark_rows(&frame);
    ensure!(
        starts
            .windows(2)
            .all(|pair| pair[1] - pair[0] == line as usize),
        "dark rows start at {starts:?}, not every {line}"
    );
    // The game's own colours stay: red where the game is red.
    ensure!(
        frame.pixel(400, brightest_row(&frame))[0] > 150,
        "the picture is not red"
    );
    // Three output pixels per line allow a mask; here a line is five: a
    // stripe is two pixels and a triad six.
    let along = red_along(&frame, brightest_row(&frame));
    ensure!(
        repeats_with(&along, 3 * 2) && !repeats_with(&along, 3),
        "no mask of stripes of two pixels: {along:?}"
    );
    Ok(())
}

#[test]
fn the_television_draws_no_mask_when_a_line_is_under_three_pixels() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(NES, test_core::TALL_CONTENT, &["--picture", "original"])?;
    game.connect()?;
    // 800 pixels for 280 lines: 2.9 a line.
    ensure!(harness::OUTPUT_SIZE.1 < 3 * TALL_LINES);
    let frame = session.capture_until(has_scanlines)?;
    let flat = (140..150).all(|y| {
        let along = red_along(&frame, y);
        !repeats_with(&along, 6) && !repeats_with(&along, 3) && range_of(&along) < 25.0
    });
    ensure!(flat, "a mask is drawn: {:?}", red_along(&frame, 143));
    Ok(())
}

#[test]
fn the_lcd_draws_its_grid_at_the_period_of_the_game_pixels() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for system in ["gba", "gbc", "gg"] {
        let session = Session::start()?;
        let game = session.launch_as(system, test_core::CONTENT, &["--picture", "original"])?;
        game.connect()?;
        let frame = session.capture_until(|f| f.pixel(400, 300)[0] > 100)?;
        // 240 game pixels over 1200: five output pixels each.
        let along = red_along(&frame, 300);
        ensure!(
            repeats_with(&along, SCALE as usize),
            "{system}: no grid: {along:?}"
        );
        // The grid gaps are between the pixels, not in the colours: the picture
        // keeps the game's red quadrant and its edges.
        ensure!(
            frame.pixel(LEFT - 1, 400) == BLACK && frame.pixel(LEFT + 20, 20)[0] > 100,
            "{system}"
        );
    }
    Ok(())
}

/// The red of the cell that shows `bit` of the frame count.
fn count_cell(frame: &Frame, bit: u32) -> u8 {
    source(frame, bit * 10 + 5, 156)[0]
}

/// The red of the game's white and black, on whatever screen.
fn white_and_black(frame: &Frame) -> (u8, u8) {
    (source(frame, 180, 100)[0], count_cell(frame, 23))
}

/// The frame count on the slow pixels of the LCD, which have gone more than
/// half of the way to the latest frame.
fn count_on_the_lcd(frame: &Frame) -> u32 {
    let (white, _) = white_and_black(frame);
    (0..24)
        .filter(|&bit| count_cell(frame, bit) > white / 2)
        .map(|bit| 1 << bit)
        .sum()
}

#[test]
fn the_slow_pixels_of_the_lcd_follow_the_game_and_settle_when_it_is_paused() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_with_options(&["--picture", "original"])?;
    let client = game.connect()?;
    let first = session.capture_until(|f| f.pixel(400, 300)[0] > 100)?;
    let first = count_on_the_lcd(&first);
    session.capture_until(|f| count_on_the_lcd(f) > first + 30)?;

    client.pause()?;
    client.set_surround("blurred")?;
    let paused = session.capture_until(|f| f.pixel(LEFT / 2, 400) != BLACK)?;
    // Whether one frame of the game or more passed between the last two that
    // were drawn, one of the two lowest bits differs between them: its cell
    // is between the two colours for as long as the game runs.
    let (white, black) = white_and_black(&paused);
    let cells = [0, 1].map(|bit| count_cell(&paused, bit));
    ensure!(
        cells
            .iter()
            .all(|cell| cell.abs_diff(white) <= 1 || cell.abs_diff(black) <= 1),
        "the paused picture is not settled: {cells:?}, not {white} or {black}"
    );
    Ok(())
}

#[test]
fn the_screen_is_settled_at_placement_and_again_only_when_its_inputs_change() -> anyhow::Result<()>
{
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(NES, test_core::CONTENT, &["--picture", "original"])?;
    let client = game.connect()?;
    let first = settled_states(&game)?;
    ensure!(first.len() == 1, "settled {} times: {first:?}", first.len());
    // The headless output is a built-in panel of unknown subpixels.
    ensure!(
        first[0].screen == "television"
            && first[0].built_in_panel
            && first[0].subpixel == "unknown",
        "{:?}",
        first[0]
    );
    ensure!(
        ["reference", "fast", "lightest"].contains(&first[0].level.as_str()),
        "{:?}",
        first[0]
    );
    // The game host waited for the compositor to place the game, which it
    // did, and settled before it reported ready.
    let log = game.log();
    let (waited, settled, ready) = (
        log.find("waiting for the compositor to place the game"),
        log.find(SETTLED),
        log.find("ready socket"),
    );
    ensure!(
        waited.is_some() && waited < settled && settled < ready,
        "{log}"
    );

    session.capture_until(has_scanlines)?;
    // Long enough for hundreds of frames of play.
    thread::sleep(Duration::from_secs(2));
    for picture in ["soft", "original", "sharp", "original"] {
        client.set_picture(picture)?;
        if picture == "original" {
            session.capture_until(has_scanlines)?;
        } else {
            // The check of the other tests sees a picture without the screen.
            session.capture_until(shows_a_plain_picture)?;
        }
    }
    // Changing between pictures changes none of what the screen depends on.
    ensure!(
        settled_states(&game)? == first,
        "{:?}",
        settled_states(&game)?
    );
    // A bigger picture on the same output is settled again.
    client.set_fill_screen(true)?;
    session.capture_until(has_scanlines)?;
    let filled = settled_states(&game)?;
    ensure!(
        filled.len() == 2
            && filled[0] == first[0]
            && filled[1].screen == first[0].screen
            && filled[1].built_in_panel
            && filled[1].subpixel == first[0].subpixel,
        "{filled:?}"
    );
    Ok(())
}

#[test]
fn a_television_stays_as_it_is_when_the_game_doubles_its_pixels() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(NES, test_core::DOUBLED_CONTENT, &["--picture", "original"])?;
    game.connect()?;
    let before = session.capture_until(has_scanlines)?;
    let first = settled_states(&game)?;
    let doubled = session.capture_until(|frame| {
        let [red, green, blue, ..] = frame.pixel(900, brightest_row(frame));
        blue > red && blue > green
    })?;
    ensure!(
        !dark_rows(&before).is_empty() && dark_rows(&doubled) == dark_rows(&before),
        "dark rows start at {:?}, then at {:?}",
        dark_rows(&before),
        dark_rows(&doubled)
    );
    ensure!(
        first.len() == 1 && settled_states(&game)? == first,
        "{:?}",
        settled_states(&game)?
    );
    Ok(())
}

// Display switching: the game follows the primary output the shell chooses,
// from the built-in panel to an external display and back, and is settled
// again on each, without being paused.
/// The 240x160 picture on the external output: 6x, centred.
const EXTERNAL_LEFT: u32 = 240;
const EXTERNAL_SCALE: u32 = 6;

/// Whether the external output shows the game's red quadrant, drawn with
/// whatever screen: the exact colours are those of "Sharp" only.
fn external_shows_the_game(frame: &Frame) -> bool {
    let (x, y) = (EXTERNAL_LEFT + EXTERNAL_SCALE * 60, EXTERNAL_SCALE * 40);
    let reds: Vec<f32> = (y..y + 2 * EXTERNAL_SCALE)
        .map(|y| f32::from(frame.pixel(x, y)[0]))
        .collect();
    reds.iter().sum::<f32>() / reds.len() as f32 > 60.0
}

/// Waits until `output` shows the game and then a different picture of it:
/// the game runs.
fn runs_on(
    session: &Session,
    output: &str,
    shows_the_game: impl Fn(&Frame) -> bool,
) -> anyhow::Result<()> {
    let before = session.capture_output_until(output, &shows_the_game)?;
    session.capture_output_until(output, |frame| shows_the_game(frame) && *frame != before)?;
    Ok(())
}

/// Waits until the game has settled `count` times, and returns what it
/// settled.
fn wait_settled(game: &harness::Game, count: usize) -> anyhow::Result<Vec<Settled>> {
    wait_until(
        || settled_states(game).is_ok_and(|states| states.len() >= count),
        "the game to settle on the display",
    )
    .with_context(|| format!("log:\n{}", game.log()))?;
    settled_states(game)
}

/// Waits for exactly one more settlement than `before`, on a built-in panel
/// or not, and checks that no other follows.
fn wait_one_more_settled(
    game: &harness::Game,
    before: usize,
    built_in_panel: bool,
) -> anyhow::Result<Vec<Settled>> {
    wait_settled(game, before + 1)?;
    thread::sleep(Duration::from_millis(500));
    let states = settled_states(game)?;
    ensure!(
        states.len() == before + 1
            && states
                .last()
                .is_some_and(|last| last.built_in_panel == built_in_panel),
        "{states:?}; log:\n{}",
        game.log()
    );
    Ok(states)
}

#[test]
fn a_running_game_follows_the_display_it_is_moved_to_and_settles_again() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(NES, test_core::CONTENT, &["--picture", "original"])?;
    let client = game.connect()?;
    let first = wait_one_more_settled(&game, 0, true)?;

    session.connect_external()?;
    game.move_to(EXTERNAL)?;
    let moved = wait_one_more_settled(&game, 1, false)?;
    ensure!(moved[0] == first[0], "{moved:?}");
    runs_on(&session, EXTERNAL, external_shows_the_game)?;
    ensure!(client.state()? == "running");

    // Back on the built-in panel, which the game knows.
    game.move_to(harness::OUTPUT)?;
    let back = wait_one_more_settled(&game, 2, true)?;
    ensure!(back[2] == first[0], "{back:?}");
    runs_on(&session, harness::OUTPUT, has_scanlines)?;
    ensure!(client.state()? == "running");
    Ok(())
}

#[test]
fn a_game_whose_display_is_unplugged_keeps_running_and_settles_on_the_next() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(NES, test_core::CONTENT, &["--picture", "original"])?;
    let client = game.connect()?;
    let first = wait_one_more_settled(&game, 0, true)?;
    session.connect_external()?;
    game.move_to(EXTERNAL)?;
    wait_one_more_settled(&game, 1, false)?;

    session.control(&format!("disconnect {EXTERNAL}"))?;
    // The compositor places the game on the output that is left; its global
    // goes after a grace period, which the game host handles.
    wait_until(
        || game.log().contains("an output disappeared"),
        "the output's global to be removed",
    )?;
    let settled = wait_one_more_settled(&game, 2, true)?;
    ensure!(settled[2] == first[0], "{settled:?}");
    ensure!(client.state()? == "running", "log:\n{}", game.log());
    runs_on(&session, harness::OUTPUT, has_scanlines)?;
    ensure!(
        !game.log().contains("panicked"),
        "{settled:?}; log:\n{}",
        game.log()
    );
    Ok(())
}

#[test]
fn a_picture_written_while_paused_is_in_the_next_committed_frame() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(NES, test_core::CONTENT, &["--picture", "sharp"])?;
    let client = game.connect()?;
    session.capture_until(shows_the_game)?;
    ensure!(
        settled_states(&game)?.is_empty(),
        "settled without being asked to"
    );

    client.pause()?;
    let frozen = settled_frame_count(&session)?;
    client.set_picture("original")?;
    ensure!(client.state()? == "paused" && client.picture()? == "original");
    session.capture_until(has_scanlines)?;
    ensure!(
        settled_states(&game)?.len() == 1,
        "{:?}",
        settled_states(&game)?
    );

    client.set_picture("sharp")?;
    let sharp = session.capture_until(shows_the_game)?;
    ensure!(!has_scanlines(&sharp));
    ensure!(frame_count(&sharp) == frozen, "the game ran while paused");
    client.set_picture("original")?;
    session.capture_until(has_scanlines)?;
    ensure!(
        settled_states(&game)?.len() == 1,
        "{:?}",
        settled_states(&game)?
    );
    Ok(())
}

#[test]
fn the_original_screen_fills_around_the_picture_and_the_screen() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = session.launch_as(
        NES,
        test_core::CONTENT,
        &["--picture", "original", "--surround", "blurred"],
    )?;
    let client = game.connect()?;
    let frame = session.capture_until(shows_the_blurred_fill)?;
    ensure!(has_scanlines(&frame), "the picture has no scanlines");
    ensure!(frame.pixel(LEFT - 1, 400) != BLACK);

    client.set_fill_screen(true)?;
    let stretched = session.capture_until(|f| {
        f.pixel(5, 400) != BLACK && f.pixel(1275, 400) != BLACK && f.pixel(5, 20)[0] > 100
    })?;
    ensure!(
        stretched.pixel(1275, 20)[1] > 100 && stretched.pixel(5, 700)[2] > 100,
        "the picture does not reach the edges"
    );
    Ok(())
}
