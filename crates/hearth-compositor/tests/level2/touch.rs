//! Touch screens: the seat's touch capability, where touches go, and when
//! they are cancelled, observed through `wl_touch`.

use anyhow::ensure;
use wayland_client::Proxy;
use wayland_client::protocol::wl_seat::Capability;
use wayland_client::protocol::wl_surface::WlSurface;

use crate::client::{Client, Role, ShellEvent, TouchEvent, WindowSpec};
use crate::expected::{Orientation, Rect};
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, GAME_B, HOME, connect_game, foreground_game, return_home, show_home, show_overlay,
    start_shell,
};

const OUTPUT: &str = "HDMI-A-1";
const PANEL: &str = "eDP-1";

/// One 1920x1080 output with a touch screen, and the shell listening to it.
fn start() -> anyhow::Result<(Compositor, Client)> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    compositor.control_ok(&format!("touchscreen {OUTPUT}"))?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_touch()?;
    Ok((compositor, shell))
}

fn touch(compositor: &Compositor, action: &str) -> anyhow::Result<()> {
    compositor.control_ok(&format!("touch {OUTPUT} {action}"))
}

fn down(surface: &WlSurface, id: i32, (x, y): (f64, f64)) -> TouchEvent {
    TouchEvent::Down {
        surface: surface.id(),
        id,
        x,
        y,
    }
}

fn motion(id: i32, (x, y): (f64, f64)) -> TouchEvent {
    TouchEvent::Motion { id, x, y }
}

fn up(id: i32) -> TouchEvent {
    TouchEvent::Up { id }
}

/// Checks the `wl_touch` events `client` received since the last check.
#[track_caller]
fn ensure_touches(client: &mut Client, expected: &[TouchEvent]) -> anyhow::Result<()> {
    let caller = std::panic::Location::caller();
    let events = client.take_touch_events()?;
    ensure!(
        events == expected,
        "{caller}: received {events:?}, expected {expected:?}"
    );
    Ok(())
}

#[test]
fn the_seat_has_touch_while_there_is_a_touch_screen() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{PANEL}:800x1280:left-side-up")])?;
    compositor.wait_first_frame(PANEL)?;
    let mut client = Client::connect(compositor.runtime_dir())?;
    let with_touch = Capability::Keyboard | Capability::Touch;
    ensure!(client.seat_capabilities()? == Capability::Keyboard);

    let steps = [
        (format!("touchscreen {PANEL}"), with_touch),
        (format!("connect {OUTPUT}:1920x1080"), with_touch),
        (format!("touchscreen {OUTPUT}"), with_touch),
        (format!("no-touchscreen {PANEL}"), with_touch),
        (format!("disconnect {OUTPUT}"), Capability::Keyboard),
        (format!("touchscreen {PANEL}"), with_touch),
        (format!("no-touchscreen {PANEL}"), Capability::Keyboard),
    ];
    for (command, expected) in steps {
        compositor.control_ok(&command)?;
        client.roundtrip()?;
        let capabilities = client.state.seat_capabilities;
        ensure!(
            capabilities == Some(expected),
            "the seat has {capabilities:?} after `{command}`"
        );
    }
    Ok(())
}

/// What the shell was told of the touch screen of the primary output, since
/// it bound.
fn primary_touch(shell: &mut Client) -> anyhow::Result<Vec<bool>> {
    shell.roundtrip()?;
    let events = shell.state.shell_events.iter();
    Ok(events
        .filter_map(|event| match event {
            ShellEvent::PrimaryTouch { present } => Some(*present),
            _ => None,
        })
        .collect())
}

#[test]
fn the_shell_is_told_whether_the_primary_output_has_a_touch_screen() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{PANEL}:800x1280:left-side-up")])?;
    compositor.wait_first_frame(PANEL)?;
    let mut shell = start_shell(&compositor)?;
    ensure!(primary_touch(&mut shell)? == [false]);
    compositor.control_ok(&format!("touchscreen {PANEL}"))?;
    ensure!(primary_touch(&mut shell)? == [false, true]);

    // The external display becomes the primary one.
    compositor.control_ok(&format!("connect {OUTPUT}:1920x1080"))?;
    ensure!(primary_touch(&mut shell)? == [false, true, false]);
    compositor.control_ok(&format!("disconnect {OUTPUT}"))?;
    ensure!(primary_touch(&mut shell)? == [false, true, false, true]);
    drop(shell);
    compositor.wait_log("shell gone")?;

    let mut shell = start_shell(&compositor)?;
    ensure!(primary_touch(&mut shell)? == [true], "on bind");
    compositor.control_ok(&format!("no-touchscreen {PANEL}"))?;
    ensure!(primary_touch(&mut shell)? == [true, false]);
    Ok(())
}

