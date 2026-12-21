//! Displays that come and go, and the shell that chooses which are enabled
//! (ADR 0026).

use anyhow::ensure;

use crate::client::{Client, Fill, GlobalEvent, Role, ShellEvent, Window, WindowSpec};
use crate::expected::{BG_BASE, opaque};
use crate::harness::{Compositor, Frame};
use crate::scenario::{
    GAME_A, GAME_B, Game, HOME, capture_centre, connect_game, foreground_game, show_home,
    start_shell,
};

const PANEL: &str = "eDP-1";
const PANEL_SIZE: (i32, i32) = (1280, 800);
const TV: &str = "HDMI-A-1";
const TV_SIZE: (i32, i32) = (1920, 1080);
const MONITOR: &str = "DP-1";

const CONNECT_TV: &str = "connect HDMI-A-1:1920x1080 Acme/TV-55/0042";
const DISCONNECT_TV: &str = "disconnect HDMI-A-1";

/// Wider than any framebuffer: this display cannot be lit.
const CONNECT_UNLIGHTABLE: &str = "connect DP-1:2147483647x1";

/// What the shell shows on the panel beside the external display.
const COMPANION: [u8; 3] = [180, 170, 20];

const BLACK: [u8; 4] = [0, 0, 0, 255];

/// A handheld: one built-in panel.
fn start_handheld() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&["eDP-1:800x1280:right-side-up"])?;
    compositor.wait_first_frame(PANEL)?;
    Ok(compositor)
}

/// The shell, with the output policy, on `compositor`.
fn start_policy_shell(compositor: &Compositor) -> anyhow::Result<Client> {
    let mut shell = start_shell(compositor)?;
    shell.take_output_policy()?;
    Ok(shell)
}

fn configuration(serial: u32, enabled: &[&str], primary: &str) -> ShellEvent {
    ShellEvent::OutputConfiguration {
        serial,
        enabled: enabled.iter().map(|&c| c.to_owned()).collect(),
        primary: (!primary.is_empty()).then(|| primary.to_owned()),
    }
}

/// The output configurations the shell has been told, in order.
fn configurations(shell: &Client) -> Vec<ShellEvent> {
    shell
        .state
        .shell_events
        .iter()
        .filter(|e| matches!(e, ShellEvent::OutputConfiguration { .. }))
        .cloned()
        .collect()
}

/// Whether an event tells that `output` is at `level`.
fn level(output: &str, level: f64) -> impl Fn(&ShellEvent) -> bool {
    let told = ShellEvent::OutputLevel {
        output: output.to_owned(),
        level,
    };
    move |event| *event == told
}

/// Waits for the shell to have been told exactly `count` configurations and
/// returns the last.
fn nth_configuration(shell: &mut Client, count: usize) -> anyhow::Result<ShellEvent> {
    shell.wait_for(&format!("output_configuration #{count}"), |state| {
        state
            .shell_events
            .iter()
            .filter(|e| matches!(e, ShellEvent::OutputConfiguration { .. }))
            .count()
            >= count
    })?;
    shell.roundtrip()?;
    let told = configurations(shell);
    ensure!(told.len() == count, "configurations: {told:?}");
    Ok(told[count - 1].clone())
}

/// A game in the foreground, drawn at the size of the primary output.
fn play(shell: &mut Client) -> anyhow::Result<(Game, Window)> {
    show_home(shell)?;
    let mut game = connect_game(shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(shell, "game-a")?;
    Ok((game, screen))
}

/// How far from the edge of a scaled picture a pixel may show a blend with
/// what is around it: Pixman filters past the picture's edge.
const EDGE: u32 = 2;

/// Checks that `frame` shows `rgb` in `columns` and `rows`, and black around
/// them.
fn check_boxed(
    frame: &Frame,
    rgb: [u8; 3],
    columns: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
) -> anyhow::Result<()> {
    let near = |at: u32, range: &std::ops::Range<u32>| {
        at.abs_diff(range.start) <= EDGE || at.abs_diff(range.end) <= EDGE
    };
    frame.check(|x, y| {
        if near(x, &columns) || near(y, &rows) {
            frame.pixel(x, y)
        } else if columns.contains(&x) && rows.contains(&y) {
            opaque(rgb)
        } else {
            BLACK
        }
    })
}

#[test]
fn without_a_policy_the_picture_goes_to_the_external_display_and_back() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_shell(&compositor)?;
    ensure!(nth_configuration(&mut shell, 1)? == configuration(0, &[PANEL], PANEL));
    let (mut game, screen) = play(&mut shell)?;

    compositor.control_ok(CONNECT_TV)?;
    ensure!(nth_configuration(&mut shell, 2)? == configuration(0, &[PANEL, TV], TV));
    game.client
        .wait_toplevel(&screen, "the game to get the size of the display", |t| {
            t.size == TV_SIZE && !t.is_suspended()
        })?;

    compositor.control_ok(DISCONNECT_TV)?;
    ensure!(nth_configuration(&mut shell, 3)? == configuration(0, &[PANEL], PANEL));
    game.client
        .wait_toplevel(&screen, "the game to get the size of the panel", |t| {
            t.size == PANEL_SIZE && !t.is_suspended()
        })?;
    capture_centre(&compositor, PANEL, opaque(GAME_A), 0)?;
    compositor.check_alive()
}

