//! Retained frames (ADR 0017): after the shell's client disconnects, each
//! output keeps showing the last frame of the toplevel that had the home
//! role there, and nothing else of the shell.

use std::thread;

use anyhow::{Context, bail, ensure};

use crate::client::{Client, Fill, Role, ShellEvent, WindowSpec};
use crate::expected::{self, Rect, opaque};
use crate::harness::Compositor;
use crate::scenario::{
    BLEND_TOLERANCE, DIM_FADE, GAME_A, GAME_B, HOME, TRANSITION, capture_centre, connect_game,
    foreground_game, show_home, show_overlay, start_shell,
};

const OUTPUT: &str = "HDMI-A-1";
const OTHER: &str = "DP-1";
const MODE: (u32, u32) = (1920, 1080);

/// How often a scenario that must catch a fade is run.
const FADE_ATTEMPTS: usize = 10;

/// Colour of the home window of the restarted shell.
const NEW_HOME: [u8; 3] = [200, 180, 40];
/// Colour of a notice.
const NOTICE: [u8; 3] = [120, 40, 160];
/// Colour of the subsurface of the home window.
const MARK: [u8; 3] = [230, 160, 60];
/// Where the subsurface sits on the home window.
const MARK_RECT: Rect = Rect {
    x: 1400,
    y: 100,
    w: 300,
    h: 200,
};

fn start() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:{}x{}", MODE.0, MODE.1)])?;
    compositor.wait_first_frame(OUTPUT)?;
    Ok(compositor)
}

fn start_two_outputs() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&[
        &format!("{OUTPUT}:{}x{}", MODE.0, MODE.1),
        &format!("{OTHER}:800x600"),
    ])?;
    compositor.wait_first_frame(OUTPUT)?;
    compositor.wait_first_frame(OTHER)?;
    Ok(compositor)
}

/// The colour of the retained home with its subsurface at (x, y).
fn home_with_mark(x: u32, y: u32) -> [u8; 4] {
    opaque(if MARK_RECT.contains(x, y) { MARK } else { HOME })
}

/// A shell restarted the way a crashed one is: the old client gone, a new
/// one connected with its outputs bound, `hearth_shell_v1` bound last.
fn restarted_shell(compositor: &Compositor) -> anyhow::Result<Client> {
    let mut shell = Client::connect(compositor.runtime_dir())?;
    shell.bind_outputs()?;
    shell.bind_shell()?;
    shell.roundtrip()?;
    Ok(shell)
}

