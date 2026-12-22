//! Level 2: the real compositor binary on virtual outputs, in the
//! container. Each scenario starts its own compositor.

mod client;
mod controller;
mod controllers;
mod debug_report;
mod displays;
mod expected;
mod focus;
mod foreground;
mod harness;
mod output_levels;
mod primary;
mod protocol_errors;
mod protocols;
mod retained_frames;
mod roles;
mod scenario;
mod screens;
mod surface_outputs;

use std::os::unix::process::ExitStatusExt;
use std::time::Duration;

use anyhow::ensure;
use rustix::process::Signal;
use wayland_client::protocol::wl_output::Transform;
use wayland_client::protocol::wl_seat::Capability;

use crate::client::{Client, GlobalEvent, Role, WindowSpec};
use crate::expected::Orientation;
use crate::harness::{Compositor, SOCKET_NAME, Supervision};

/// Starts one output and checks the logged size and the capture.
fn single_output(name: &str, mode: (u32, u32), orientation: Orientation) -> anyhow::Result<()> {
    let spec = format!("{name}:{}x{}:{}", mode.0, mode.1, orientation.spelling());
    let compositor = Compositor::start(&[&spec])?;
    let logged = compositor.wait_first_frame(name)?;
    ensure!(
        logged == orientation.logical_size(mode),
        "{name} logged {logged:?}, expected {:?}",
        orientation.logical_size(mode)
    );
    let frame = compositor.capture(name)?;
    ensure!(
        (frame.width, frame.height) == mode,
        "capture is {}x{}, the panel is {}x{}",
        frame.width,
        frame.height,
        mode.0,
        mode.1
    );
    frame.check(expected::compositor_image)
}

#[test]
fn deck_panel_is_rotated_before_the_first_frame() -> anyhow::Result<()> {
    single_output("eDP-1", (800, 1280), Orientation::RightSideUp)
}

#[test]
fn every_panel_orientation_is_announced_before_the_first_frame() -> anyhow::Result<()> {
    for orientation in Orientation::ALL {
        single_output("eDP-1", (800, 1280), orientation)?;
    }
    Ok(())
}

#[test]
fn a_client_is_upright_on_every_panel_orientation() -> anyhow::Result<()> {
    const HOME: [u8; 3] = [40, 120, 200];
    const MARK: [u8; 3] = [230, 160, 60];
    let mode = (800, 1280);
    for orientation in Orientation::ALL {
        let spec = format!("eDP-1:{}x{}:{}", mode.0, mode.1, orientation.spelling());
        let compositor = Compositor::start(&[&spec])?;
        compositor.wait_first_frame("eDP-1")?;
        let mut client = Client::connect(compositor.runtime_dir())?;
        client.bind_shell()?;
        let window = client.show(WindowSpec::opaque(HOME).role(Role::Home))?;
        let (width, _) = orientation.logical_size(mode);
        let mark = expected::Rect {
            x: width / 2,
            y: 0,
            w: width / 4,
            h: 80,
        };
        client.add_subsurface(
            &window,
            (mark.x as i32, mark.y as i32, mark.w as i32, mark.h as i32),
            MARK,
        )?;
        let on_panel = orientation.to_panel(mark, mode);
        compositor
            .capture_until("eDP-1", |f| {
                f.pixel(on_panel.x, on_panel.y) == expected::opaque(MARK)
            })?
            .check(|x, y| expected::opaque(if on_panel.contains(x, y) { MARK } else { HOME }))?;
    }
    Ok(())
}

#[test]
fn tv_1080p() -> anyhow::Result<()> {
    single_output("HDMI-A-1", (1920, 1080), Orientation::Normal)
}

#[test]
fn hd_720p() -> anyhow::Result<()> {
    single_output("HDMI-A-1", (1280, 720), Orientation::Normal)
}

#[test]
fn dual_output() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["eDP-1:800x1280:right-side-up", "HDMI-A-1:1920x1080"])?;
    ensure!(compositor.wait_first_frame("eDP-1")? == (1280, 800));
    ensure!(compositor.wait_first_frame("HDMI-A-1")? == (1920, 1080));
    compositor
        .capture("eDP-1")?
        .check(expected::compositor_image)?;
    compositor
        .capture("HDMI-A-1")?
        .check(expected::compositor_image)
}

#[test]
fn hotplug() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["eDP-1:800x1280:right-side-up"])?;
    compositor.wait_first_frame("eDP-1")?;
    compositor.control_ok("connect HDMI-A-1:1920x1080")?;
    ensure!(compositor.wait_first_frame("HDMI-A-1")? == (1920, 1080));
    compositor
        .capture("HDMI-A-1")?
        .check(expected::compositor_image)?;
    let reply = compositor.control("connect HDMI-A-1:1280x720")?;
    ensure!(
        reply.starts_with("error "),
        "connecting a connected output replied `{reply}`"
    );
    Ok(())
}

#[test]
fn hot_unplug() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.wait_first_frame("DP-1")?;

    compositor.control_ok("disconnect HDMI-A-1")?;
    compositor.check_alive()?;
    compositor
        .capture("DP-1")?
        .check(expected::compositor_image)?;
    let reply = compositor.control("capture HDMI-A-1 /dev/null")?;
    ensure!(
        reply.starts_with("error "),
        "capturing an unplugged output replied `{reply}`"
    );
    let reply = compositor.control("disconnect HDMI-A-1")?;
    ensure!(
        reply.starts_with("error "),
        "unplugging twice replied `{reply}`"
    );

    compositor.control_ok("disconnect DP-1")?;
    compositor.control_ok("connect DP-1:1280x720")?;
    compositor.check_alive()?;
    compositor.wait_nth_first_frame("DP-1", 2)?;
    compositor
        .capture("DP-1")?
        .check(expected::compositor_image)
}

