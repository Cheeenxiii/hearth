# 0032: Windows games run in Wine, drawn straight on the compositor

Status: accepted (2026-12-22). Amends [0006](0006-in-house-smithay-compositor.md) and [0016](0016-game-host-draws-around-the-picture.md): the compositor scales and centres a game's window that is not fullscreen, and puts black behind it.

## Context
PC games come next: Windows games without DRM, offline and with a controller ([ARCHITECTURE.md](../../ARCHITECTURE.md#milestones)). The player must see a game, never Windows. A prototype outside the product code settled two questions: how a Windows game reaches the compositor, and whether the image ships Wine or Proton.

It ran without a network, on the headless compositor with a software Vulkan driver, with Wine 11.23, Xwayland and gamescope 3.17.2 from the image's Arch snapshot and Proton-CachyOS 11.0. It used a test program and the opening screens of three free games: OpenTTD, Neverball (32-bit) and Hedgewars. No game was played through, and nothing below was seen on a real GPU.

| Path | Result |
|---|---|
| Wine's Wayland driver, the compositor before this record | No window: the driver requires `wp_viewporter` |
| The same with `wp_viewporter` | Fullscreen games are right; a dialog is stretched over the whole screen |
| The same with the decision below | Windowed games, splash screens, dialogs and popups are right |
| Xwayland, one X screen for the whole game | A small window is not enlarged, a 4:3 display mode is stretched to 16:9, typed text is wrong |
| gamescope | Stops at start on a software Vulkan driver, so not evaluated |

## Decision
- **Wine draws on the compositor through its own Wayland driver**, with no X server and no second compositor.
- **The image ships Wine, DXVK and vkd3d-proton**, not Proton.
- **The client says what a window is; the compositor never guesses.** For the windows of games:
  - A window that asks for fullscreen has the size of its place, as before.
  - One that does not keeps its own size. The compositor enlarges or reduces it to its place, its shape kept, with the filter it already uses for a frame of another size.
  - A window with a parent (`xdg_toplevel.set_parent`) is a dialog: centred over its main window, at that window's scale, and above it. A window without one is a main window, whatever the order in which windows appear.
  - Whatever a game leaves uncovered or transparent is black.
- **Every window is told that the compositor decorates it** (`xdg-decoration`, always server-side), and Hearth draws no decoration.
- **Two patches to Wine's Wayland driver**, which make it speak these two protocols as other toolkits do: it negotiates `xdg-decoration` and leaves out the title bar only when the compositor takes charge of it, and it sends the parent of an owned window. Neither names Hearth or depends on it. They are dropped when Wine does the same.
- **`hearth-emu` is unchanged.** It is fullscreen, and draws its bars itself. "Picture", "Around the picture" and "Fill the screen" do not apply to PC games.

### What the engine's own record decides
This record covers the picture and the choice of Wine. The engine that starts Windows games needs its own record before it ships. The prototype gives it these facts:

- **Pause.** Freezing the control group stops all nine Wine processes in under 2 ms, with no processor time used while frozen, and the game goes on afterwards. Wine cannot stop a game inside `Pause()`, so the record must say what makes a save durable and what [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) and [0013](0013-game-saves.md) promise.
- **End of a game.** Wine's background processes outlive the game and keep Wayland connections, and a launcher may end before its game does. The record must define the end of a game and map it to the exit statuses of the [engine manifest](../../protocols/engine-manifest.md).
- **Environment.** A Windows environment is 382 MiB. One whose `windows`, `Program Files` and `ProgramData` link to a shared read-only copy is 3 MiB and starts, with Wine's own update of the environment turned off. Games write to these directories and installers write everywhere, so the layers for the system, the game and the player, and what an update or a rollback of Wine does to them, are to be decided.
- **Installers.** Two NSIS installers ran with no window, in a complete writable environment. Inno Setup (GOG) and MSI are untested.
- **Keyboard.** Wine reads `wl_keyboard`, which engine input forbids to engines, and enables text input whenever a window takes focus. The [on-screen keyboard](../design/README.md) must open on request in PC games.
- **Controllers.** Wine reads them through SDL. With `SDL_JOYSTICK_DISABLE_UDEV=1`, SDL follows `/dev/input` with inotify, as engine input asks, and controllers that came and went during a game were followed; without it, a second one was not seen. The controllers were synthetic, without InputPlumber or the sandbox.
- **Connections.** Each Wine process opens its own Wayland connection, where the manifest allows an engine one, and the compositor reports the game gone when the last one closes. The record must say who notices a lost connection.
- **Vibration.** Wine drives it alone, so the "Vibration" setting needs a way in.
- **Buttons of dialogs.** Nothing presses them with a controller yet; the way out is HOME, then closing the game.

### Size
An upper estimate, compressed as in the image (erofs, zstd). Wine, DXVK and vkd3d-proton are decided; the engine's record settles the rest.

| Component | Size | Licence |
|---|---|---|
| Wine | 146 MiB | LGPL-2.1-or-later |
| wine-mono, for .NET games | 87 MiB | GPL-2.0-or-later, LGPL-2.1, MPL-1.1 |
| wine-gecko, for HTML views | 101 MiB | MPL-2.0 |
| DXVK and vkd3d-proton | 24 MiB | zlib, LGPL-2.1 |
| Video and audio codecs | 28 MiB | to list before they ship |
| Prepared environment | 127 MiB | as Wine |
| **Total** | **513 MiB** | |

Vulkan drivers and the few libraries of Wine that the image lacks come on top; those for AMD and Intel are about 62 MiB before compression. `/usr` took 2 GiB before compression at the end of M1, and [0027](0027-verified-system-in-two-slots.md) reconsiders its slots near 6 GiB. Wine runs 32-bit games without 32-bit Linux libraries.

## Alternatives rejected
- **Xwayland.** With one X screen for the whole game, the compositor cannot tell a small game from its dialog. With one window per X window, it would have to be an X11 window manager, which 0006 excludes.
- **gamescope**: excluded by 0006 for its single output. It is a second compositor, and starts Xwayland itself.
- **Proton**: made to run inside Steam's runtime, with Steam components Hearth has no use for, for 582 MiB. It showed the same picture as Wine, except for one popup that did not appear and was not investigated. Its fixes for single games are its one advantage.
- **Every window fullscreen**, as before this record: dialogs and splash screens are stretched.
- **Taking a window opened over another for a dialog**: a game that opens while its splash screen is still there would be shown tiny. The prototype did this first.
- **Asking the engine to draw its own black around the picture**, as 0016 does: Wine draws windows, not screens.
- **Wine's virtual desktop**: it does not contain the windows with the Wayland driver.

## Consequences
- Hearth builds Wine and carries the two patches across versions.
- A window that is not fullscreen is composed instead of being handed to a display plane, unless the plane can scale it. A fullscreen game can still use one.
- During the cross-fade with home, black behind a windowed game is blended under its picture, so the picture is slightly darker halfway through the 250 ms.
- A game that needs a mouse is not playable: the seat has no pointer.
- When a game asks for a smaller display mode, a program that draws with GDI shows a white strip at its right. Direct3D 11 is right. This is a defect of Wine, the same in Proton-CachyOS.
- Unverified: any real GPU, so speed, tearing and direct scan-out; `xdg_toplevel.set_maximized` from a game; Direct3D 12, never run; commercial games; Wine inside the real game sandbox; a change of output during a PC game.

## What would change it
Wine's Wayland driver failing on real hardware where its X11 driver does not, or games that only Proton's fixes make playable.