/// The outputs the shell was told hold a retained frame.
fn retained(shell: &Client) -> Vec<String> {
    shell
        .state
        .shell_events
        .iter()
        .filter_map(|event| match event {
            ShellEvent::RetainedFrame(output) => Some(output.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_disconnected_shell_leaves_its_home_and_subsurface_until_a_new_home_shows() -> anyhow::Result<()>
{
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    shell.add_subsurface(&home, MARK_AT, MARK)?;
    compositor
        .capture_until(OUTPUT, |f| {
            f.pixel(MARK_RECT.x, MARK_RECT.y) == opaque(MARK)
        })?
        .check(home_with_mark)?;

    drop(shell);
    compositor.wait_log("shell gone")?;
    compositor.wait_log("home frame retained")?;
    compositor.capture(OUTPUT)?.check(home_with_mark)?;

    let mut shell = start_shell(&compositor)?;
    compositor.capture(OUTPUT)?.check(home_with_mark)?;
    let home = shell.show(WindowSpec::opaque(NEW_HOME).role(Role::Home))?;
    shell.wait_toplevel(&home, "the new home to be activated", |t| t.is_activated())?;
    capture_centre(&compositor, OUTPUT, opaque(NEW_HOME), 0)?.check(|_, _| opaque(NEW_HOME))?;
    compositor.wait_log("retained frame replaced")?;

    shell.destroy_window(home)?;
    capture_centre(&compositor, OUTPUT, expected::BG_BASE, 0)?.check(expected::compositor_image)
}

/// Waits until the centre of `OUTPUT` leaves `from` and checks that it is a
/// blend of `from` and `to`. False when the fade was over by then.
fn shows_blend(compositor: &Compositor, from: [u8; 4], to: [u8; 4]) -> anyhow::Result<bool> {
    let frame = compositor.capture_until(OUTPUT, |f| {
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

/// Starts a shell, then another once the first is gone. Whether both fades
/// were caught while they ran.
fn catches_both_fades() -> anyhow::Result<bool> {
    // Small, so that several captures fit in a fade.
    let compositor = Compositor::start(&[&format!("{OUTPUT}:320x240")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    shell.show(WindowSpec::new(Fill::OpaqueWithAlpha(HOME)).role(Role::Home))?;
    let first = shows_blend(&compositor, expected::BG_BASE, opaque(HOME))?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;

    drop(shell);
    compositor.wait_log("home frame retained")?;
    let mut shell = start_shell(&compositor)?;
    shell.show(WindowSpec::new(Fill::OpaqueWithAlpha(NEW_HOME)).role(Role::Home))?;
    let second = shows_blend(&compositor, opaque(HOME), opaque(NEW_HOME))?;
    capture_centre(&compositor, OUTPUT, opaque(NEW_HOME), 0)?;
    compositor.wait_log("retained frame replaced")?;
    Ok(first && second)
}

#[test]
fn the_first_home_fades_in_over_the_compositor_image_then_over_the_retained_frame()
-> anyhow::Result<()> {
    // A loaded machine may not run the test while a fade lasts.
    for _ in 0..FADE_ATTEMPTS {
        if catches_both_fades()? {
            return Ok(());
        }
    }
    bail!("no fade was caught while it ran in {FADE_ATTEMPTS} attempts")
}

/// Maps a home while another fades in. Whether both faded in, as the second
/// does when it maps soon enough.
fn both_homes_fade_in() -> anyhow::Result<bool> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:320x240")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    shell.show(WindowSpec::opaque(HOME).role(Role::Home))?;
    shell.show(WindowSpec::opaque(NEW_HOME).role(Role::Home))?;
    capture_centre(&compositor, OUTPUT, opaque(NEW_HOME), 0)?;
    // The first fade ends no later than the second; one line would be the
    // first's alone.
    thread::sleep(TRANSITION);
    Ok(compositor.log()?.matches("home faded in").count() == 2)
}

#[test]
fn a_home_that_maps_while_another_fades_in_fades_in_too() -> anyhow::Result<()> {
    for _ in 0..FADE_ATTEMPTS {
        if both_homes_fade_in()? {
            return Ok(());
        }
    }
    bail!("the second home never faded in, in {FADE_ATTEMPTS} attempts")
}

#[test]
fn the_topmost_of_several_homes_on_an_output_is_retained() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let top = shell.create_window();
    let below = shell.create_window();
    for window in [&top, &below] {
        shell.shell()?.set_role(&window.surface, Role::Home);
    }
    shell.map(&below, Fill::Opaque(NEW_HOME))?;
    shell.map(&top, Fill::Opaque(HOME))?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;

    drop(shell);
    compositor.wait_log("home frame retained")?;
    compositor.wait_log("shell gone")?;
    compositor.capture(OUTPUT)?.check(|_, _| opaque(HOME))
}

const MARK_AT: (i32, i32, i32, i32) = (
    MARK_RECT.x as i32,
    MARK_RECT.y as i32,
    MARK_RECT.w as i32,
    MARK_RECT.h as i32,
);

/// Disconnects `shell`, whose home shows its subsurface, and checks that the
/// compositor retains the whole picture. The client's objects are destroyed
/// in the order of their ids, which each scenario below sets differently.
fn disconnect_and_expect_the_home(compositor: &Compositor, shell: Client) -> anyhow::Result<()> {
    compositor
        .capture_until(OUTPUT, |f| {
            f.pixel(MARK_RECT.x, MARK_RECT.y) == opaque(MARK)
        })?
        .check(home_with_mark)?;
    drop(shell);
    compositor.wait_log("home frame retained")?;
    compositor.capture(OUTPUT)?.check(home_with_mark)?;
    compositor.check_alive()
}

#[test]
fn a_home_is_retained_when_its_toplevel_predates_the_shell_object() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = Client::connect(compositor.runtime_dir())?;
    let home = shell.create_window();
    shell.bind_shell()?;
    shell.shell()?.set_role(&home.surface, Role::Home);
    shell.map(&home, Fill::Opaque(HOME))?;
    shell.add_subsurface(&home, MARK_AT, MARK)?;
    disconnect_and_expect_the_home(&compositor, shell)
}

#[test]
fn a_home_is_retained_when_its_subsurface_predates_the_toplevel() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = Client::connect(compositor.runtime_dir())?;
    shell.bind_shell()?;
    let mark = shell.create_surface();
    let home = shell.create_window();
    shell.shell()?.set_role(&home.surface, Role::Home);
    shell.map(&home, Fill::Opaque(HOME))?;
    shell.attach_subsurface(mark, &home, MARK_AT, MARK)?;
    disconnect_and_expect_the_home(&compositor, shell)
}

#[test]
fn a_home_is_retained_when_the_outputs_are_bound_last() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    shell.add_subsurface(&home, MARK_AT, MARK)?;
    shell.bind_outputs()?;
    disconnect_and_expect_the_home(&compositor, shell)
}

#[test]
fn a_game_keeps_running_over_a_retained_home_and_gives_it_back() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "g")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "g")?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;

    drop(shell);
    compositor.wait_log("home frame retained")?;
    game.client
        .draw(&window, crate::client::Fill::Opaque(GAME_B))?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_B), 0)?;
    for frame in 1..=2 {
        game.client.request_frame(&window)?;
        game.client.wait_frames(&window, frame)?;
    }
    ensure!(
        game.client.toplevel(&window).is_activated(),
        "the game lost focus with the shell"
    );

    drop(game);
    compositor.wait_log("game gone")?;
    thread::sleep(TRANSITION);
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?.check(|_, _| opaque(HOME))
}