#[test]
fn the_last_frame_of_a_game_is_scaled_to_fit_until_it_draws_at_the_new_size() -> anyhow::Result<()>
{
    let compositor = start_handheld()?;
    let mut shell = start_shell(&compositor)?;
    let (mut game, screen) = play(&mut shell)?;

    compositor.control_ok(CONNECT_TV)?;
    compositor.wait_first_frame(TV)?;
    // 1280x800 on 1920x1080: 1728 pixels wide.
    let frame = capture_centre(&compositor, TV, opaque(GAME_A), 0)?;
    check_boxed(&frame, GAME_A, 96..1824, 0..1080)?;

    game.client
        .wait_toplevel(&screen, "the size of the display", |t| t.size == TV_SIZE)?;
    game.client.draw(&screen, Fill::Opaque(GAME_B))?;
    capture_centre(&compositor, TV, opaque(GAME_B), 0)?.check(|_, _| opaque(GAME_B))?;

    compositor.control_ok(DISCONNECT_TV)?;
    // 1920x1080 on 1280x800: 720 pixels high. The panel is mounted sideways.
    let frame = compositor.capture_until(PANEL, |frame| {
        frame.centre_pixel() == Some(opaque(GAME_B)) && frame.pixel(0, 0) == BLACK
    })?;
    check_boxed(&frame, GAME_B, 40..760, 0..1280)
}

#[test]
fn a_subsurface_of_a_held_frame_is_scaled_with_it() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["eDP-1:960x540"])?;
    compositor.wait_first_frame(PANEL)?;
    let mut shell = start_shell(&compositor)?;
    let (mut game, screen) = play(&mut shell)?;
    let child = game
        .client
        .add_subsurface(&screen, (480, 100, 200, 50), GAME_B)?;
    compositor.capture_until(PANEL, |frame| frame.pixel(500, 120) == opaque(GAME_B))?;

    compositor.control_ok(CONNECT_TV)?;
    compositor.wait_first_frame(TV)?;
    let frame = capture_centre(&compositor, TV, opaque(GAME_A), 0)?;
    for (at, rgb) in [
        ((965, 205), GAME_B),
        ((1355, 295), GAME_B),
        ((955, 205), GAME_A),
        ((1365, 295), GAME_A),
        ((1355, 305), GAME_A),
    ] {
        let got = frame.pixel(at.0, at.1);
        ensure!(got == opaque(rgb), "{at:?} shows {got:?}, not {rgb:?}");
    }
    game.client.bind_outputs()?;
    game.client
        .wait_for("the subsurface to enter the display", |state| {
            state.surface_outputs(&child.surface) == [TV]
        })
}

#[test]
fn with_the_policy_a_new_display_stays_off_until_the_shell_enables_it() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    shell.bind_outputs()?;
    let (mut game, screen) = play(&mut shell)?;

    compositor.control_ok(CONNECT_TV)?;
    ensure!(nth_configuration(&mut shell, 2)? == configuration(0, &[PANEL], PANEL));
    let panel = shell.display(PANEL)?;
    ensure!(panel.built_in && panel.identity.is_none(), "{panel:?}");
    let tv = shell.display(TV)?;
    let identity = ["Acme", "TV-55", "0042"].map(str::to_owned);
    ensure!(
        !tv.built_in && tv.identity == Some(identity),
        "the display is {tv:?}"
    );
    ensure!(
        shell.bind_outputs()?.len() == 1,
        "a display that is off has a wl_output"
    );

    shell.configure_outputs(7, &[TV], TV)?;
    ensure!(nth_configuration(&mut shell, 3)? == configuration(7, &[TV], TV));
    let replaced = [
        GlobalEvent::Added("wl_output".to_owned()),
        GlobalEvent::Removed,
    ];
    ensure!(
        shell.state.global_events == replaced,
        "the outputs were replaced by {:?}",
        shell.state.global_events
    );
    game.client
        .wait_toplevel(&screen, "the size of the display", |t| {
            t.size == TV_SIZE && !t.is_suspended()
        })?;
    compositor.wait_first_frame(TV)?;
    capture_centre(&compositor, TV, opaque(GAME_A), 0)?;
    ensure!(
        compositor.control("capture eDP-1 /dev/null")? == "error no output named eDP-1",
        "the panel is still lit"
    );

    compositor.control_ok(DISCONNECT_TV)?;
    ensure!(nth_configuration(&mut shell, 4)? == configuration(0, &[PANEL], PANEL));
    ensure!(
        shell.state.global_events[2..] == replaced,
        "the unplugged output was replaced by {:?}",
        &shell.state.global_events[2..]
    );
    compositor.wait_nth_first_frame(PANEL, 2)?;
    capture_centre(&compositor, PANEL, opaque(GAME_A), 0)?;
    compositor.check_alive()
}

