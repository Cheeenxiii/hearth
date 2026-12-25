//! Building blocks shared by the scenarios: a shell with a home window,
//! games connected through security contexts, and pixel waits.

use std::ops::Range;
use std::time::Duration;

use anyhow::{Context, ensure};

use crate::client::{Client, Fill, GameSocket, Role, ShellEvent, Window, WindowSpec};
use crate::expected::{self, opaque};
use crate::harness::{Compositor, Frame};

/// Colour of the home window.
pub const HOME: [u8; 3] = [30, 160, 90];
/// Colours of the games' windows.
pub const GAME_A: [u8; 3] = [200, 60, 40];
pub const GAME_B: [u8; 3] = [40, 90, 210];

/// Sandbox engine of the security contexts the shell creates for games.
pub const GAME_ENGINE: &str = "org.hearth";
/// The same for apps.
const APP_ENGINE: &str = "org.hearth.app";
/// The same for programs with a pointer.
const POINTER_ENGINE: &str = "org.hearth.pointer";

/// Length of the cross-fade between two foregrounds.
pub const TRANSITION: Duration = Duration::from_millis(250);

/// Opacity of the dimming layer under the overlay of `show_overlay`.
pub const OVERLAY_DIM: f32 = 0.6;

/// Opacity of the dimming layer over the home of an output that a
/// single-screen game leaves unused.
pub const IDLE_OUTPUT_DIM: f32 = 0.6;

/// How often a scenario that must catch a fade is run: a loaded machine may
/// not run the test while one lasts.
pub const FADE_ATTEMPTS: usize = 10;

/// Per-channel difference allowed in a blended pixel.
pub const BLEND_TOLERANCE: u8 = 2;

/// The shell: a client of the main socket with `hearth_shell_v1` bound.
pub fn start_shell(compositor: &Compositor) -> anyhow::Result<Client> {
    let mut shell = Client::connect(compositor.runtime_dir())?;
    shell.bind_shell()?;
    shell.roundtrip()?;
    Ok(shell)
}

/// The shell's home window on the primary output, once it has focus.
pub fn show_home(shell: &mut Client) -> anyhow::Result<Window> {
    let home = shell.show(WindowSpec::opaque(HOME).role(Role::Home))?;
    shell.wait_toplevel(&home, "home to be activated", |t| t.is_activated())?;
    Ok(home)
}

/// A game: a client of a game's security context socket.
pub struct Game {
    pub client: Client,
    _socket: GameSocket,
}

/// Connects a game with instance id `instance_id`, as the shell's security
/// context allows it.
pub fn connect_game(shell: &mut Client, instance_id: &str) -> anyhow::Result<Game> {
    connect(shell, GAME_ENGINE, instance_id)
}

/// Connects an app in the same way.
pub fn connect_app(shell: &mut Client, instance_id: &str) -> anyhow::Result<Game> {
    connect(shell, APP_ENGINE, instance_id)
}

/// Connects a program with a pointer in the same way.
pub fn connect_with_pointer(shell: &mut Client, instance_id: &str) -> anyhow::Result<Game> {
    connect(shell, POINTER_ENGINE, instance_id)
}

fn connect(shell: &mut Client, engine: &str, instance_id: &str) -> anyhow::Result<Game> {
    let socket = shell.create_game_socket(Some(engine), Some(instance_id))?;
    let client = Client::connect_to(socket.path())?;
    Ok(Game {
        client,
        _socket: socket,
    })
}

/// Asks for the game as the foreground and waits for the shell to be told
/// that the transition is complete.
pub fn foreground_game(shell: &mut Client, instance_id: &str) -> anyhow::Result<()> {
    shell.shell()?.show_game(instance_id.to_owned());
    shell.wait_shell_event(&format!("foreground {instance_id}"), |event| {
        *event == ShellEvent::Foreground(instance_id.to_owned())
    })
}

/// Asks for home as the foreground, while the game `instance_id` is it,
/// and waits for the shell to be told that the transition is complete.
pub fn return_home(shell: &mut Client, instance_id: &str) -> anyhow::Result<()> {
    shell.shell()?.show_home();
    shell.wait_shell_event_after(
        "the foreground to be home",
        |event| *event == ShellEvent::Foreground(instance_id.to_owned()),
        |event| *event == ShellEvent::Foreground(String::new()),
    )
}

/// A transparent overlay: it shows the dimmed foreground behind it.
pub fn show_overlay(shell: &mut Client) -> anyhow::Result<Window> {
    shell.show(
        WindowSpec::new(Fill::Transparent)
            .role(Role::Overlay)
            .dim(f64::from(OVERLAY_DIM)),
    )
}

/// Captures the centre of `output` until it is `want`.
pub fn capture_centre(
    compositor: &Compositor,
    output: &str,
    want: [u8; 4],
    tolerance: u8,
) -> anyhow::Result<Frame> {
    compositor.capture_until(output, |frame| {
        expected::near(
            frame.pixel(frame.width / 2, frame.height / 2),
            want,
            tolerance,
        )
    })
}

/// Fails unless the shell never heard of a mapped game.
pub fn ensure_no_game_mapped(shell: &Client) -> anyhow::Result<()> {
    ensure!(
        !shell
            .state
            .shell_events
            .iter()
            .any(|event| matches!(event, ShellEvent::GameMapped(_))),
        "the shell was told of a mapped game: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

/// How far from the edge of a scaled picture a pixel may show a blend with
/// what is around it: Pixman filters past the picture's edge.
const EDGE: u32 = 2;

/// Checks that `frame` shows `boxes`, each a colour with its columns and
/// rows, the last one on top, and black around them.
pub fn check_boxes(
    frame: &Frame,
    boxes: &[([u8; 3], Range<u32>, Range<u32>)],
) -> anyhow::Result<()> {
    let near = |at: u32, range: &Range<u32>| {
        at.abs_diff(range.start) <= EDGE || at.abs_diff(range.end) <= EDGE
    };
    frame.check(|x, y| {
        if boxes
            .iter()
            .any(|(_, columns, rows)| near(x, columns) || near(y, rows))
        {
            return frame.pixel(x, y);
        }
        boxes
            .iter()
            .rfind(|(_, columns, rows)| columns.contains(&x) && rows.contains(&y))
            .map_or(opaque([0; 3]), |(rgb, ..)| opaque(*rgb))
    })
}

/// Waits until the centre of `output` leaves `from` and checks that it is a
/// blend of `from` and `to`. False when the fade was over by then.
pub fn shows_blend(
    compositor: &Compositor,
    output: &str,
    from: [u8; 4],
    to: [u8; 4],
) -> anyhow::Result<bool> {
    let frame = compositor.capture_until(output, |f| {
        !f.centre_pixel()
            .is_some_and(|pixel| expected::near(pixel, from, BLEND_TOLERANCE))
    })?;
    let pixel = frame.centre_pixel().context("an empty capture")?;
    if expected::near(pixel, to, BLEND_TOLERANCE) {
        return Ok(false);
    }
    let mix = |channel: usize, progress: f32| {
        let (from, to) = (f32::from(from[channel]), f32::from(to[channel]));
        (from + (to - from) * progress).round() as u8
    };
    let blend = (0..=100).any(|percent| {
        let progress = percent as f32 / 100.0;
        let want = [mix(0, progress), mix(1, progress), mix(2, progress), 255];
        expected::near(pixel, want, BLEND_TOLERANCE)
    });
    ensure!(blend, "{pixel:?} is no blend of {from:?} and {to:?}");
    Ok(true)
}