#[test]
fn external_sigabrt_kills_the_compositor() -> anyhow::Result<()> {
    let mut compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.signal(Signal::ABORT)?;
    let status = compositor.wait_exit()?;
    ensure!(
        status.signal() == Some(Signal::ABORT.as_raw()),
        "the compositor ended with {status}, expected SIGABRT"
    );
    ensure!(
        compositor
            .log()?
            .contains("first-frame output=HDMI-A-1 1920x1080")
    );
    Ok(())
}

#[test]
fn sigterm_stops_cleanly() -> anyhow::Result<()> {
    let mut compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame("HDMI-A-1")?;
    compositor.signal(Signal::TERM)?;
    let status = compositor.wait_exit()?;
    ensure!(status.success(), "the compositor ended with {status}");
    Ok(())
}

#[test]
fn clients_see_the_globals_and_a_seat_without_pointer() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["eDP-1:800x1280:right-side-up", "HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame("eDP-1")?;
    compositor.wait_first_frame("HDMI-A-1")?;
    let mut client = Client::connect(compositor.runtime_dir())?;
    for interface in [
        "wl_compositor",
        "wl_subcompositor",
        "wl_shm",
        "xdg_wm_base",
        "zxdg_output_manager_v1",
        "wl_seat",
    ] {
        ensure!(
            client.count(interface) == 1,
            "{interface} is advertised {} times",
            client.count(interface)
        );
    }
    ensure!(
        client.count("wl_output") == 2,
        "{} wl_output globals for two outputs",
        client.count("wl_output")
    );
    ensure!(client.seat_capabilities()? == Capability::Keyboard);

    compositor.control_ok("disconnect HDMI-A-1")?;
    client.roundtrip()?;
    ensure!(
        client.state.global_events == [GlobalEvent::Removed],
        "the client saw {:?} after one unplug",
        client.state.global_events
    );
    ensure!(
        client.count("wl_output") == 1,
        "{} wl_output globals left after the unplug",
        client.count("wl_output")
    );
    compositor.check_alive()
}

#[test]
fn clients_see_the_deck_panel_rotated() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["eDP-1:800x1280:right-side-up"])?;
    compositor.wait_first_frame("eDP-1")?;
    let outputs = Client::connect(compositor.runtime_dir())?.bind_outputs()?;
    let [output] = outputs.as_slice() else {
        anyhow::bail!("expected one wl_output, got {outputs:?}");
    };
    ensure!(
        output.transform == Some(Transform::_270),
        "eDP-1 announces {output:?}"
    );
    ensure!(
        output.current_mode == Some((800, 1280)),
        "eDP-1 announces {output:?}"
    );
    Ok(())
}

#[test]
fn systemd_notify_protocol() -> anyhow::Result<()> {
    const WATCHDOG: Duration = Duration::from_secs(1);
    let mut compositor = Compositor::start_with(
        &["eDP-1:800x1280:right-side-up", "HDMI-A-1:1920x1080"],
        Supervision::Notify {
            watchdog: Some(WATCHDOG),
        },
    )?;
    compositor.wait_notification("READY=1")?;
    let log = compositor.log()?;
    for line in [
        "first-frame output=eDP-1 1280x800",
        "first-frame output=HDMI-A-1 1920x1080",
    ] {
        ensure!(
            log.contains(line),
            "READY=1 came before `{line}`; log:\n{log}"
        );
    }
    ensure!(
        compositor.runtime_dir().join(SOCKET_NAME).exists(),
        "READY=1 came before the Wayland socket"
    );

    let silence = compositor.longest_silence("WATCHDOG=1", 3 * WATCHDOG)?;
    ensure!(
        silence < WATCHDOG,
        "no watchdog ping for {silence:?}, for a timeout of {WATCHDOG:?}"
    );

    compositor.signal(Signal::TERM)?;
    compositor.wait_notification("STOPPING=1")?;
    let status = compositor.wait_exit()?;
    ensure!(status.success(), "the compositor ended with {status}");
    Ok(())
}

#[test]
fn fullscreen_client_covers_the_rotated_panel() -> anyhow::Result<()> {
    const CLIENT: [u8; 3] = [40, 120, 200];
    let compositor = Compositor::start(&["eDP-1:800x1280:right-side-up"])?;
    compositor.wait_first_frame("eDP-1")?;
    let mut client = Client::connect(compositor.runtime_dir())?;
    client.bind_shell()?;
    let window = client.show(WindowSpec::opaque(CLIENT).role(Role::Home))?;
    let toplevel = client.toplevel(&window);
    ensure!(toplevel.is_fullscreen(), "the toplevel is not fullscreen");
    ensure!(
        toplevel.size == (1280, 800),
        "the toplevel is {:?}",
        toplevel.size
    );

    let expected = expected::opaque(CLIENT);
    let frame = compositor.capture_until("eDP-1", |f| f.pixel(0, 0) == expected)?;
    ensure!((frame.width, frame.height) == (800, 1280));
    frame.check(|_, _| expected)?;

    client.destroy_window(window)?;
    compositor
        .capture_until("eDP-1", |f| f.pixel(0, 0) == expected::BG_BASE)?
        .check(expected::compositor_image)
}
