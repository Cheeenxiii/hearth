//! What the shell is told of the player's activity, the apps that keep the
//! console awake, and the input a dimmed picture keeps from a game.

use anyhow::ensure;

use crate::client::{Client, ShellEvent, SystemKey, WindowSpec};
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, connect_app, connect_game, foreground_game, return_home, show_home, show_overlay,
    start_shell,
};

const OUTPUT: &str = "HDMI-A-1";
const INHIBIT: &str = "zwp_idle_inhibit_manager_v1";
const NOTIFY: &str = "ext_idle_notifier_v1";

const KEY_VOLUMEDOWN: u32 = 114;
const KEY_POWER: u32 = 116;

/// The delay after which the shell of these scenarios learns that no input
/// comes.
const IDLE_MS: u32 = 200;

fn start() -> anyhow::Result<(Compositor, Client)> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    compositor.control_ok(&format!("touchscreen {OUTPUT}"))?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    Ok((compositor, shell))
}

fn wait_plays(shell: &mut Client, what: &str, plays: bool) -> anyhow::Result<()> {
    shell.wait_for(what, |state| state.app_plays == plays)
}

#[test]
fn the_shell_learns_when_nobody_gives_an_input() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    shell.notify_idle(IDLE_MS)?;
    shell.wait_for("the player to be idle", |state| state.is_idle)?;
    compositor.control_ok(&format!("touch {OUTPUT} down 0 0.5 0.5"))?;
    shell.wait_for("the player to be back", |state| !state.is_idle)?;
    shell.wait_for("the player to be idle again", |state| state.is_idle)?;

    // The power key turns a dimmed screen off, and must not light it first.
    for action in ["down", "up"] {
        compositor.control_ok(&format!("key {KEY_POWER} {action}"))?;
        shell.wait_shell_event("the power key", |event| {
            *event
                == ShellEvent::SystemKey {
                    key: SystemKey::Power,
                    pressed: action == "down",
                }
        })?;
        shell.roundtrip()?;
        ensure!(shell.state.is_idle, "the power key {action} is activity");
    }
    compositor.control_ok(&format!("key {KEY_VOLUMEDOWN} down"))?;
    shell.wait_for("a volume key to count", |state| !state.is_idle)
}

#[test]
fn an_inhibitor_counts_while_its_surface_has_a_picture() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    let mut app = connect_app(&mut shell, "app")?;
    let window = app.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "app")?;

    // A player of films shows them in a surface of its own.
    let video = app.client.create_surface();
    app.client.inhibit_idle(&video)?;
    shell.roundtrip()?;
    ensure!(!shell.state.app_plays, "a surface without a picture counts");
    let video = app
        .client
        .attach_subsurface(video, &window, (0, 0, 64, 64), GAME_A)?;
    wait_plays(&mut shell, "the film to start", true)?;
    video.surface.attach(None, 0, 0);
    video.surface.commit();
    window.surface.commit();
    app.client.roundtrip()?;
    wait_plays(&mut shell, "the film to be hidden", false)?;

    let first = app.client.inhibit_idle(&window.surface)?;
    let second = app.client.inhibit_idle(&window.surface)?;
    wait_plays(&mut shell, "the window to play", true)?;
    first.destroy();
    app.client.roundtrip()?;
    shell.roundtrip()?;
    ensure!(
        shell.state.app_plays,
        "the other inhibitor stopped counting"
    );

    drop(shell);
    compositor.wait_log("shell gone")?;
    let mut restarted = start_shell(&compositor)?;
    wait_plays(&mut restarted, "a new shell to be told", true)?;
    app.client.unmap(&window)?;
    wait_plays(&mut restarted, "the window to be gone", false)?;
    second.destroy();
    app.client.roundtrip()
}

#[test]
fn an_app_plays_while_it_is_in_front_of_a_lit_picture() -> anyhow::Result<()> {
    let (_compositor, mut shell) = start()?;
    let mut app = connect_app(&mut shell, "app")?;
    let window = app.client.show(WindowSpec::opaque(GAME_A))?;
    let inhibitor = app.client.inhibit_idle(&window.surface)?;
    shell.roundtrip()?;
    ensure!(!shell.state.app_plays, "an app behind home counts");

    foreground_game(&mut shell, "app")?;
    wait_plays(&mut shell, "the app to play", true)?;
    let overlay = show_overlay(&mut shell)?;
    shell.roundtrip()?;
    ensure!(shell.state.app_plays, "an app under an overlay stopped");
    shell.unmap(&overlay)?;

    return_home(&mut shell, "app")?;
    wait_plays(&mut shell, "home to be in front", false)?;
    foreground_game(&mut shell, "app")?;
    wait_plays(&mut shell, "the app to play again", true)?;
    inhibitor.destroy();
    app.client.roundtrip()?;
    wait_plays(&mut shell, "the film to be over", false)?;

    // An app does not light a dimmed picture.
    shell.set_output_level(OUTPUT, 0.4, 0)?;
    app.client.inhibit_idle(&window.surface)?;
    shell.roundtrip()?;
    ensure!(
        !shell.state.app_plays,
        "an app behind a dimmed picture counts"
    );
    shell.set_output_level(OUTPUT, 1.0, 0)?;
    wait_plays(&mut shell, "the player to be back", true)?;

    // An app that dies holds nothing.
    drop(app);
    wait_plays(&mut shell, "the app to be gone", false)
}

#[test]
fn only_apps_can_keep_the_console_awake() -> anyhow::Result<()> {
    let (_compositor, mut shell) = start()?;
    let game = connect_game(&mut shell, "game")?;
    let app = connect_app(&mut shell, "app")?;
    for (who, client, inhibit, notify) in [
        ("the shell", &shell, 0, 1),
        ("a game", &game.client, 0, 0),
        ("an app", &app.client, 1, 0),
    ] {
        ensure!(client.count(INHIBIT) == inhibit, "{who} and {INHIBIT}");
        ensure!(client.count(NOTIFY) == notify, "{who} and {NOTIFY}");
    }
    Ok(())
}

#[test]
fn a_dimmed_picture_keeps_input_from_the_program_in_front() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    let mut app = connect_app(&mut shell, "app")?;
    app.client.bind_keyboard()?;
    app.client.bind_touch()?;
    let window = app.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "app")?;
    app.client
        .wait_keyboard_focus(&window, "the keyboard to come", true)?;

    let touches = |app: &mut Client| -> anyhow::Result<usize> {
        for action in ["down 0 0.5 0.5", "up 0"] {
            compositor.control_ok(&format!("touch {OUTPUT} {action}"))?;
        }
        Ok(app.take_touch_events()?.len())
    };
    ensure!(touches(&mut app.client)? > 0, "the app gets no touch");

    shell.set_output_level(OUTPUT, 0.4, 0)?;
    app.client
        .wait_keyboard_focus(&window, "the keyboard to leave", false)?;
    ensure!(touches(&mut app.client)? == 0, "a dimmed app gets a touch");

    shell.set_output_level(OUTPUT, 1.0, 0)?;
    app.client
        .wait_keyboard_focus(&window, "the keyboard to return", true)?;
    ensure!(touches(&mut app.client)? > 0, "the app gets no touch again");
    Ok(())
}