#[test]
fn a_toplevel_the_connected_shell_destroys_is_not_retained() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;

    shell.destroy_window(home)?;
    capture_centre(&compositor, OUTPUT, expected::BG_BASE, 0)?;
    drop(shell);
    compositor.wait_log("shell gone")?;
    compositor
        .capture(OUTPUT)?
        .check(expected::compositor_image)?;
    ensure!(
        !compositor.log()?.contains("home frame retained"),
        "a destroyed toplevel was retained"
    );
    Ok(())
}

#[test]
fn a_shell_that_destroys_its_object_and_disconnects_later_leaves_no_frame() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;

    shell.destroy_shell()?;
    compositor.wait_log("shell gone")?;
    capture_centre(&compositor, OUTPUT, expected::BG_BASE, 0)?;
    drop(shell);
    compositor.check_alive()?;
    capture_centre(&compositor, OUTPUT, expected::BG_BASE, 0)?.check(expected::compositor_image)?;
    ensure!(
        !compositor.log()?.contains("home frame retained"),
        "a home of a destroyed shell object was retained"
    );

    let shell = restarted_shell(&compositor)?;
    ensure!(
        retained(&shell).is_empty(),
        "the new shell was told of a retained frame"
    );
    Ok(())
}

#[test]
fn an_overlay_and_a_notice_are_withdrawn_with_the_shell() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "g")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "g")?;
    show_overlay(&mut shell)?;
    shell.show(WindowSpec::opaque(NOTICE).role(Role::Notice))?;
    capture_centre(&compositor, OUTPUT, opaque(NOTICE), 0)?;
    ensure!(
        !game.client.toplevel(&window).is_activated(),
        "the game has focus under the overlay"
    );

    drop(shell);
    compositor.wait_log("shell gone")?;
    thread::sleep(DIM_FADE);
    let frame = capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;
    frame.check(|_, _| opaque(GAME_A))?;
    game.client
        .wait_toplevel(&window, "the game to be activated", |t| t.is_activated())?;

    let _shell = restarted_shell(&compositor)?;
    compositor.capture(OUTPUT)?.check(|_, _| opaque(GAME_A))?;
    Ok(())
}

#[test]
fn the_shell_is_told_which_outputs_hold_a_retained_frame() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    ensure!(
        retained(&shell).is_empty(),
        "an output without a retained frame was reported"
    );

    drop(shell);
    compositor.wait_log("home frame retained")?;
    capture_centre(&compositor, OTHER, expected::BG_BASE, 0)?;

    let shell = restarted_shell(&compositor)?;
    ensure!(
        retained(&shell) == [OUTPUT],
        "retained: {:?}",
        shell.state.shell_events
    );
    let foreground = shell
        .state
        .shell_events
        .iter()
        .position(|e| matches!(e, ShellEvent::Foreground(_)))
        .context("foreground on bind")?;
    let report = shell
        .state
        .shell_events
        .iter()
        .position(|e| matches!(e, ShellEvent::RetainedFrame(_)))
        .context("retained_frame on bind")?;
    ensure!(
        report < foreground,
        "retained_frame came after foreground: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

#[test]
fn an_output_bound_after_the_shell_is_told_too() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    drop(shell);
    compositor.wait_log("home frame retained")?;

    let mut shell = start_shell(&compositor)?;
    ensure!(retained(&shell).is_empty());
    shell.bind_outputs()?;
    ensure!(
        retained(&shell) == [OUTPUT],
        "retained: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

#[test]
fn a_retained_frame_ends_with_its_output_and_with_the_next_homes() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    let first = shell.show(WindowSpec::opaque(HOME).role(Role::Home))?;
    let second = shell.show(
        WindowSpec::opaque(NEW_HOME)
            .role(Role::Home)
            .on_output(OTHER),
    )?;
    shell.wait_toplevel(&first, "home", |t| t.is_activated())?;
    capture_centre(&compositor, OTHER, opaque(NEW_HOME), 0)?;

    drop(shell);
    compositor.wait_log("shell gone")?;
    capture_centre(&compositor, OTHER, opaque(NEW_HOME), 0)?;
    compositor.control_ok(&format!("disconnect {OTHER}"))?;
    compositor.control_ok(&format!("connect {OTHER}:800x600"))?;
    compositor.wait_nth_first_frame(OTHER, 2)?;
    capture_centre(&compositor, OTHER, expected::BG_BASE, 0)?;
    drop(second);

    let shell = restarted_shell(&compositor)?;
    ensure!(
        retained(&shell) == [OUTPUT],
        "retained: {:?}",
        shell.state.shell_events
    );
    Ok(())
}
