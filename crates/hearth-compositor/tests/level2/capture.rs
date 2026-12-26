//! Pictures of the open game for other programs (`hearth-capture-v1`), taken
//! with their client library and, for what it does not do, by hand.

use std::time::Duration;

use anyhow::{Context, bail, ensure};
use hearth_capture::picture::{Content, Error, Memory, Picture, Pictures, Size, still};
use rustix::time::{ClockId, clock_gettime};
use wayland_client::Proxy;
use wayland_client::backend::protocol::ProtocolError;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_shm::Format;
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{
        Error as FrameError, ExtImageCopyCaptureFrameV1 as FrameV1, FailureReason,
    },
    ext_image_copy_capture_manager_v1::{
        Error as ManagerError, ExtImageCopyCaptureManagerV1 as ManagerV1, Options,
    },
    ext_image_copy_capture_session_v1::{
        Error as SessionError, ExtImageCopyCaptureSessionV1 as SessionV1,
    },
};

use crate::capture_client::{CaptureClient, Outcome};
use crate::client::{Client, Fill, Role, Window, WindowSpec};
use crate::expected::{self, opaque};
use crate::harness::{CAPTURE_SOCKET_NAME, Compositor, Frame, TIMEOUT};
use crate::protocols::hearth_capture::hearth_capture_v1;
use crate::scenario::{
    BLEND_TOLERANCE, GAME_A, GAME_B, Game, HOME, OVERLAY_DIM, capture_centre, check_boxes,
    connect_game, foreground_game, return_home, show_home, show_overlay, start_shell,
};

const OUTPUT: &str = "HDMI-A-1";
const OTHER: &str = "DP-1";
const NOTICE: [u8; 3] = [230, 200, 20];

/// How long a picture that must not come is waited for: many refreshes.
const SILENCE: Duration = Duration::from_millis(300);

/// A compositor with home on its outputs.
fn start(outputs: &[&str]) -> anyhow::Result<(Compositor, Client)> {
    let compositor = Compositor::start(outputs)?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    Ok((compositor, shell))
}

/// The same with a game in the foreground, that fills the output with
/// `GAME_A`.
fn start_game(outputs: &[&str]) -> anyhow::Result<(Compositor, Client, Game, Window)> {
    let (compositor, mut shell) = start(outputs)?;
    let mut game = connect_game(&mut shell, "game")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game")?;
    Ok((compositor, shell, game, window))
}

fn open(compositor: &Compositor, size: Option<(u32, u32)>) -> Result<Pictures, Error> {
    let socket = compositor.runtime_dir().join(CAPTURE_SOCKET_NAME);
    let size = size.map(|(width, height)| Size { width, height });
    Pictures::open(&socket, size, Memory::Gpu)
}

/// The next picture, and what it shows.
fn next(pictures: &mut Pictures) -> anyhow::Result<(Picture, Frame)> {
    let picture = pictures.wait(Some(TIMEOUT))?.context("no picture came")?;
    let Content::Memory { bytes, stride } = picture.content() else {
        bail!("the headless compositor has no GPU");
    };
    let Size { width, height } = picture.size();
    ensure!(stride == width as usize * 4 && bytes.len() == stride * height as usize);
    let pixels = bytes.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]);
    let frame = Frame::new(width, height, pixels.collect());
    Ok((picture, frame))
}

fn next_frame(pictures: &mut Pictures) -> anyhow::Result<Frame> {
    Ok(next(pictures)?.1)
}

/// Checks that the next picture is all of the colour `rgb`.
fn ensure_next_is(pictures: &mut Pictures, rgb: [u8; 3]) -> anyhow::Result<()> {
    next_frame(pictures)?.check(|_, _| opaque(rgb))
}

/// Checks that a picture asked for does not come.
fn ensure_silent(pictures: &mut Pictures) -> anyhow::Result<()> {
    let picture = pictures.wait(Some(SILENCE))?;
    ensure!(picture.is_none(), "a picture came that shows nothing new");
    Ok(())
}

