//! The on-screen keyboard over a program: where it is shown, what it takes
//! from the program, and how its text gets there.

use anyhow::ensure;
use wayland_client::Proxy;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ContentHint, ContentPurpose,
};

use crate::client::text::{ENTER, TextEvent};
use crate::client::{Client, Fill, KeyboardEvent, Role, TouchEvent, Window, WindowSpec};
use crate::expected::{dimmed, opaque};
use crate::harness::Compositor;
use crate::scenario::{
    BLEND_TOLERANCE, GAME_A, Game, HOME, OVERLAY_DIM, capture_centre, connect_game,
    foreground_game, return_home, show_home, show_overlay, start_shell,
};

const OUTPUT: &str = "HDMI-A-1";
const KEYBOARD: [u8; 3] = [90, 90, 90];

/// A game in front of home on one 1920x1080 output, and its window.
fn start() -> anyhow::Result<(Compositor, Client, Game, Window)> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_keyboard()?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    game.client
        .wait_keyboard_focus(&window, "the game to get the keyboard", true)?;
    Ok((compositor, shell, game, window))
}

fn ensure_text(client: &mut Client, expected: &[TextEvent]) -> anyhow::Result<()> {
    let events = client.take_text_events()?;
    ensure!(
        events == expected,
        "received {events:?}, expected {expected:?}"
    );
    Ok(())
}

/// As `ensure_text`, for the last events: an input method may be told more than
/// once that it has no field.
fn ensure_ends(client: &mut Client, expected: &[TextEvent]) -> anyhow::Result<()> {
    let events = client.take_text_events()?;
    ensure!(
        events.ends_with(expected),
        "received {events:?}, expected {expected:?} last"
    );
    Ok(())
}

#[test]
fn only_a_program_sees_text_inputs_and_only_the_shell_types() -> anyhow::Result<()> {
    let (_compositor, shell, game, _window) = start()?;
    let program = ["zwp_text_input_manager_v3"];
    let typing = [
        "zwp_input_method_manager_v2",
        "zwp_virtual_keyboard_manager_v1",
    ];
    for (client, seen, hidden) in [
        (&shell, &typing[..], &program[..]),
        (&game.client, &program, &typing),
    ] {
        for interface in seen {
            ensure!(client.count(interface) == 1, "{interface} is not offered");
        }
        for interface in hidden {
            ensure!(client.count(interface) == 0, "{interface} is offered");
        }
    }
    Ok(())
}

#[test]
fn the_keyboard_is_over_the_program_alone() -> anyhow::Result<()> {
    let (compositor, mut shell, mut game, window) = start()?;
    let keyboard = shell.show(WindowSpec::opaque(KEYBOARD).role(Role::Keyboard))?;
    capture_centre(&compositor, OUTPUT, opaque(KEYBOARD), 0)?;
    game.client.roundtrip()?;
    let toplevel = game.client.toplevel(&window);
    ensure!(toplevel.is_activated(), "the game is no longer active");
    ensure!(!toplevel.is_suspended(), "the game is suspended");
    ensure!(
        game.client.has_keyboard_focus(&window),
        "the game lost the keyboard"
    );

    let overlay = show_overlay(&mut shell)?;
    capture_centre(
        &compositor,
        OUTPUT,
        dimmed(KEYBOARD, OVERLAY_DIM),
        BLEND_TOLERANCE,
    )?;
    shell.unmap(&overlay)?;

    return_home(&mut shell, "game-a")?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    shell.shell()?.show_game("game-a".to_owned());
    shell.roundtrip()?;
    capture_centre(&compositor, OUTPUT, opaque(KEYBOARD), 0)?;
    shell.unmap(&keyboard)?;
    capture_centre(&compositor, OUTPUT, opaque(GAME_A), 0)?;
    Ok(())
}

