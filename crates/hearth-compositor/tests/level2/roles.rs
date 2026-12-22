//! Which toplevels are shown: only the shell's windows that have a role, and
//! games that connected through the shell's security context.

use anyhow::ensure;
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;

use crate::client::{Client, ShellEvent, WindowSpec};
use crate::expected::dimmed;
use crate::harness::Compositor;
use crate::scenario::{
    BLEND_TOLERANCE, GAME_A, GAME_ENGINE, HOME, OVERLAY_DIM, capture_centre, connect_game,
    ensure_no_game_mapped, show_home, show_overlay, start_shell,
};

const OUTPUT: &str = "HDMI-A-1";

#[test]
fn a_shell_toplevel_without_a_role_is_not_shown() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    shell.show(WindowSpec::opaque(GAME_A))?;

    // The overlay's dimming settles only after the roleless window was
    // committed: if that window were shown over home, it would show here.
    show_overlay(&mut shell)?;
    capture_centre(
        &compositor,
        OUTPUT,
        dimmed(HOME, OVERLAY_DIM),
        BLEND_TOLERANCE,
    )?;
    Ok(())
}

#[test]
fn a_state_request_that_changes_nothing_is_answered_once() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    let requests: [fn(&XdgToplevel); 4] = [
        |toplevel| toplevel.set_fullscreen(None),
        XdgToplevel::unset_fullscreen,
        XdgToplevel::set_maximized,
        XdgToplevel::unset_maximized,
    ];
    for (index, request) in requests.iter().enumerate() {
        let before = shell.toplevel(&home).configures;
        request(&home.toplevel);
        shell.roundtrip()?;
        let after = shell.toplevel(&home);
        ensure!(
            after.configures == before + 1,
            "{} configures answer request {index}",
            after.configures - before
        );
        ensure!(after.is_fullscreen(), "the toplevel left fullscreen");
    }
    Ok(())
}

#[test]
fn untrusted_clients_are_never_shown() -> anyhow::Result<()> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let foreign_engine = shell.create_game_socket(Some("org.example"), Some("foreign"))?;
    let no_instance = shell.create_game_socket(Some(GAME_ENGINE), None)?;
    let no_engine = shell.create_game_socket(None, Some("anonymous"))?;
    let mut clients = Vec::new();
    for socket in [&foreign_engine, &no_instance, &no_engine] {
        let mut client = Client::connect_to(socket.path())?;
        for interface in ["hearth_shell_v1", "hearth_game_v1"] {
            ensure!(
                client.count(interface) == 0,
                "an untrusted client sees {interface}"
            );
        }
        client.show(WindowSpec::opaque(GAME_A))?;
        clients.push(client);
    }

    show_overlay(&mut shell)?;
    capture_centre(
        &compositor,
        OUTPUT,
        dimmed(HOME, OVERLAY_DIM),
        BLEND_TOLERANCE,
    )?;
    ensure_no_game_mapped(&shell)?;

    let mut trusted = connect_game(&mut shell, "trusted")?;
    trusted.client.show(WindowSpec::opaque(GAME_A))?;
    shell.wait_shell_event("the trusted game to map", |event| {
        *event == ShellEvent::GameMapped("trusted".to_owned())
    })
}