#[test]
fn a_change_reaches_a_game_as_one_configure() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    let (mut game, screen) = play(&mut shell)?;
    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    game.client.roundtrip()?;
    let before = game.client.toplevel(&screen).configures;

    shell.configure_outputs(1, &[TV], TV)?;
    game.client.roundtrip()?;
    let toplevel = game.client.toplevel(&screen);
    ensure!(
        toplevel.configures == before + 1 && toplevel.size == TV_SIZE,
        "{} configures, size {:?}",
        toplevel.configures - before,
        toplevel.size
    );

    compositor.control_ok(DISCONNECT_TV)?;
    game.client.roundtrip()?;
    let toplevel = game.client.toplevel(&screen);
    ensure!(
        toplevel.configures == before + 2 && toplevel.size == PANEL_SIZE,
        "{} configures, size {:?}",
        toplevel.configures - before,
        toplevel.size
    );
    Ok(())
}

#[test]
fn both_displays_show_the_two_screens_of_a_game() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    let top = game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let bottom = game.client.show(WindowSpec::opaque(GAME_B).screen(1))?;
    foreground_game(&mut shell, "ds")?;

    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[TV, PANEL], TV)?;
    game.client
        .wait_toplevel(&top, "screen 0 on the display", |t| t.size == TV_SIZE)?;
    game.client
        .wait_toplevel(&bottom, "screen 1 on the panel", |t| t.size == PANEL_SIZE)?;
    capture_centre(&compositor, TV, opaque(GAME_A), 0)?;
    capture_centre(&compositor, PANEL, opaque(GAME_B), 0)?;
    compositor.check_alive()
}

#[test]
fn a_request_that_cannot_be_applied_changes_nothing() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    compositor.control_ok(CONNECT_TV)?;
    compositor.control_ok(CONNECT_UNLIGHTABLE)?;
    compositor.control_ok("connect DP-2:800x600")?;
    nth_configuration(&mut shell, 4)?;
    let [panel, tv, gone] = [PANEL, TV, "DP-2"].map(|c| shell.display(c).map(|d| d.id));
    let (panel, tv, gone) = (panel?, tv?, gone?);
    compositor.control_ok("disconnect DP-2")?;
    let unchanged = nth_configuration(&mut shell, 5)?;
    ensure!(unchanged == configuration(0, &[PANEL], PANEL));
    let unlit = shell.display(MONITOR)?.id;

    let refused: [(&[u32], u32); 6] = [
        (&[], panel),
        (&[tv], panel),
        (&[tv, gone], tv),
        (&[tv, 99], tv),
        (&[tv, unlit], tv),
        (&[tv], 0),
    ];
    for (serial, (enabled, primary)) in (1..).zip(refused) {
        shell.configure_displays(serial, enabled, primary)?;
        let told = nth_configuration(&mut shell, 5 + serial as usize)?;
        ensure!(
            told == configuration(serial, &[PANEL], PANEL),
            "{enabled:?} with primary {primary} was answered {told:?}"
        );
    }
    ensure!(shell.bind_outputs()?.len() == 1, "an output was enabled");
    capture_centre(&compositor, PANEL, BG_BASE, 0)?;
    compositor.check_alive()
}

#[test]
fn the_configuration_and_the_displays_outlive_the_shell_but_not_its_policy() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[TV], TV)?;
    let before = shell.state.displays.clone();

    shell.destroy_shell()?;
    compositor.wait_log("shell gone")?;
    shell.state.forget_displays();
    shell.state.shell_events.clear();
    shell.bind_shell()?;
    ensure!(nth_configuration(&mut shell, 1)? == configuration(0, &[TV], TV));
    ensure!(
        shell.state.displays == before,
        "the displays were {before:?}, now {:?}",
        shell.state.displays
    );

    // The new shell object has not taken the policy.
    compositor.control_ok("connect DP-1:1280x720")?;
    ensure!(nth_configuration(&mut shell, 2)? == configuration(0, &[TV, MONITOR], MONITOR));
    compositor.check_alive()
}