#[test]
fn a_picture_is_the_game_without_what_the_console_draws() -> anyhow::Result<()> {
    let (compositor, mut shell, mut game, window) = start_game(&["HDMI-A-1:1280x720"])?;
    let mut pictures = open(&compositor, None)?;
    ensure_next_is(&mut pictures, GAME_A)?;

    // None of these is something new of the game.
    show_overlay(&mut shell)?;
    shell.show(WindowSpec::opaque(NOTICE).role(Role::Notice))?;
    shell.set_output_level(OUTPUT, 0.5, 0)?;
    ensure_silent(&mut pictures)?;

    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    ensure_next_is(&mut pictures, GAME_B)
}

#[test]
fn the_overlay_of_the_console_stays_while_the_game_is_captured() -> anyhow::Result<()> {
    let (compositor, mut shell, mut game, window) = start_game(&["HDMI-A-1:1280x720"])?;
    show_overlay(&mut shell)?;
    let dimmed = expected::dimmed(GAME_A, OVERLAY_DIM);
    capture_centre(&compositor, OUTPUT, dimmed, BLEND_TOLERANCE)?;

    let mut pictures = open(&compositor, Some((640, 360)))?;
    ensure_next_is(&mut pictures, GAME_A)?;
    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    ensure_next_is(&mut pictures, GAME_B)?;
    compositor
        .capture(OUTPUT)?
        .check(|_, _| expected::dimmed(GAME_B, OVERLAY_DIM))
}

#[test]
fn a_cross_fade_is_not_in_a_picture() -> anyhow::Result<()> {
    let (compositor, mut shell) = start(&["HDMI-A-1:640x360"])?;
    let mut game = connect_game(&mut shell, "game")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    let mut pictures = open(&compositor, None)?;
    ensure_next_is(&mut pictures, GAME_A)?;
    shell.shell()?.show_game("game".to_owned());
    shell.roundtrip()?;
    for turn in 0..10 {
        let colour = if turn % 2 == 0 { GAME_B } else { GAME_A };
        game.client.draw(&window, Fill::Opaque(colour))?;
        ensure_next_is(&mut pictures, colour)?;
    }
    Ok(())
}

/// A game of two screens, drawn at the sizes the compositor gave them.
fn show_dual_screen_game(shell: &mut Client) -> anyhow::Result<(Game, Window, Window)> {
    let mut game = connect_game(shell, "ds")?;
    game.client.bind_game()?;
    let first = game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let second = game.client.show(WindowSpec::opaque(GAME_B).screen(1))?;
    foreground_game(shell, "ds")?;
    Ok((game, first, second))
}

#[test]
fn the_screens_of_two_outputs_are_side_by_side_in_one_picture() -> anyhow::Result<()> {
    let (compositor, mut shell) = start(&["HDMI-A-1:1280x720", "DP-1:800x600"])?;
    let (mut game, _first, second) = show_dual_screen_game(&mut shell)?;
    ensure!(game.client.toplevel(&second).size == (800, 600));
    let mut pictures = open(&compositor, None)?;
    let boxes = |second| [(GAME_A, 0..640, 180..540), (second, 640..1280, 120..600)];
    check_boxes(&next_frame(&mut pictures)?, &boxes(GAME_B))?;

    // Only the other output draws this one.
    game.client.draw(&second, Fill::Opaque(NOTICE))?;
    check_boxes(&next_frame(&mut pictures)?, &boxes(NOTICE))
}

#[test]
fn the_screens_of_one_output_are_side_by_side_in_a_picture() -> anyhow::Result<()> {
    let (compositor, mut shell) = start(&["HDMI-A-1:1280x720"])?;
    let (mut game, first, second) = show_dual_screen_game(&mut shell)?;
    for (window, colour) in [(&first, GAME_A), (&second, GAME_B)] {
        game.client
            .wait_toplevel(window, "half of the output", |t| t.size == (640, 720))?;
        game.client.draw(window, Fill::Opaque(colour))?;
    }
    capture_centre(&compositor, OUTPUT, opaque(GAME_B), 0)?;
    let halves = |x, middle| opaque(if x < middle { GAME_A } else { GAME_B });
    next_frame(&mut open(&compositor, None)?)?.check(|x, _| halves(x, 640))?;
    next_frame(&mut open(&compositor, Some((320, 180)))?)?.check(|x, _| halves(x, 160))
}