#[test]
fn touch_commands_that_no_touch_screen_can_carry_out_fail() -> anyhow::Result<()> {
    let (compositor, _shell) = start()?;
    touch(&compositor, "down 0 0.5 0.5")?;
    for command in [
        format!("touchscreen {OUTPUT}"),
        format!("touchscreen {PANEL}"),
        format!("no-touchscreen {PANEL}"),
        format!("touch {PANEL} down 1 0.5 0.5"),
        format!("touch {OUTPUT} down 0 0.5 0.5"),
        format!("touch {OUTPUT} motion 1 0.5 0.5"),
        format!("touch {OUTPUT} up 1"),
    ] {
        let reply = compositor.control(&command)?;
        ensure!(reply.starts_with("error "), "`{command}` replied `{reply}`");
    }
    Ok(())
}

#[test]
fn a_touch_lands_on_home_where_the_panel_shows_it() -> anyhow::Result<()> {
    let mode = (800, 1280);
    for orientation in Orientation::ALL {
        let spec = format!("{PANEL}:{}x{}:{}", mode.0, mode.1, orientation.spelling());
        let compositor = Compositor::start(&[&spec])?;
        compositor.wait_first_frame(PANEL)?;
        compositor.control_ok(&format!("touchscreen {PANEL}"))?;
        let mut shell = start_shell(&compositor)?;
        shell.bind_touch()?;
        let home = show_home(&mut shell)?;

        // The centres of two rectangles of home, as home and the panel see
        // them; the size of the panel makes them exact in binary.
        let point = |x: u32, y: u32| {
            let seen = Rect { x, y, w: 50, h: 50 };
            let on_panel = orientation.to_panel(seen, mode);
            let across = |start: u32, length: u32| f64::from(start + 25) / f64::from(length);
            let command = format!(
                "{} {}",
                across(on_panel.x, mode.0),
                across(on_panel.y, mode.1)
            );
            (command, (f64::from(x + 25), f64::from(y + 25)))
        };
        let (landing, landed) = point(175, 75);
        let (moving, moved) = point(575, 675);
        compositor.control_ok(&format!("touch {PANEL} down 0 {landing}"))?;
        compositor.control_ok(&format!("touch {PANEL} motion 0 {moving}"))?;
        compositor.control_ok(&format!("touch {PANEL} up 0"))?;
        ensure_touches(
            &mut shell,
            &[
                down(&home.surface, 0, landed),
                TouchEvent::Frame,
                motion(0, moved),
                TouchEvent::Frame,
                up(0),
                TouchEvent::Frame,
            ],
        )?;
    }
    Ok(())
}

#[test]
fn a_touch_stays_with_the_subsurface_it_landed_on() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    let home = show_home(&mut shell)?;
    let child = shell.add_subsurface(&home, (480, 270, 960, 540), GAME_A)?;
    touch(&compositor, "down 0 0.5 0.5")?;
    touch(&compositor, "motion 0 0 0")?;
    touch(&compositor, "up 0")?;
    touch(&compositor, "down 0 0.125 0.125")?;
    ensure_touches(
        &mut shell,
        &[
            down(&child.surface, 0, (480.0, 270.0)),
            TouchEvent::Frame,
            motion(0, (-480.0, -270.0)),
            TouchEvent::Frame,
            up(0),
            TouchEvent::Frame,
            down(&home.surface, 0, (240.0, 135.0)),
            TouchEvent::Frame,
        ],
    )
}

