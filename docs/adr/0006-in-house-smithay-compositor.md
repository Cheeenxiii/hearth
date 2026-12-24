# 0006: In-house compositor on Smithay

Status: accepted (2026-12-21). Supersedes [0002](0002-logind-session-labwc-kanshi.md). Amended by [0015](0015-text-is-a-client-surface.md): the compositor's own image is a solid fill, and it keeps the shell's last frame while no shell is bound. Amended by [0016](0016-game-host-draws-around-the-picture.md): the game under the overlay is dimmed, not blurred. Amended by [0032](0032-windows-games-through-proton.md): a game window that is not fullscreen is scaled and centred by the compositor, on black. Amended by [0056](0056-a-pointer-moved-by-the-controller.md): a program opened with a pointer shows its own cursor.

## Context
A console never shows the system: no window appearing, no black frame, no cursor, and HOME always answers. Every workaround found with labwc (transparent cursor theme, rotation applied by kanshi while the UI was already drawing, an autostart script, overlays through a desktop protocol) came from using a desktop window manager. On the Switch, a system service decides what is in the foreground, what is suspended out of focus and what HOME does; the game never does ([switchbrew, Applet Manager services](https://switchbrew.org/wiki/Applet_Manager_services)).

## Decision
Write `hearth-compositor` on [Smithay](https://github.com/Smithay/smithay). It:

- owns the outputs: reads panel orientation from the DRM connector and applies layout before accepting any client;
- assigns fixed roles: home and overlay belong to the shell; the game is an ordinary xdg-shell client placed on one or two outputs;
- composes and animates: fade between home and game, dimming and blur of the game under the overlay, direct scan-out of the game when nothing covers it;
- never draws a cursor of its own ([0056](0056-a-pointer-moved-by-the-controller.md): it shows that of a program opened with a pointer) and parses no content (images, fonts, databases), so that it does not crash;
- exposes a small private Wayland protocol to the shell only ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml)): foreground, controller actions and system keys; roles (home, overlay, notice) attached to the shell's ordinary `xdg_toplevel`s.

It has two engines: DRM/KMS with libseat and libinput, and a headless engine with virtual outputs and exact capture for tests. It is a `Type=notify` user unit with a watchdog. The logind session opened with `PAMName=` starts a user target; `hearth-compositor.service` then `hearth-shell.service` are ordered by systemd. No startup script.

## Alternatives rejected
- labwc with kanshi: display policy outside Hearth, no controlled transitions, rotation race, desktop features to neutralize one by one.
- gamescope: built around the Steam client and a single output; dual screen in v1 excludes it.
- cage: one application, no overlay, no roles.
- No compositor, one process owning the screen: a crashing core takes the screen down and standalone emulators are excluded.

## Consequences
- The compositor is the most critical component and is code to maintain. Hearth needs a fraction of a desktop compositor: no floating windows, decorations or X11; three surface roles and two outputs. Smithay supplies DRM/KMS, libinput, libseat and the Wayland protocols, and underlies COSMIC and niri.
- The headless engine is the level-2 test bench ([0005](0005-four-level-cloud-validation.md)).
- Unverified: direct scan-out and synchronization on virtio-gpu and then on a real GPU (main project risk). Session takeover through libseat from a user unit works in the VM.

## What would change it
A Smithay blocker on target hardware (DRM planes, synchronization) that COSMIC and niri have not already solved.
