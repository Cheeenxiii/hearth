//! Transitions between home and games, and the overlay over the foreground.

use std::time::{Duration, Instant};

use anyhow::{bail, ensure};

use crate::client::{
    ButtonLabels, Client, ConfirmPlace, Fill, KeyboardEvent, Role, ShellEvent, SystemKey,
    WindowSpec,
};
use crate::expected::{dimmed, opaque};
use crate::harness::Compositor;
use crate::scenario::{
    BLEND_TOLERANCE, FADE_ATTEMPTS, GAME_A, HOME, OVERLAY_DIM, TRANSITION, capture_centre,
    connect_game, foreground_game, return_home, show_home, show_overlay, shows_blend, start_shell,
};

/// How long a game that must not receive a frame callback is watched.
const NO_FRAME_WINDOW: Duration = Duration::from_millis(300);

const OUTPUT: &str = "HDMI-A-1";

/// The volume down key, in the kernel's `input-event-codes.h`.
const KEY_VOLUMEDOWN: u32 = 114;

fn start() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    Ok(compositor)
}

#[test]
fn home_cross_fades_to_a_game_and_back() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    shell.wait_shell_event("game_mapped", |event| {
        *event == ShellEvent::GameMapped("game-a".to_owned())
    })?;
    game.client
        .wait_toplevel(&window, "the game to be suspended", |t| {
            t.is_suspended() && !t.is_activated()
        })?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;

    let requested = Instant::now();
    foreground_game(&mut shell, "game-a")?;
    ensure!(
        requested.elapsed() >= TRANSITION,
        "the foreground was reported after {:?}, before the cross-fade ended",
        requested.elapsed()
    );
    game.client
        .wait_toplevel(&window, "the game to be activated", |t| {
            t.is_activated() && !t.is_suspended()
        })?;
    shell.wait_toplevel(&home, "home to lose focus", |t| !t.is_activated())?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;

    let requested = Instant::now();
    return_home(&mut shell, "game-a")?;
    ensure!(
        requested.elapsed() >= TRANSITION,
        "home was reported after {:?}, before the cross-fade ended",
        requested.elapsed()
    );
    game.client
        .wait_toplevel(&window, "the game to be suspended again", |t| {
            t.is_suspended() && !t.is_activated()
        })?;
    shell.wait_toplevel(&home, "home to be activated", |t| t.is_activated())?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    Ok(())
}

/// Brings a game to the front, then home. Whether both cross-fades were
/// caught while they ran.
fn catches_both_cross_fades() -> anyhow::Result<bool> {
    // Small, so that several captures fit in a fade.
    let compositor = Compositor::start(&[&format!("{OUTPUT}:320x240")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    shell.show(WindowSpec::new(Fill::OpaqueWithAlpha(HOME)).role(Role::Home))?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client
        .show(WindowSpec::new(Fill::OpaqueWithAlpha(GAME_A)))?;
    shell.wait_shell_event("game_mapped", |event| {
        *event == ShellEvent::GameMapped("game-a".to_owned())
    })?;

    shell.shell()?.show_game("game-a".to_owned());
    shell.roundtrip()?;
    let to_game = shows_blend(&compositor, OUTPUT, opaque(HOME), opaque(GAME_A))?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;

    shell.shell()?.show_home();
    shell.roundtrip()?;
    let to_home = shows_blend(&compositor, OUTPUT, opaque(GAME_A), opaque(HOME))?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    Ok(to_game && to_home)
}

#[test]
fn a_cross_fade_blends_home_and_the_game() -> anyhow::Result<()> {
    for _ in 0..FADE_ATTEMPTS {
        if catches_both_cross_fades()? {
            return Ok(());
        }
    }
    bail!("no cross-fade was caught while it ran in {FADE_ATTEMPTS} attempts")
}

#[test]
fn an_overlay_dims_the_foreground_game() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    game.client
        .wait_toplevel(&window, "the game to be activated", |t| t.is_activated())?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;

    let overlay = show_overlay(&mut shell)?;
    compositor.wait_log("dimming fade ended dimmed=true")?;
    capture_centre(
        &compositor,
        OUTPUT,
        dimmed(GAME_A, OVERLAY_DIM),
        BLEND_TOLERANCE,
    )?;
    shell.wait_toplevel(&overlay, "the overlay to be activated", |t| {
        t.is_activated()
    })?;
    game.client
        .wait_toplevel(&window, "the game to lose focus", |t| !t.is_activated())?;

    shell.unmap(&overlay)?;
    compositor.wait_log("dimming fade ended dimmed=false")?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;
    game.client
        .wait_toplevel(&window, "the game to be activated again", |t| {
            t.is_activated()
        })
}

#[test]
fn an_overlay_opens_over_a_game_that_holds_many_buffers() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    game.client.hold_buffers(1100)?;
    let overlay = show_overlay(&mut shell)?;
    shell.wait_toplevel(&overlay, "the overlay to be activated", |t| {
        t.is_activated()
    })
}

#[test]
fn the_topmost_overlay_sets_the_dimming_and_may_change_it() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let shows = |dim: f32| {
        capture_centre(&compositor, OUTPUT, dimmed(HOME, dim), BLEND_TOLERANCE).map(drop)
    };

    let menu = show_overlay(&mut shell)?;
    shows(OVERLAY_DIM)?;
    shell.shell()?.set_overlay_dim(&menu.surface, 0.25);
    shell.roundtrip()?;
    shows(0.25)?;

    let above = show_overlay(&mut shell)?;
    shows(OVERLAY_DIM)?;
    shell.unmap(&above)?;
    shows(0.25)?;
    shell.unmap(&menu)?;
    shows(0.0)
}