#[test]
fn text_and_keys_reach_the_program() -> anyhow::Result<()> {
    let (_compositor, mut shell, mut game, _window) = start()?;
    let input_method = shell.bind_input_method()?;
    let text_input = game.client.bind_text_input()?;
    ensure_text(&mut game.client, &[TextEvent::Enter])?;
    ensure_text(&mut shell, &[])?;

    text_input.enable();
    text_input.commit();
    game.client.roundtrip()?;
    ensure_text(&mut shell, &[TextEvent::Activated, TextEvent::Done(None)])?;

    shell.show(WindowSpec::new(Fill::Transparent).role(Role::Keyboard))?;
    input_method.commit_string("é".to_owned());
    input_method.commit(1);
    shell.roundtrip()?;
    ensure_text(
        &mut game.client,
        &[
            TextEvent::Committed("é".to_owned()),
            TextEvent::Done(Some(1)),
        ],
    )?;

    game.client.state.keyboard_events.clear();
    shell.type_enter()?;
    game.client.roundtrip()?;
    let keys = &game.client.state.keyboard_events;
    ensure!(
        *keys == [KeyboardEvent::Key(ENTER), KeyboardEvent::Key(ENTER)],
        "the game received {keys:?}"
    );

    // Its text input leaves with the keyboard focus, and comes back with it.
    let overlay = show_overlay(&mut shell)?;
    ensure_ends(&mut shell, &[TextEvent::Deactivated, TextEvent::Done(None)])?;
    ensure_text(&mut game.client, &[TextEvent::Leave])?;
    shell.unmap(&overlay)?;
    ensure_text(&mut game.client, &[TextEvent::Enter])?;

    text_input.enable();
    text_input.commit();
    text_input.disable();
    text_input.commit();
    game.client.roundtrip()?;
    ensure_ends(
        &mut shell,
        &[
            TextEvent::Activated,
            TextEvent::Done(None),
            TextEvent::Deactivated,
            TextEvent::Done(None),
        ],
    )
}

#[test]
fn a_field_described_wrongly_is_a_field() -> anyhow::Result<()> {
    let (compositor, mut shell, mut game, _window) = start()?;
    shell.bind_input_method()?;
    let text_input = game.client.bind_text_input()?;
    text_input.enable();
    text_input.set_content_type(
        ContentHint::from_bits_retain(1 << 31),
        ContentPurpose::Password,
    );
    text_input.set_cursor_rectangle(0, 0, -1, -1);
    text_input.commit();
    game.client.roundtrip()?;
    ensure_text(&mut shell, &[TextEvent::Activated, TextEvent::Done(None)])?;
    compositor.check_alive()
}

#[test]
fn a_finger_beside_the_keys_reaches_the_program() -> anyhow::Result<()> {
    let (compositor, mut shell, mut game, window) = start()?;
    compositor.control_ok(&format!("touchscreen {OUTPUT}"))?;
    shell.bind_touch()?;
    game.client.bind_touch()?;
    let keyboard = shell.show(WindowSpec::new(Fill::Transparent).role(Role::Keyboard))?;
    shell.set_input_region(&keyboard, (0, 540, 1920, 540))?;

    compositor.control_ok(&format!("touch {OUTPUT} down 0 0.5 0.75"))?;
    compositor.control_ok(&format!("touch {OUTPUT} down 1 0.5 0.25"))?;
    for (client, surface, id, y) in [
        (&mut shell, &keyboard.surface, 0, 810.0),
        (&mut game.client, &window.surface, 1, 270.0),
    ] {
        let events = client.take_touch_events()?;
        let expected = [
            TouchEvent::Down {
                surface: surface.id(),
                id,
                x: 960.0,
                y,
            },
            TouchEvent::Frame,
        ];
        ensure!(events == expected, "received {events:?}");
    }

    // The finger on the keys is lost with them, and does not press the game.
    shell.unmap(&keyboard)?;
    ensure!(shell.take_touch_events()? == [TouchEvent::Cancel]);
    ensure!(game.client.take_touch_events()?.is_empty());
    Ok(())
}