#[test]
fn a_picture_of_another_shape_shows_the_game_whole_on_black() -> anyhow::Result<()> {
    let (compositor, _shell, _game, _window) = start_game(&["HDMI-A-1:1280x720"])?;
    let mut wide = open(&compositor, Some((1000, 360)))?;
    check_boxes(&next_frame(&mut wide)?, &[(GAME_A, 180..820, 0..360)])?;
    let mut high = open(&compositor, Some((640, 1000)))?;
    check_boxes(&next_frame(&mut high)?, &[(GAME_A, 0..640, 320..680)])
}

#[test]
fn dialogs_and_popups_are_in_the_picture() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:1280x720"])?;
    let mut pictures = open(&compositor, None)?;
    let mut half = open(&compositor, Some((640, 360)))?;
    ensure_next_is(&mut pictures, GAME_A)?;
    ensure_next_is(&mut half, GAME_A)?;

    let dialog = WindowSpec::opaque(GAME_B).windowed(400, 200);
    let dialog = game.client.show_dialog(&window, dialog)?;
    let boxes = [(GAME_A, 0..1280, 0..720), (GAME_B, 440..840, 260..460)];
    check_boxes(&next_frame(&mut pictures)?, &boxes)?;
    let halved = [(GAME_A, 0..640, 0..360), (GAME_B, 220..420, 130..230)];
    check_boxes(&next_frame(&mut half)?, &halved)?;

    game.client.destroy_window(dialog)?;
    ensure_next_is(&mut pictures, GAME_A)?;

    game.client
        .show_popup(&window, (100, 50, 200, 100), GAME_B)?;
    let boxes = [(GAME_A, 0..1280, 0..720), (GAME_B, 100..300, 50..150)];
    check_boxes(&next_frame(&mut pictures)?, &boxes)
}

#[test]
fn a_picture_is_upright_whatever_the_orientation_of_the_panel() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:800x1280:right-side-up"])?;
    game.client
        .show_popup(&window, (100, 50, 200, 100), GAME_B)?;
    let mut pictures = open(&compositor, None)?;
    let frame = next_frame(&mut pictures)?;
    ensure!((frame.width, frame.height) == (1280, 800));
    let boxes = [(GAME_A, 0..1280, 0..800), (GAME_B, 100..300, 50..150)];
    check_boxes(&frame, &boxes)
}

#[test]
fn a_hidden_game_gives_its_last_picture_and_no_other() -> anyhow::Result<()> {
    let (compositor, mut shell, mut game, window) = start_game(&["HDMI-A-1:640x360"])?;
    let mut before = open(&compositor, None)?;
    ensure_next_is(&mut before, GAME_A)?;
    return_home(&mut shell, "game")?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;

    let mut during = open(&compositor, None)?;
    ensure_next_is(&mut during, GAME_A)?;
    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    ensure_silent(&mut before)?;
    ensure_silent(&mut during)?;

    // The captures still wait when it is back.
    shell.shell()?.show_game("game".to_owned());
    shell.roundtrip()?;
    ensure_next_is(&mut before, GAME_B)?;
    ensure_next_is(&mut during, GAME_B)
}

#[test]
fn a_game_that_stands_still_gives_one_picture_to_each_session() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:640x360"])?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;
    for _ in 0..2 {
        let mut pictures = open(&compositor, None)?;
        ensure_next_is(&mut pictures, GAME_A)?;
        ensure_silent(&mut pictures)?;
    }
    let mut pictures = open(&compositor, None)?;
    ensure_next_is(&mut pictures, GAME_A)?;
    ensure_silent(&mut pictures)?;
    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    ensure_next_is(&mut pictures, GAME_B)?;
    ensure_silent(&mut pictures)
}