#[test]
fn touches_follow_the_foreground_and_the_overlay() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    let home = show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    // An untrusted client, never shown.
    let untrusted = shell.create_game_socket(Some("org.example"), Some("foreign"))?;
    let mut stranger = Client::connect_to(untrusted.path())?;
    stranger.bind_touch()?;
    stranger.show(WindowSpec::opaque(GAME_A))?;

    let centre = (960.0, 540.0);
    let tap = |surface| {
        [
            down(surface, 0, centre),
            TouchEvent::Frame,
            up(0),
            TouchEvent::Frame,
        ]
    };
    let tap_centre = || {
        touch(&compositor, "down 0 0.5 0.5")?;
        touch(&compositor, "up 0")
    };

    tap_centre()?;
    ensure_touches(&mut shell, &tap(&home.surface))?;
    ensure_touches(&mut game.client, &[])?;

    foreground_game(&mut shell, "game-a")?;
    let _notice = shell.show(WindowSpec::opaque(HOME).role(Role::Notice))?;
    tap_centre()?;
    ensure_touches(&mut shell, &[])?;
    ensure_touches(&mut game.client, &tap(&window.surface))?;

    let overlay = show_overlay(&mut shell)?;
    tap_centre()?;
    ensure_touches(&mut shell, &tap(&overlay.surface))?;
    ensure_touches(&mut game.client, &[])?;

    shell.unmap(&overlay)?;
    tap_centre()?;
    ensure_touches(&mut shell, &[])?;
    ensure_touches(&mut game.client, &tap(&window.surface))?;
    ensure_touches(&mut stranger, &[])
}

#[test]
fn a_dialog_takes_the_touches_on_its_picture() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    let window = game
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(960, 540))?;
    foreground_game(&mut shell, "game-a")?;

    // The window is drawn twice as large, and so is its dialog, from 760 to
    // 1160 across and from 440 to 640 down.
    touch(&compositor, "down 0 0.5 0.5")?;
    let dialog = game
        .client
        .show_dialog(&window, WindowSpec::opaque(HOME).windowed(200, 100))?;
    touch(&compositor, "up 0")?;
    touch(&compositor, "down 0 0.5 0.5")?;
    touch(&compositor, "down 1 0.25 0.5")?;
    ensure_touches(
        &mut game.client,
        &[
            down(&window.surface, 0, (480.0, 270.0)),
            TouchEvent::Frame,
            TouchEvent::Cancel,
            down(&dialog.surface, 0, (100.0, 50.0)),
            TouchEvent::Frame,
            down(&window.surface, 1, (240.0, 270.0)),
            TouchEvent::Frame,
        ],
    )
}

#[test]
fn a_popup_takes_the_touches_on_it() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    let window = game
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(960, 540))?;
    let dialog = game
        .client
        .show_dialog(&window, WindowSpec::opaque(HOME).windowed(200, 100))?;
    // Drawn twice as large, the dialog is from 760 to 1160 across and from
    // 440 to 640 down, and its list goes on to 740.
    let list = game.client.show_popup(&dialog, (0, 50, 200, 100), GAME_B)?;
    foreground_game(&mut shell, "game-a")?;

    let y = |pixel: f64| pixel / 1080.0;
    touch(&compositor, &format!("down 0 0.5 {}", y(500.0)))?;
    touch(&compositor, &format!("down 1 0.5 {}", y(600.0)))?;
    touch(&compositor, &format!("down 2 0.5 {}", y(700.0)))?;
    touch(&compositor, &format!("down 3 0.5 {}", y(800.0)))?;
    ensure_touches(
        &mut game.client,
        &[
            down(&dialog.surface, 0, (100.0, 30.0)),
            TouchEvent::Frame,
            down(&list.surface, 1, (100.0, 30.0)),
            TouchEvent::Frame,
            down(&list.surface, 2, (100.0, 80.0)),
            TouchEvent::Frame,
            down(&window.surface, 3, (480.0, 400.0)),
            TouchEvent::Frame,
        ],
    )?;

    // Finger 2 has nothing of the dialog under it any more, and a client's
    // touches are cancelled together.
    game.client.close_popup(list)?;
    ensure_touches(&mut game.client, &[TouchEvent::Cancel])?;
    for finger in 0..4 {
        touch(&compositor, &format!("up {finger}"))?;
    }
    touch(&compositor, &format!("down 0 0.5 {}", y(700.0)))?;
    ensure_touches(
        &mut game.client,
        &[down(&window.surface, 0, (480.0, 350.0)), TouchEvent::Frame],
    )
}

