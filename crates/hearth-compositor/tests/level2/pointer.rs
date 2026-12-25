//! The pointer of a program that the shell opened with one: when the seat has
//! it, what it is on, and how it looks.

use std::thread;
use std::time::Duration;

use anyhow::ensure;
use wayland_client::Proxy;
use wayland_client::protocol::wl_seat::Capability;
use wayland_client::protocol::wl_surface::WlSurface;

use crate::client::{Client, PointerEvent, Role, ShellEvent, Window, WindowSpec};
use crate::expected::opaque;
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, GAME_B, Game, HOME, check_boxes, connect_game, connect_with_pointer, foreground_game,
    return_home, show_home, show_overlay, start_shell,
};

const OUTPUT: &str = "HDMI-A-1";
const CURSOR: [u8; 3] = [250, 250, 20];
const LEFT: u32 = 272;
const RIGHT: u32 = 273;

const WITHOUT_POINTER: Capability = Capability::Keyboard;

fn with_pointer() -> Capability {
    Capability::Keyboard | Capability::Pointer
}

/// A program with a pointer in front of home, on one 1920x1080 output, whose
/// window of 960x540 is drawn twice as large.
fn start() -> anyhow::Result<(Compositor, Client, Game, Window)> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut program = connect_with_pointer(&mut shell, "program")?;
    let window = program
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(960, 540))?;
    foreground_game(&mut shell, "program")?;
    program.client.bind_pointer()?;
    Ok((compositor, shell, program, window))
}

fn mouse(compositor: &Compositor, action: &str) -> anyhow::Result<()> {
    compositor.control_ok(&format!("mouse {action}"))
}

fn enter(surface: &WlSurface, (x, y): (f64, f64)) -> PointerEvent {
    PointerEvent::Enter {
        surface: surface.id(),
        x,
        y,
    }
}

fn motion((x, y): (f64, f64)) -> PointerEvent {
    PointerEvent::Motion { x, y }
}

fn button(code: u32, pressed: bool) -> PointerEvent {
    PointerEvent::Button { code, pressed }
}

/// Checks the `wl_pointer` events `client` received since the last check,
/// frames left out.
#[track_caller]
fn ensure_events(client: &mut Client, expected: &[PointerEvent]) -> anyhow::Result<()> {
    let caller = std::panic::Location::caller();
    let mut events = client.take_pointer_events()?;
    ensure!(
        events.is_empty() || events.ends_with(&[PointerEvent::Frame]),
        "{caller}: the last events have no frame: {events:?}"
    );
    events.retain(|event| *event != PointerEvent::Frame);
    ensure!(
        events == expected,
        "{caller}: received {events:?}, expected {expected:?}"
    );
    Ok(())
}

#[test]
fn the_seat_has_a_pointer_only_while_the_program_that_has_one_is_in_front() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game")?;
    game.client.show(WindowSpec::opaque(GAME_B))?;
    let mut program = connect_with_pointer(&mut shell, "program")?;
    program.client.show(WindowSpec::opaque(GAME_A))?;

    ensure!(shell.seat_capabilities()? == WITHOUT_POINTER, "at home");
    foreground_game(&mut shell, "game")?;
    ensure!(shell.seat_capabilities()? == WITHOUT_POINTER, "in a game");
    foreground_game(&mut shell, "program")?;
    ensure!(shell.seat_capabilities()? == with_pointer(), "no pointer");

    for role in [Role::Overlay, Role::Keyboard] {
        let cover = shell.show(WindowSpec::opaque(HOME).role(role))?;
        ensure!(
            shell.seat_capabilities()? == WITHOUT_POINTER,
            "under {role:?}"
        );
        shell.unmap(&cover)?;
        ensure!(
            shell.seat_capabilities()? == with_pointer(),
            "not back after {role:?}"
        );
    }
    let _notice = shell.show(WindowSpec::opaque(HOME).role(Role::Notice))?;
    ensure!(shell.seat_capabilities()? == with_pointer(), "a notice");

    return_home(&mut shell, "program")?;
    ensure!(
        shell.seat_capabilities()? == WITHOUT_POINTER,
        "back at home"
    );
    Ok(())
}

#[test]
fn the_pointer_starts_in_the_middle_and_stays_on_the_output() -> anyhow::Result<()> {
    let (compositor, _shell, mut program, window) = start()?;
    let client = &mut program.client;
    ensure_events(client, &[enter(&window.surface, (480.0, 270.0))])?;
    mouse(&compositor, "move 100 -50")?;
    ensure_events(client, &[motion((530.0, 245.0))])?;
    mouse(&compositor, "move -5000 5000")?;
    ensure_events(client, &[motion((0.0, 539.5))])?;
    mouse(&compositor, "move -1 1")?;
    ensure_events(client, &[])
}

#[test]
fn the_pointer_crosses_every_output_in_the_same_time() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:3840x2160")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut program = connect_with_pointer(&mut shell, "program")?;
    let window = program.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "program")?;
    program.client.bind_pointer()?;
    mouse(&compositor, "move 100 50")?;
    ensure_events(
        &mut program.client,
        &[
            enter(&window.surface, (1920.0, 1080.0)),
            motion((2120.0, 1180.0)),
        ],
    )
}