#[test]
fn a_still_picture_is_whole_and_without_loss() -> anyhow::Result<()> {
    let (compositor, _shell, _game, _window) = start_game(&["HDMI-A-1:1280x720"])?;
    let socket = compositor.runtime_dir().join(CAPTURE_SOCKET_NAME);
    let still = still(&socket, None, TIMEOUT)?.context("no picture came")?;
    let Size { width, height } = still.size;
    ensure!((width, height) == (1280, 720));
    Frame::new(width, height, still.rgba).check(|_, _| opaque(GAME_A))
}

#[test]
fn sessions_of_different_rates_each_get_the_newest_picture() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:640x360"])?;
    let mut fast = open(&compositor, None)?;
    let mut slow = open(&compositor, Some((320, 180)))?;
    ensure_next_is(&mut fast, GAME_A)?;
    ensure_next_is(&mut slow, GAME_A)?;
    let mut last = Duration::ZERO;
    for turn in 1..=30u8 {
        let colour = [turn * 8, 255 - turn * 8, turn];
        game.client.draw(&window, Fill::Opaque(colour))?;
        let (picture, frame) = next(&mut fast)?;
        frame.check(|_, _| opaque(colour))?;
        ensure!(picture.time() > last, "two pictures at one refresh");
        last = picture.time();
        if turn % 5 == 0 {
            ensure_next_is(&mut slow, colour)?;
        }
    }
    ensure_silent(&mut slow)
}

#[test]
fn pictures_that_are_held_are_not_drawn_over() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:640x360"])?;
    let mut pictures = open(&compositor, None)?;
    let mut held = Vec::new();
    for turn in 0..8u8 {
        let colour = [turn * 30, 10, 10];
        game.client.draw(&window, Fill::Opaque(colour))?;
        held.push((next(&mut pictures)?.0, colour));
    }
    ensure!(matches!(pictures.ask(), Err(Error::BuffersInUse)));
    for (picture, [red, ..]) in &held {
        let Content::Memory { bytes, .. } = picture.content() else {
            bail!("the headless compositor has no GPU");
        };
        ensure!(bytes.chunks_exact(4).all(|pixel| pixel[2] == *red));
    }
    held.pop();
    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    ensure_next_is(&mut pictures, GAME_B)
}

#[test]
fn the_time_of_a_picture_is_when_the_output_shows_it() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:640x360"])?;
    let mut pictures = open(&compositor, None)?;
    next(&mut pictures)?;
    let before = Duration::try_from(clock_gettime(ClockId::Monotonic))?;
    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    let (picture, _) = next(&mut pictures)?;
    let after = Duration::try_from(clock_gettime(ClockId::Monotonic))?;
    // It is told before the refresh, by one at most.
    let latest = after + Duration::from_millis(17);
    ensure!(
        (before..=latest).contains(&picture.time()),
        "{:?} is not from {before:?} to {latest:?}",
        picture.time()
    );
    Ok(())
}

#[test]
fn a_closed_game_ends_its_session_and_the_next_one_needs_another() -> anyhow::Result<()> {
    let (compositor, mut shell, game, _window) = start_game(&["HDMI-A-1:640x360"])?;
    let mut pictures = open(&compositor, None)?;
    ensure_next_is(&mut pictures, GAME_A)?;
    pictures.ask()?;
    let mut idle = open(&compositor, None)?;
    drop(game);
    ensure!(matches!(pictures.wait(Some(TIMEOUT)), Err(Error::GameGone)));

    let mut game = connect_game(&mut shell, "next")?;
    game.client.show(WindowSpec::opaque(GAME_B))?;
    ensure!(matches!(idle.wait(Some(TIMEOUT)), Err(Error::GameGone)));
    ensure_next_is(&mut open(&compositor, None)?, GAME_B)
}

#[test]
fn without_a_game_there_is_no_picture() -> anyhow::Result<()> {
    let (compositor, _shell) = start(&["HDMI-A-1:640x360"])?;
    ensure!(matches!(open(&compositor, None), Err(Error::GameGone)));
    compositor.check_alive()
}