#[test]
fn an_overlay_cancels_the_touches_of_the_game_under_it() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;

    touch(&compositor, "down 0 0.5 0.5")?;
    let overlay = show_overlay(&mut shell)?;
    ensure_touches(
        &mut game.client,
        &[
            down(&window.surface, 0, (960.0, 540.0)),
            TouchEvent::Frame,
            TouchEvent::Cancel,
        ],
    )?;

    // The finger still down reaches nobody; another one reaches the overlay.
    touch(&compositor, "motion 0 0.25 0.25")?;
    touch(&compositor, "down 1 0.25 0.5")?;
    touch(&compositor, "motion 0 0.5 0.25")?;
    touch(&compositor, "up 0")?;
    touch(&compositor, "down 0 0.5 0.5")?;
    ensure_touches(&mut game.client, &[])?;
    ensure_touches(
        &mut shell,
        &[
            down(&overlay.surface, 1, (480.0, 540.0)),
            TouchEvent::Frame,
            down(&overlay.surface, 0, (960.0, 540.0)),
            TouchEvent::Frame,
        ],
    )?;

    // The overlay goes while it holds both fingers: the game gets neither.
    shell.unmap(&overlay)?;
    touch(&compositor, "motion 0 0.25 0.25")?;
    touch(&compositor, "up 0")?;
    touch(&compositor, "up 1")?;
    ensure_touches(&mut shell, &[TouchEvent::Cancel])?;
    ensure_touches(&mut game.client, &[])
}

#[test]
fn a_change_of_foreground_cancels_the_touches() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    let home = show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    let held = |surface| {
        [
            down(surface, 0, (960.0, 540.0)),
            TouchEvent::Frame,
            TouchEvent::Cancel,
        ]
    };

    touch(&compositor, "down 0 0.5 0.5")?;
    foreground_game(&mut shell, "game-a")?;
    touch(&compositor, "up 0")?;
    ensure_touches(&mut shell, &held(&home.surface))?;
    ensure_touches(&mut game.client, &[])?;

    touch(&compositor, "down 0 0.5 0.5")?;
    return_home(&mut shell, "game-a")?;
    touch(&compositor, "up 0")?;
    ensure_touches(&mut game.client, &held(&window.surface))?;
    ensure_touches(&mut shell, &[])
}

#[test]
fn each_finger_touches_what_is_under_it() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    game.client.bind_game()?;
    let left = game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let right = game.client.show(WindowSpec::opaque(HOME).screen(1))?;
    foreground_game(&mut shell, "game-a")?;
    // The first screen was drawn at the size of the whole output.
    game.client
        .wait_toplevel(&left, "half of the output", |t| t.size == (960, 1080))?;
    game.client
        .draw(&left, crate::client::Fill::Opaque(GAME_A))?;

    touch(&compositor, "down 0 0.25 0.5")?;
    touch(&compositor, "down 1 0.75 0.25")?;
    touch(&compositor, "motion 0 0.125 0.5")?;
    touch(&compositor, "motion 1 0.625 0.5")?;
    touch(&compositor, "up 0")?;
    touch(&compositor, "motion 1 0.75 0.5")?;
    touch(&compositor, "up 1")?;
    ensure_touches(
        &mut game.client,
        &[
            down(&left.surface, 0, (480.0, 540.0)),
            TouchEvent::Frame,
            down(&right.surface, 1, (480.0, 270.0)),
            TouchEvent::Frame,
            motion(0, (240.0, 540.0)),
            TouchEvent::Frame,
            motion(1, (240.0, 540.0)),
            TouchEvent::Frame,
            up(0),
            TouchEvent::Frame,
            motion(1, (480.0, 540.0)),
            TouchEvent::Frame,
            up(1),
            TouchEvent::Frame,
        ],
    )
}

#[test]
fn a_touch_follows_a_picture_scaled_to_its_place() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    let home = show_home(&mut shell)?;
    // Half the size of the output, away from the corner of its surface:
    // drawn at twice its size.
    shell.set_window_geometry(&home, (100, 60, 960, 540))?;
    touch(&compositor, "down 0 0.5 0.5")?;
    ensure_touches(
        &mut shell,
        &[
            down(&home.surface, 0, (100.0 + 480.0, 60.0 + 270.0)),
            TouchEvent::Frame,
        ],
    )
}

#[test]
fn a_touch_screen_that_goes_or_takes_a_touch_back_cancels_it() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    let home = show_home(&mut shell)?;
    let held = [
        down(&home.surface, 0, (960.0, 540.0)),
        TouchEvent::Frame,
        TouchEvent::Cancel,
    ];
    touch(&compositor, "down 0 0.5 0.5")?;
    touch(&compositor, "cancel")?;
    ensure_touches(&mut shell, &held)?;

    touch(&compositor, "down 0 0.5 0.5")?;
    compositor.control_ok(&format!("no-touchscreen {OUTPUT}"))?;
    ensure_touches(&mut shell, &held)?;

    compositor.control_ok(&format!("touchscreen {OUTPUT}"))?;
    shell.bind_touch()?;
    touch(&compositor, "down 0 0.5 0.5")?;
    ensure_touches(&mut shell, &held[..2])
}

