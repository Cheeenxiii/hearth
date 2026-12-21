//! Dual-screen games: one toplevel per screen, on two outputs or side by
//! side on one.

use std::time::Instant;

use anyhow::ensure;

use crate::client::{Fill, Role, ShellEvent, Window, WindowSpec};
use crate::expected::{dimmed, opaque};
use crate::harness::Compositor;
use crate::scenario::{
    BLEND_TOLERANCE, GAME_A, GAME_B, Game, IDLE_OUTPUT_DIM, OVERLAY_DIM, TRANSITION,
    capture_centre, connect_game, foreground_game, show_home, show_overlay, start_shell,
};

/// A dual-screen game with one toplevel on each of two outputs, which the
/// shell has not yet put in the foreground.
fn dual_screen_game(shell: &mut crate::client::Client) -> anyhow::Result<(Game, Window, Window)> {
    let mut game = connect_game(shell, "ds")?;
    game.client.bind_game()?;
    let first = game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let second = game.client.show(WindowSpec::opaque(GAME_B).screen(1))?;
    Ok((game, first, second))
}

/// Waits for both screens of the game to be configured to half of the
/// primary output, and draws them at that size.
fn resize_to_half(game: &mut Game, first: &Window, second: &Window) -> anyhow::Result<()> {
    for (window, colour) in [(first, GAME_A), (second, GAME_B)] {
        game.client
            .wait_toplevel(window, "a screen to be resized to half the output", |t| {
                t.size == (960, 1080)
            })?;
        game.client.draw(window, Fill::Opaque(colour))?;
    }
    Ok(())
}

/// Checks that `output` shows screen 0 on its left half and screen 1 on its
/// right half.
fn ensure_side_by_side(
    compositor: &Compositor,
    output: &str,
    size: (u32, u32),
) -> anyhow::Result<()> {
    let half = size.0 / 2;
    compositor
        .capture_until(output, |frame| {
            frame.pixel(half / 2, size.1 / 2) == opaque(GAME_A)
                && frame.pixel(half + half / 2, size.1 / 2) == opaque(GAME_B)
        })?
        .check(|x, _| {
            if x < half {
                opaque(GAME_A)
            } else {
                opaque(GAME_B)
            }
        })
}

#[test]
fn a_dual_screen_game_fills_two_outputs() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.wait_first_frame("DP-1")?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    let top = game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let bottom = game.client.show(WindowSpec::opaque(GAME_B).screen(1))?;
    ensure!(
        game.client.toplevel(&top).size == (1920, 1080),
        "screen 0 is {:?}",
        game.client.toplevel(&top).size
    );
    ensure!(
        game.client.toplevel(&bottom).size == (1280, 720),
        "screen 1 is {:?}",
        game.client.toplevel(&bottom).size
    );

    foreground_game(&mut shell, "ds")?;
    capture_centre(&compositor, "HDMI-A-1", opaque(GAME_A), 0)?.check(|_, _| opaque(GAME_A))?;
    capture_centre(&compositor, "DP-1", opaque(GAME_B), 0)?.check(|_, _| opaque(GAME_B))
}

#[test]
fn a_dual_screen_game_shares_a_single_output() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    let left = game.client.create_window();
    let right = game.client.create_window();
    game.client.set_screen(&left, 0)?;
    game.client.set_screen(&right, 1)?;
    game.client.map(&left, Fill::Opaque(GAME_A))?;
    game.client.map(&right, Fill::Opaque(GAME_B))?;
    for window in [&left, &right] {
        ensure!(
            game.client.toplevel(window).size == (960, 1080),
            "a screen is {:?}",
            game.client.toplevel(window).size
        );
    }

    foreground_game(&mut shell, "ds")?;
    compositor
        .capture_until("HDMI-A-1", |frame| {
            frame.pixel(100, 500) == opaque(GAME_A) && frame.pixel(1800, 500) == opaque(GAME_B)
        })?
        .check(|x, _| {
            if x < 960 {
                opaque(GAME_A)
            } else {
                opaque(GAME_B)
            }
        })
}

#[test]
fn a_single_screen_game_leaves_the_other_output_to_a_dimmed_home() -> anyhow::Result<()> {
    const SECOND_HOME: [u8; 3] = [150, 90, 200];
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.wait_first_frame("DP-1")?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    shell.show(
        WindowSpec::opaque(SECOND_HOME)
            .role(Role::Home)
            .on_output("DP-1"),
    )?;
    capture_centre(&compositor, "DP-1", opaque(SECOND_HOME), 0)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    capture_centre(&compositor, "HDMI-A-1", opaque(GAME_A), 0)?;
    capture_centre(
        &compositor,
        "DP-1",
        dimmed(SECOND_HOME, IDLE_OUTPUT_DIM),
        BLEND_TOLERANCE,
    )?;
    Ok(())
}

#[test]
fn unplugging_the_second_output_moves_screen_one_beside_screen_zero() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.wait_first_frame("DP-1")?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let (mut game, first, second) = dual_screen_game(&mut shell)?;
    foreground_game(&mut shell, "ds")?;
    capture_centre(&compositor, "HDMI-A-1", opaque(GAME_A), 0)?;
    capture_centre(&compositor, "DP-1", opaque(GAME_B), 0)?;

    compositor.control_ok("disconnect DP-1")?;
    resize_to_half(&mut game, &first, &second)?;
    ensure_side_by_side(&compositor, "HDMI-A-1", (1920, 1080))?;
    compositor.check_alive()
}

#[test]
fn unplugging_an_output_during_a_cross_fade_completes_the_transition() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.wait_first_frame("DP-1")?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let (mut game, first, second) = dual_screen_game(&mut shell)?;

    let requested = Instant::now();
    shell.shell()?.show_game("ds".to_owned());
    compositor.control_ok("disconnect DP-1")?;
    shell.wait_shell_event("the foreground to be the game", |event| {
        *event == ShellEvent::Foreground("ds".to_owned())
    })?;
    ensure!(
        requested.elapsed() >= TRANSITION,
        "the foreground was reported after {:?}, before the cross-fade ended",
        requested.elapsed()
    );
    resize_to_half(&mut game, &first, &second)?;
    ensure_side_by_side(&compositor, "HDMI-A-1", (1920, 1080))?;
    compositor.check_alive()
}

#[test]
fn an_overlay_dims_both_outputs_of_a_dual_screen_game() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.wait_first_frame("DP-1")?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let (_game, _first, _second) = dual_screen_game(&mut shell)?;
    foreground_game(&mut shell, "ds")?;
    capture_centre(&compositor, "HDMI-A-1", opaque(GAME_A), 0)?;
    capture_centre(&compositor, "DP-1", opaque(GAME_B), 0)?;

    show_overlay(&mut shell)?;
    capture_centre(
        &compositor,
        "HDMI-A-1",
        dimmed(GAME_A, OVERLAY_DIM),
        BLEND_TOLERANCE,
    )?;
    capture_centre(
        &compositor,
        "DP-1",
        dimmed(GAME_B, OVERLAY_DIM),
        BLEND_TOLERANCE,
    )?;
    Ok(())
}