#[test]
fn a_session_without_a_size_follows_the_primary_output() -> anyhow::Result<()> {
    let (compositor, mut shell, mut game, window) =
        start_game(&["HDMI-A-1:1280x720", "DP-1:800x600"])?;
    let mut shown = open(&compositor, None)?;
    let mut fixed = open(&compositor, Some((320, 180)))?;
    ensure_next_is(&mut shown, GAME_A)?;
    ensure_next_is(&mut fixed, GAME_A)?;
    // A capture under way has a buffer of the old size.
    shown.ask()?;
    shell.make_primary(OTHER)?;
    game.client
        .wait_toplevel(&window, "the size of the new primary output", |t| {
            t.size == (800, 600)
        })?;
    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    // The game may be in a picture first as it drew itself for the old one.
    loop {
        let frame = next_frame(&mut shown)?;
        ensure!((frame.width, frame.height) == (800, 600));
        if frame.centre_pixel() == Some(opaque(GAME_B)) {
            frame.check(|_, _| opaque(GAME_B))?;
            break;
        }
    }
    let frame = next_frame(&mut fixed)?;
    ensure!((frame.width, frame.height) == (320, 180));
    Ok(())
}

#[test]
fn a_buffer_that_does_not_fit_fails_and_a_right_one_then_works() -> anyhow::Result<()> {
    let (compositor, _shell, _game, _window) = start_game(&["HDMI-A-1:640x360"])?;
    let mut client = CaptureClient::connect(compositor.runtime_dir())?;
    let session = client.open((0, 0))?;
    ensure!(client.events.sizes == [(640, 360)]);
    let wrong = Outcome::Failed(FailureReason::BufferConstraints);
    for (size, format) in [
        ((320, 180), Format::Xrgb8888),
        ((640, 361), Format::Xrgb8888),
        ((640, 360), Format::Argb8888),
    ] {
        let buffer = client.buffer(size, format)?;
        let outcome = client.capture(&session, &buffer)?;
        ensure!(outcome == wrong, "{size:?} {format:?}: {outcome:?}");
    }
    let buffer = client.buffer((640, 360), Format::Xrgb8888)?;
    let outcome = client.capture(&session, &buffer)?;
    ensure!(
        matches!(&outcome, Outcome::Ready { damage, .. } if *damage == [(0, 0, 640, 360)]),
        "{outcome:?}"
    );
    compositor.check_alive()
}

#[test]
fn a_picture_says_what_is_new_in_it() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:1280x720"])?;
    let mut client = CaptureClient::connect(compositor.runtime_dir())?;
    let session = client.open((640, 360))?;
    let buffer = client.buffer((640, 360), Format::Xrgb8888)?;
    let popup = game
        .client
        .show_popup(&window, (100, 50, 200, 100), GAME_B)?;
    client.capture(&session, &buffer)?;
    game.client.move_popup(&popup, (800, 400, 200, 100))?;
    let Outcome::Ready { mut damage, .. } = client.capture(&session, &buffer)? else {
        bail!("the capture failed");
    };
    damage.sort_unstable();
    ensure!(
        damage == [(50, 25, 100, 50), (400, 200, 100, 50)],
        "{damage:?}"
    );
    Ok(())
}

/// The capture socket has its globals and no other, and no other socket has
/// them.
#[test]
fn only_the_capture_socket_gives_pictures() -> anyhow::Result<()> {
    let (compositor, shell, game, _window) = start_game(&["HDMI-A-1:640x360"])?;
    let client = CaptureClient::connect(compositor.runtime_dir())?;
    let interfaces = client.interfaces();
    ensure!(
        interfaces
            == [
                "ext_image_copy_capture_manager_v1",
                "hearth_capture_v1",
                "wl_shm"
            ],
        "{interfaces:?}"
    );
    for client in [&shell, &game.client] {
        ensure!(client.count("wl_shm") == 1);
        for interface in ["ext_image_copy_capture_manager_v1", "hearth_capture_v1"] {
            ensure!(client.count(interface) == 0, "{interface} is offered");
        }
    }
    Ok(())
}