#[test]
fn with_no_display_left_the_next_one_is_enabled() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame(TV)?;
    let mut shell = start_policy_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    compositor.control_ok(DISCONNECT_TV)?;
    ensure!(nth_configuration(&mut shell, 2)? == configuration(0, &[], ""));
    compositor.control_ok("connect DP-1:1280x720")?;
    ensure!(nth_configuration(&mut shell, 3)? == configuration(0, &[MONITOR], MONITOR));
    shell.wait_toplevel(&home, "home on the new display", |t| t.size == (1280, 720))?;
    capture_centre(&compositor, MONITOR, opaque(HOME), 0)?;
    compositor.check_alive()
}

#[test]
fn a_display_enabled_while_the_screen_is_off_stays_off() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    show_home(&mut shell)?;
    shell.set_output_level(PANEL, 0.0, 0)?;
    compositor.wait_log("output off")?;

    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[TV], TV)?;
    shell.bind_outputs()?;
    shell.wait_shell_event("the display at level 0", level(TV, 0.0))?;

    compositor.control_ok(DISCONNECT_TV)?;
    shell.bind_outputs()?;
    shell.wait_shell_event_after("the panel at level 0", level(TV, 0.0), level(PANEL, 0.0))?;
    ensure!(
        !compositor.log()?.contains("first-frame output=HDMI-A-1"),
        "a display lit while the screen was off"
    );

    shell.set_output_level(PANEL, 1.0, 0)?;
    compositor.wait_nth_first_frame(PANEL, 2)?;
    capture_centre(&compositor, PANEL, opaque(HOME), 0)?;

    // A shell that goes leaves nothing dark.
    shell.set_output_level(PANEL, 0.0, 0)?;
    shell.destroy_shell()?;
    compositor.control_ok(CONNECT_TV)?;
    compositor.wait_first_frame(TV)?;
    compositor.check_alive()
}

#[test]
fn a_home_shown_on_a_display_that_is_turned_off_moves_to_the_primary() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    shell.bind_outputs()?;
    let home = shell.show(WindowSpec::opaque(HOME).role(Role::Home).on_output(PANEL))?;
    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[TV], TV)?;
    shell.wait_toplevel(&home, "home on the display", |t| {
        t.size == TV_SIZE && t.is_activated()
    })?;
    // Its last frame fits the display until it draws again, on the
    // compositor's image.
    let frame = capture_centre(&compositor, TV, opaque(HOME), 0)?;
    ensure!(frame.pixel(0, 0) == BG_BASE, "{:?}", frame.pixel(0, 0));
    ensure!(
        frame.pixel(100, 10) == opaque(HOME),
        "{:?}",
        frame.pixel(100, 10)
    );
    compositor.check_alive()
}

#[test]
fn the_shell_is_told_the_configuration_before_the_primary_output() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[PANEL, TV], PANEL)?;
    shell.bind_outputs()?;
    shell.state.shell_events.clear();
    shell.configure_outputs(2, &[PANEL, TV], TV)?;
    let expected = [
        configuration(2, &[PANEL, TV], TV),
        ShellEvent::PrimaryOutput(TV.to_owned()),
    ];
    ensure!(
        shell.state.shell_events == expected,
        "the shell was told {:?}",
        shell.state.shell_events
    );
    compositor.check_alive()
}

#[test]
fn the_home_of_a_display_that_is_turned_off_leaves_that_of_the_primary_shown() -> anyhow::Result<()>
{
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[PANEL, TV], TV)?;
    shell.bind_outputs()?;
    let home = show_home(&mut shell)?;
    let companion = shell.show(
        WindowSpec::opaque(COMPANION)
            .role(Role::Home)
            .on_output(PANEL),
    )?;
    capture_centre(&compositor, PANEL, opaque(COMPANION), 0)?;

    shell.configure_outputs(2, &[TV], TV)?;
    let activated = [&home, &companion].map(|w| shell.toplevel(w).is_activated());
    ensure!(
        activated == [true, false],
        "home and companion activated: {activated:?}"
    );
    // A frame drawn after the change.
    shell.draw(&home, Fill::Opaque(GAME_B))?;
    capture_centre(&compositor, TV, opaque(GAME_B), 0)?;

    // Alone, the companion is better than nothing.
    shell.destroy_window(home)?;
    shell.wait_toplevel(&companion, "the companion to be activated", |t| {
        t.is_activated()
    })?;
    capture_centre(&compositor, TV, opaque(COMPANION), 0)?;
    compositor.check_alive()
}