#[test]
fn a_game_that_goes_gives_the_screen_back_to_home() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;

    drop(game);
    shell.wait_shell_event("game_gone", |event| {
        *event == ShellEvent::GameGone("game-a".to_owned())
    })?;
    shell.wait_shell_event_after(
        "home to be the foreground again",
        |event| *event == ShellEvent::GameGone("game-a".to_owned()),
        |event| *event == ShellEvent::Foreground(String::new()),
    )?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    Ok(())
}

#[test]
fn a_restarted_shell_recovers_the_game_in_the_foreground() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "g")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "g")?;
    game.client
        .wait_toplevel(&window, "the game to be activated", |t| t.is_activated())?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;

    drop(shell);
    compositor.wait_log("shell gone")?;
    game.client.roundtrip()?;
    ensure!(
        game.client.toplevel(&window).is_activated(),
        "the game lost focus with the shell"
    );
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;

    let mut shell = Client::connect(compositor.runtime_dir())?;
    shell.bind_outputs()?;
    shell.bind_shell()?;
    shell.wait_shell_event("the foreground on bind", |event| {
        matches!(event, ShellEvent::Foreground(_))
    })?;
    ensure!(
        shell.state.shell_events
            == [
                ShellEvent::OutputConfiguration {
                    serial: 0,
                    enabled: vec![OUTPUT.to_owned()],
                    primary: Some(OUTPUT.to_owned()),
                },
                ShellEvent::PrimaryOutput(OUTPUT.to_owned()),
                ShellEvent::ConfirmButton(ConfirmPlace::Bottom),
                ShellEvent::ButtonLabels(ButtonLabels::Position),
                ShellEvent::ControllersDone,
                ShellEvent::PrimaryTouch { present: false },
                ShellEvent::RetainedFrame(OUTPUT.to_owned()),
                ShellEvent::GameMapped("g".to_owned()),
                ShellEvent::Foreground("g".to_owned()),
            ],
        "the new shell was told {:?}",
        shell.state.shell_events
    );

    let home = shell.show(WindowSpec::opaque(HOME).role(Role::Home))?;
    for frame in 1..=2 {
        game.client.request_frame(&window)?;
        game.client.wait_frames(&window, frame)?;
    }
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;
    ensure!(
        game.client.toplevel(&window).is_activated(),
        "the game lost focus to the new home"
    );

    return_home(&mut shell, "g")?;
    shell.wait_toplevel(&home, "home to be activated", |t| t.is_activated())?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    Ok(())
}

#[test]
fn a_game_outside_the_foreground_receives_no_frame_callbacks() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    game.client.request_frame(&window)?;

    for frame in 1..=5 {
        shell.request_frame(&home)?;
        shell.wait_frames(&home, frame)?;
    }
    ensure!(
        !game.client.frames_within(&window, 1, NO_FRAME_WINDOW)?,
        "a game behind home received a frame callback"
    );

    foreground_game(&mut shell, "game-a")?;
    game.client.wait_frames(&window, 1)
}

#[test]
fn showing_an_unknown_game_answers_with_the_current_foreground() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    shell.wait_shell_event("game_mapped", |event| {
        *event == ShellEvent::GameMapped("game-a".to_owned())
    })?;
    let answers = |shell: &Client| {
        shell
            .state
            .shell_events
            .iter()
            .filter(|event| **event == ShellEvent::Foreground(String::new()))
            .count()
    };
    let before = answers(&shell);

    shell.shell()?.show_game("unknown".to_owned());
    shell.wait_for("the foreground to be reported", |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == ShellEvent::Foreground(String::new()))
            .count()
            > before
    })?;
    ensure!(
        answers(&shell) == before + 1
            && shell.state.shell_events.last() == Some(&ShellEvent::Foreground(String::new())),
        "the shell was told {:?}",
        shell.state.shell_events
    );

    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    shell.roundtrip()?;
    ensure!(
        shell.toplevel(&home).is_activated(),
        "home lost focus to an unknown game"
    );
    game.client.roundtrip()?;
    ensure!(
        game.client.toplevel(&window).is_suspended(),
        "a game was woken by a request for another"
    );
    Ok(())
}

#[test]
fn a_cross_fade_completes_with_no_output_left_to_draw_it() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let _home = show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "g")?;
    let _window = game.client.show(WindowSpec::opaque(GAME_A))?;

    let requested = Instant::now();
    shell.shell()?.show_game("g".to_owned());
    compositor.control_ok(&format!("disconnect {OUTPUT}"))?;
    shell.wait_shell_event("the foreground to be the game", |event| {
        *event == ShellEvent::Foreground("g".to_owned())
    })?;
    ensure!(
        requested.elapsed() >= TRANSITION,
        "the foreground was reported after {:?}, before the cross-fade ended",
        requested.elapsed()
    );
    compositor.check_alive()
}

#[test]
fn a_volume_key_goes_to_the_shell_while_a_game_has_the_focus() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    game.client.bind_keyboard()?;
    let focused = game.client.state.keyboard_events.clone();
    ensure!(
        matches!(focused[..], [.., KeyboardEvent::Enter(_)]),
        "the game has no keyboard focus: {focused:?}"
    );

    for (action, pressed) in [("down", true), ("up", false)] {
        compositor.control_ok(&format!("key {KEY_VOLUMEDOWN} {action}"))?;
        shell.wait_shell_event("the volume key", |event| {
            *event
                == ShellEvent::SystemKey {
                    key: SystemKey::VolumeDown,
                    pressed,
                }
        })?;
    }
    game.client.roundtrip()?;
    ensure!(
        game.client.state.keyboard_events == focused,
        "the game was told {:?}",
        game.client.state.keyboard_events
    );
    Ok(())
}
