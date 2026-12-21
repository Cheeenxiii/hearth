//! Keyboard focus, observed through `wl_keyboard.enter` and `leave`.

use anyhow::ensure;

use crate::client::{Client, WindowSpec};
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, connect_game, foreground_game, return_home, show_home, show_overlay, start_shell,
};

const OUTPUT: &str = "HDMI-A-1";

#[test]
fn keyboard_focus_follows_home_the_game_and_the_overlay() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_keyboard()?;
    let home = show_home(&mut shell)?;
    shell.wait_keyboard_focus(&home, "home to get the keyboard", true)?;

    let untrusted = shell.create_game_socket(Some("org.example"), Some("foreign"))?;
    let mut stranger = Client::connect_to(untrusted.path())?;
    stranger.bind_keyboard()?;
    stranger.show(WindowSpec::opaque(GAME_A))?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_keyboard()?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    game.client.roundtrip()?;
    ensure!(
        !game.client.has_keyboard_focus(&window),
        "a game behind home has the keyboard"
    );

    foreground_game(&mut shell, "game-a")?;
    game.client
        .wait_keyboard_focus(&window, "the keyboard to arrive on window", true)?;
    shell.wait_keyboard_focus(&home, "the keyboard to leave home", false)?;

    let overlay = show_overlay(&mut shell)?;
    shell.wait_keyboard_focus(&overlay, "the keyboard to arrive on overlay", true)?;
    game.client
        .wait_keyboard_focus(&window, "the keyboard to leave window", false)?;

    shell.unmap(&overlay)?;
    game.client
        .wait_keyboard_focus(&window, "the keyboard to arrive on window", true)?;

    return_home(&mut shell, "game-a")?;
    shell.wait_keyboard_focus(&home, "the keyboard to arrive on home", true)?;
    game.client
        .wait_keyboard_focus(&window, "the keyboard to leave window", false)?;

    stranger.roundtrip()?;
    ensure!(
        stranger.state.keyboard_events.is_empty(),
        "an untrusted client received {:?}",
        stranger.state.keyboard_events
    );
    Ok(())
}