#[test]
fn a_client_that_reads_nothing_holds_nobody_up() -> anyhow::Result<()> {
    let (compositor, _shell, mut game, window) = start_game(&["HDMI-A-1:640x360"])?;
    let deaf = CaptureClient::connect(compositor.runtime_dir())?;
    // Each time, a hundred bytes and more: some megabytes in all.
    let refused = (0..200).any(|_| {
        for _ in 0..100 {
            deaf.ask_globals();
        }
        deaf.flush().is_err()
    });
    ensure!(refused, "the compositor keeps all that is not read");

    let mut pictures = open(&compositor, None)?;
    ensure_next_is(&mut pictures, GAME_A)?;
    game.client.draw(&window, Fill::Opaque(GAME_B))?;
    ensure_next_is(&mut pictures, GAME_B)
}

/// Runs `misuse` on a session of an open game and returns the error that ends
/// the connection.
fn misuse(
    misuse: impl FnOnce(&mut CaptureClient) -> anyhow::Result<()>,
) -> anyhow::Result<ProtocolError> {
    let (compositor, _shell, _game, _window) = start_game(&["HDMI-A-1:640x360"])?;
    let mut client = CaptureClient::connect(compositor.runtime_dir())?;
    misuse(&mut client)?;
    let error = client.expect_protocol_error()?;
    ensure_next_is(&mut open(&compositor, None)?, GAME_A)?;
    Ok(error)
}

fn ensure_error<I: Proxy>(error: &ProtocolError, code: u32) -> anyhow::Result<()> {
    let interface = I::interface().name;
    ensure!(
        error.object_interface == interface && error.code == code,
        "expected error {code} on {interface}, got {error:?}"
    );
    Ok(())
}

#[test]
fn a_size_that_no_picture_has_is_refused() -> anyhow::Result<()> {
    for size in [(0, 360), (640, 0), (8193, 360), (640, u32::MAX)] {
        let error = misuse(|client| {
            client.source(size);
            Ok(())
        })?;
        let code = hearth_capture_v1::Error::InvalidSize as u32;
        ensure_error::<hearth_capture_v1::HearthCaptureV1>(&error, code)?;
    }
    Ok(())
}

#[test]
fn unknown_options_are_refused() -> anyhow::Result<()> {
    let error = misuse(|client| {
        let options = Options::from_bits_retain(1 << 7);
        client.session_with(&client.source((0, 0)), options);
        Ok(())
    })?;
    ensure_error::<ManagerV1>(&error, ManagerError::InvalidOption as u32)
}

#[test]
fn a_session_has_one_frame_at_a_time() -> anyhow::Result<()> {
    let error = misuse(|client| {
        let session = client.open((0, 0))?;
        client.frame(&session);
        client.frame(&session);
        Ok(())
    })?;
    ensure_error::<SessionV1>(&error, SessionError::DuplicateFrame as u32)
}

#[test]
fn the_misuse_of_a_frame_is_refused() -> anyhow::Result<()> {
    type Misuse = fn(&FrameV1, &WlBuffer);
    let cases: [(Misuse, FrameError); 4] = [
        (|frame, _| frame.capture(), FrameError::NoBuffer),
        (
            |frame, buffer| {
                frame.attach_buffer(buffer);
                frame.damage_buffer(0, 0, 0, 10);
            },
            FrameError::InvalidBufferDamage,
        ),
        (
            |frame, buffer| {
                frame.attach_buffer(buffer);
                frame.capture();
                frame.capture();
            },
            FrameError::AlreadyCaptured,
        ),
        (
            |frame, buffer| {
                frame.attach_buffer(buffer);
                frame.capture();
                frame.attach_buffer(buffer);
            },
            FrameError::AlreadyCaptured,
        ),
    ];
    for (requests, code) in cases {
        let error = misuse(|client| {
            let session = client.open((0, 0))?;
            let buffer = client.buffer((640, 360), Format::Xrgb8888)?;
            requests(&client.frame(&session), &buffer);
            Ok(())
        })?;
        ensure_error::<FrameV1>(&error, code as u32)?;
    }
    Ok(())
}