#[test]
fn the_last_frame_retained_is_that_of_the_home_of_the_primary() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[PANEL, TV], TV)?;
    shell.bind_outputs()?;
    show_home(&mut shell)?;
    shell.show(
        WindowSpec::opaque(COMPANION)
            .role(Role::Home)
            .on_output(PANEL),
    )?;
    shell.configure_outputs(2, &[TV], TV)?;
    drop(shell);
    compositor.wait_log("shell gone")?;
    compositor.wait_log("home frame retained")?;
    capture_centre(&compositor, TV, opaque(HOME), 0)?;
    compositor.check_alive()
}

#[test]
fn a_home_that_names_no_output_follows_the_primary() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    compositor.control_ok(CONNECT_TV)?;
    shell.wait_toplevel(&home, "home on the display", |t| {
        t.size == TV_SIZE && t.is_activated()
    })?;
    capture_centre(&compositor, TV, opaque(HOME), 0)?;
    compositor.control_ok(DISCONNECT_TV)?;
    shell.wait_toplevel(&home, "home back on the panel", |t| {
        t.size == PANEL_SIZE && t.is_activated()
    })?;
    compositor.check_alive()
}

#[test]
fn a_display_swapped_on_its_connector_is_another_display() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let mut shell = start_policy_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    compositor.control_ok(CONNECT_TV)?;
    shell.roundtrip()?;
    shell.configure_outputs(1, &[TV], TV)?;
    let first = shell.display(TV)?.id;

    // The first display that remains takes over, as after any removal.
    compositor.control_ok("replace HDMI-A-1:1280x720 Acme/TV-32/0007")?;
    ensure!(nth_configuration(&mut shell, 4)? == configuration(0, &[PANEL], PANEL));
    let second = shell.display(TV)?;
    ensure!(second.id != first, "the display keeps the id {first}");
    ensure!(
        second.identity == Some(["Acme", "TV-32", "0007"].map(str::to_owned)),
        "the display is {second:?}"
    );
    shell.configure_outputs(2, &[TV], TV)?;
    shell.wait_toplevel(&home, "the size of the second display", |t| {
        t.size == (1280, 720)
    })?;
    compositor.check_alive()
}

#[test]
fn the_next_display_stays_off_when_the_last_one_went_while_off() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame(TV)?;
    let mut shell = start_policy_shell(&compositor)?;
    shell.set_output_level(TV, 0.0, 0)?;
    compositor.wait_log("output off")?;
    compositor.control_ok(DISCONNECT_TV)?;
    compositor.control_ok("connect DP-1:1280x720")?;
    shell.bind_outputs()?;
    shell.wait_shell_event("the display at level 0", level(MONITOR, 0.0))?;
    shell.set_output_level(MONITOR, 1.0, 0)?;
    compositor.wait_first_frame(MONITOR)?;
    compositor.check_alive()
}

#[test]
fn a_display_that_cannot_be_lit_does_not_replace_the_primary() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame(TV)?;
    let mut shell = start_policy_shell(&compositor)?;
    compositor.control_ok(CONNECT_UNLIGHTABLE)?;
    compositor.control_ok("connect DP-2:800x600")?;
    compositor.control_ok(DISCONNECT_TV)?;
    ensure!(nth_configuration(&mut shell, 4)? == configuration(0, &["DP-2"], "DP-2"));
    compositor.wait_first_frame("DP-2")?;
    compositor.check_alive()
}

#[test]
fn a_display_that_cannot_be_lit_is_tried_again_until_the_shell_decides() -> anyhow::Result<()> {
    let compositor = start_handheld()?;
    let tries = || -> anyhow::Result<usize> {
        let log = compositor.log()?;
        Ok(log.matches("cannot light DP-1").count())
    };
    compositor.control_ok(CONNECT_UNLIGHTABLE)?;
    ensure!(tries()? == 1, "{} tries", tries()?);
    compositor.control_ok(CONNECT_TV)?;
    ensure!(tries()? == 2, "{} tries", tries()?);
    compositor.wait_first_frame(TV)?;

    let _shell = start_policy_shell(&compositor)?;
    compositor.control_ok(DISCONNECT_TV)?;
    ensure!(tries()? == 2, "{} tries", tries()?);
    compositor.check_alive()
}