#[test]
fn a_disabled_display_drops_its_touches() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[
        &format!("{PANEL}:800x1280:right-side-up"),
        &format!("{OUTPUT}:1920x1080"),
    ])?;
    compositor.wait_first_frame(PANEL)?;
    compositor.wait_first_frame(OUTPUT)?;
    compositor.control_ok(&format!("touchscreen {PANEL}"))?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_touch()?;
    shell.take_output_policy()?;
    show_home(&mut shell)?;
    let on_panel = shell.show(WindowSpec::opaque(HOME).role(Role::Home).on_output(PANEL))?;

    compositor.control_ok(&format!("touch {PANEL} down 0 0.5 0.5"))?;
    shell.configure_outputs(1, &[OUTPUT], OUTPUT)?;
    compositor.control_ok(&format!("touch {PANEL} motion 0 0.25 0.5"))?;
    compositor.control_ok(&format!("touch {PANEL} up 0"))?;
    compositor.control_ok(&format!("touch {PANEL} down 0 0.5 0.5"))?;
    ensure_touches(
        &mut shell,
        &[
            down(&on_panel.surface, 0, (640.0, 400.0)),
            TouchEvent::Frame,
            TouchEvent::Cancel,
        ],
    )
}

#[test]
fn an_overlay_takes_the_touches_of_every_output() -> anyhow::Result<()> {
    let compositor =
        Compositor::start(&[&format!("{OUTPUT}:1920x1080"), &format!("{PANEL}:1280x800")])?;
    compositor.wait_first_frame(OUTPUT)?;
    compositor.wait_first_frame(PANEL)?;
    compositor.control_ok(&format!("touchscreen {PANEL}"))?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_touch()?;
    shell.take_output_policy()?;
    shell.configure_outputs(1, &[OUTPUT, PANEL], OUTPUT)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    game.client.bind_game()?;
    game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let second = game.client.show(WindowSpec::opaque(HOME).screen(1))?;
    foreground_game(&mut shell, "game-a")?;

    let held = [
        down(&second.surface, 0, (640.0, 400.0)),
        TouchEvent::Frame,
        TouchEvent::Cancel,
    ];
    compositor.control_ok(&format!("touch {PANEL} down 0 0.5 0.5"))?;
    let overlay = show_overlay(&mut shell)?;
    compositor.control_ok(&format!("touch {PANEL} up 0"))?;
    compositor.control_ok(&format!("touch {PANEL} down 0 0.5 0.5"))?;
    ensure_touches(&mut game.client, &held)?;
    ensure_touches(&mut shell, &[])?;

    // The finger is still down when the overlay goes: it reaches nobody.
    shell.unmap(&overlay)?;
    compositor.control_ok(&format!("touch {PANEL} up 0"))?;
    compositor.control_ok(&format!("touch {PANEL} down 0 0.5 0.5"))?;
    ensure_touches(&mut game.client, &held[..2])
}

#[test]
fn a_game_that_reads_nothing_for_a_while_keeps_its_touches() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_touch()?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;

    // Ten seconds of a finger on a panel that reports 240 times a second.
    let motions = 2400;
    touch(&compositor, "down 0 0.5 0.5")?;
    for i in 0..motions {
        touch(&compositor, &format!("motion 0 0.{} 0.5", 25 + i % 50))?;
    }
    touch(&compositor, "up 0")?;
    let events = game.client.take_touch_events()?;
    let received = events
        .iter()
        .filter(|event| matches!(event, TouchEvent::Motion { .. }))
        .count();
    ensure!(received == motions, "received {received} motions");
    ensure!(events.ends_with(&[up(0), TouchEvent::Frame]));
    Ok(())
}

/// The control socket replies in the dispatch that carries the touch, before
/// anything is drawn: a touch still on its way to the client by then would
/// be waiting for something. The overlay's fade keeps the output drawing.
#[test]
fn a_touch_reaches_the_client_without_waiting_for_a_frame() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    show_home(&mut shell)?;
    let overlay = show_overlay(&mut shell)?;
    for _ in 0..20 {
        shell.state.touch_events.clear();
        touch(&compositor, "down 0 0.5 0.5")?;
        shell.dispatch_arrived()?;
        ensure!(
            shell.state.touch_events
                == [down(&overlay.surface, 0, (960.0, 540.0)), TouchEvent::Frame],
            "the client had {:?} when the touch was done",
            shell.state.touch_events
        );
        touch(&compositor, "up 0")?;
        shell.dispatch_arrived()?;
    }
    Ok(())
}