#[test]
fn a_drag_stays_with_the_window_it_began_on() -> anyhow::Result<()> {
    let (compositor, _shell, mut program, window) = start()?;
    let client = &mut program.client;
    ensure_events(client, &[enter(&window.surface, (480.0, 270.0))])?;
    // Drawn twice as large, from 760 to 1160 across and from 440 to 640 down.
    let dialog = client.show_dialog(&window, WindowSpec::opaque(HOME).windowed(200, 100))?;
    ensure_events(
        client,
        &[
            PointerEvent::Leave(window.surface.id()),
            enter(&dialog.surface, (100.0, 50.0)),
        ],
    )?;
    mouse(&compositor, &format!("{LEFT} down"))?;
    mouse(&compositor, "move 300 0")?;
    mouse(&compositor, &format!("{RIGHT} down"))?;
    mouse(&compositor, &format!("{LEFT} up"))?;
    ensure_events(
        client,
        &[
            button(LEFT, true),
            motion((250.0, 50.0)),
            button(RIGHT, true),
            button(LEFT, false),
        ],
    )?;
    mouse(&compositor, &format!("{RIGHT} up"))?;
    ensure_events(
        client,
        &[
            button(RIGHT, false),
            PointerEvent::Leave(dialog.surface.id()),
            enter(&window.surface, (630.0, 270.0)),
        ],
    )
}

#[test]
fn a_button_held_on_two_controllers_is_pressed_once() -> anyhow::Result<()> {
    let (compositor, _shell, mut program, window) = start()?;
    for action in ["down", "down", "up", "up", "up"] {
        mouse(&compositor, &format!("{LEFT} {action}"))?;
    }
    ensure_events(
        &mut program.client,
        &[
            enter(&window.surface, (480.0, 270.0)),
            button(LEFT, true),
            button(LEFT, false),
        ],
    )
}

#[test]
fn an_overlay_releases_the_buttons_and_the_pointer_comes_back_in_its_place() -> anyhow::Result<()> {
    let (compositor, mut shell, mut program, window) = start()?;
    mouse(&compositor, "move 200 0")?;
    mouse(&compositor, &format!("{LEFT} down"))?;
    let overlay = show_overlay(&mut shell)?;
    mouse(&compositor, "move 50 50")?;
    mouse(&compositor, &format!("{LEFT} up"))?;
    ensure_events(
        &mut program.client,
        &[
            enter(&window.surface, (480.0, 270.0)),
            motion((580.0, 270.0)),
            button(LEFT, true),
            button(LEFT, false),
            PointerEvent::Leave(window.surface.id()),
        ],
    )?;
    shell.unmap(&overlay)?;
    program.client.bind_pointer()?;
    ensure_events(
        &mut program.client,
        &[enter(&window.surface, (580.0, 270.0))],
    )
}

#[test]
fn a_program_without_a_window_gives_its_place_to_home_until_the_next() -> anyhow::Result<()> {
    let (_compositor, mut shell, mut program, first) = start()?;
    let gone = |event: &ShellEvent| *event == ShellEvent::GameGone("program".to_owned());
    let mapped = |event: &ShellEvent| *event == ShellEvent::GameMapped("program".to_owned());
    let spec = || WindowSpec::opaque(GAME_B).windowed(960, 540);

    // The next one opens at once.
    program.client.destroy_window(first)?;
    let second = program.client.show(spec())?;
    thread::sleep(Duration::from_millis(1500));
    shell.roundtrip()?;
    ensure!(
        !shell.state.shell_events.iter().any(gone),
        "it had a window"
    );

    program.client.unmap(&second)?;
    shell.wait_shell_event("the program to be gone", gone)?;
    shell.wait_shell_event_after("home", gone, |event| {
        *event == ShellEvent::Foreground(String::new())
    })?;
    program.client.show(spec())?;
    shell.wait_shell_event_after("its next window", gone, mapped)?;
    foreground_game(&mut shell, "program")
}

#[test]
fn the_program_draws_the_pointer_at_the_scale_of_its_window() -> anyhow::Result<()> {
    let (compositor, mut shell, mut program, _window) = start()?;
    let whole = (GAME_A, 0..1920, 0..1080);
    // It points at 960, 540.
    program.client.show_cursor((20, 30), (5, 10), CURSOR)?;
    let frame = compositor.capture_until(OUTPUT, |f| f.pixel(970, 550) == opaque(CURSOR))?;
    check_boxes(&frame, &[whole.clone(), (CURSOR, 950..990, 520..580)])?;

    mouse(&compositor, "move 100 100")?;
    let frame = compositor.capture_until(OUTPUT, |f| f.pixel(1070, 650) == opaque(CURSOR))?;
    check_boxes(&frame, &[whole.clone(), (CURSOR, 1050..1090, 620..680)])?;

    let keyboard =
        shell.show(WindowSpec::new(crate::client::Fill::Transparent).role(Role::Keyboard))?;
    let frame = compositor.capture_until(OUTPUT, |f| f.pixel(1070, 650) == opaque(GAME_A))?;
    check_boxes(&frame, std::slice::from_ref(&whole))?;
    shell.unmap(&keyboard)?;

    program.client.bind_pointer()?;
    program.client.show_cursor((20, 30), (5, 10), CURSOR)?;
    compositor.capture_until(OUTPUT, |f| f.pixel(1070, 650) == opaque(CURSOR))?;
    program.client.hide_cursor()?;
    let frame = compositor.capture_until(OUTPUT, |f| f.pixel(1070, 650) == opaque(GAME_A))?;
    check_boxes(&frame, &[whole])
}
