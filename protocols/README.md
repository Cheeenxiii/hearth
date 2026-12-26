# Interfaces between components

Hearth's processes talk through the interfaces in this directory. Each has
one provider; every change to one is reviewed as an interface change. All
binaries of an image ship together, so there is no version negotiation: a
version number changes only when an interface is replaced, and contract
tests on both sides keep provider and consumers in agreement. The exception
is `remote-play.md`, whose two ends can be of different releases.

| Interface | Provider | Consumers | Transport | Milestone |
|---|---|---|---|---|
| [`wayland/hearth-shell-v1.xml`](wayland/hearth-shell-v1.xml) | `hearth-compositor` | `hearth-shell` | Wayland, clients outside any security context | One game |
| [`wayland/hearth-game-v1.xml`](wayland/hearth-game-v1.xml) | `hearth-compositor` | engines | Wayland, security-context clients only | Breadth and dual screen |
| [`wayland/hearth-capture-v1.xml`](wayland/hearth-capture-v1.xml) | `hearth-compositor` | programs that send or keep the picture of the game, through `hearth-capture` | Wayland, a socket of its own | Play on another screen |
| [`dbus/org.hearth.Game1.xml`](dbus/org.hearth.Game1.xml) | engine (`hearth-emu`) | `hearth-shell` | peer-to-peer D-Bus on a per-unit socket | One game |
| [`engine-manifest.md`](engine-manifest.md) | image (`/usr/share/hearth/engines/`) | `hearth-shell` | files, systemd units | One game |
| [`recipe.md`](recipe.md) | authors of recipes | `hearth-library` | `.hearth-recipe` files | Developer mode and polish |
| [`recipe-index.md`](recipe-index.md) | publishers of recipes | `hearth-recipe` | `index.toml` files | Developer mode and polish |
| [`engine-input.md`](engine-input.md) | InputPlumber, configured by the image; `hearth-compositor` for touch | engines | evdev, Wayland (`wl_touch`) | One game |
| [`remote-play.md`](remote-play.md) | `hearth-stream`, in the console that runs the game | the page of a browser, another Hearth | WebRTC on the local network | Play on another screen |
| [`remote-pad.md`](remote-pad.md) | `hearth-remote-pad` | the service that receives the controllers of other devices | `AF_UNIX`, `SOCK_SEQPACKET` | Play on another screen |

Standard interfaces used instead of private ones:

- `xdg_toplevel` for every window, shell and game; `hearth_shell_v1.set_role`
  only labels the shell's toplevels. With Qt Quick, the shell
  (`crates/hearth-shell/cpp/shell_host.cpp`) sends it for the window's first
  surface right after `QWindow::create()`, since Qt creates that surface in
  the platform window's constructor and emits `wlSurfaceCreated` before any
  handler can be connected, then from a direct-connected handler of
  `QtWaylandClient::QWaylandWindow::wlSurfaceCreated` (Qt private API) for
  every surface Qt creates when a hidden window is shown again. In Qt 6.8.3
  that signal is emitted from `initializeWlSurface()`, before `initWindow()`
  creates the `xdg_toplevel` and commits. Verified with Qt 6.8.3 against a
  stand-in `hearth_shell_v1` in Weston (each role arrives before the
  surface's first buffer, including after hide and show); unverified against
  `hearth-compositor`.
- `ext-image-copy-capture-v1` for the pictures of the open game;
  `hearth_capture_v1` only creates its sources.
- `wp_security_context_v1` to tell game connections from the shell's.
- `org.freedesktop.systemd1` for game units, freezing and stopping.
- InputPlumber's D-Bus API on the system bus, used by the compositor only
  ([ADR 0011](../docs/adr/0011-input-focus-in-the-compositor.md)).

Compositor obligations that follow from these contracts:

- A client's security context is recorded when it connects; globals check it
  in `can_view`. Clients whose context lacks sandbox engine `org.hearth` or
  an instance id get no `hearth_game_v1`, and their toplevels are not shown.
- A game that is not the foreground receives no frame callbacks and no
  focus, and its toplevels carry the `suspended` state. A frozen game reads
  nothing, so the compositor sends it only what it cannot avoid (configure
  and `wl_output` events). That traffic grows only with foreground changes
  and output hot-plugs, which the kernel socket buffer absorbs, so the
  Wayland server's buffer limit is not raised.
