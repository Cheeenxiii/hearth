# 0032: Windows games run in Proton, drawn straight on the compositor

Status: accepted (2026-12-22). Amends [0006](0006-in-house-smithay-compositor.md) and [0016](0016-game-host-draws-around-the-picture.md): the compositor scales and centres a game's window that is not fullscreen, and puts black behind it. For the size of display a game is shown, amended by [0048](0048-what-a-machine-can-run.md), and for the pointer by [0056](0056-a-pointer-moved-by-the-controller.md).

## Context
PC games come next: Windows games without DRM, offline and with a controller ([ARCHITECTURE.md](../../ARCHITECTURE.md#milestones)). The player must see a game, never Windows. A prototype outside the product code settled two questions: how a Windows game reaches the compositor, and which engine the image ships.

It ran without a network, on the headless compositor with a software Vulkan driver, with Wine 11.23, Xwayland and gamescope 3.17.2 from the image's Arch snapshot and Proton-CachyOS 11.0. It used a test program and the opening screens of three free games: OpenTTD, Neverball (32-bit) and Hedgewars. No game was played through, and nothing below was seen on a real GPU.

| Path | Result |
|---|---|
| Wine 11.23 and its Wayland driver, the compositor before this record | No window: the driver requires `wp_viewporter` |
| The same with `wp_viewporter` | Fullscreen games are right; a dialog is stretched over the whole screen |
| The same with the decision below | Windowed games, splash screens, dialogs and popups are right, with two patches to Wine |
| Proton-CachyOS as released, the compositor with the decision below | Windowed games, splash screens, dialogs and popups are right |
| Xwayland, one X screen for the whole game | A small window is not enlarged, a 4:3 display mode is stretched to 16:9, typed text is wrong |
| gamescope | Stops at start on a software Vulkan driver, so not evaluated |

Proton is Wine with patches and libraries for commercial games, and fixes for single ones. Its builds differ in what they expect around them:

| Build | Outside Steam | Wayland driver | Used by |
|---|---|---|---|
| Valve's | Not its purpose; built for the Steam Linux Runtime | [Not included](https://github.com/CachyOS/proton-cachyos) | Steam |
| [GE-Proton](https://github.com/GloriousEggroll/proton-ge-custom) | Supported through umu-launcher only by its author, which [downloads the Steam Linux Runtime](https://github.com/Open-Wine-Components/umu-launcher) | Included, optional | [Lutris](https://github.com/lutris/lutris/releases), by default |
| [Proton-CachyOS](https://github.com/CachyOS/proton-cachyos) | Meant for umu-launcher; a [`native` variant](https://github.com/CachyOS/CachyOS-PKGBUILDS/blob/master/proton-cachyos-native/PKGBUILD) uses the libraries of the system | Included, optional | [Heroic](https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher/wiki/Linux-Quick-Start-Guide), by default, with umu-launcher |

The `native` variant of Proton-CachyOS (11.0-20261204) ran the test program and OpenTTD through its own `proton` script, without a network, umu, Steam or its runtime. Its fixes for some 460 games, 74 of them from GOG, are inside it. A fix that needs a download is skipped, and the game starts without it. The test program also started under the sandbox options of the game unit, in a virtual machine. That it runs without umu-launcher rests on this prototype: neither its authors nor Heroic promise it.

## Decision
- **The image ships Proton-CachyOS in its `native` variant**, pinned and, but for one module of Wine ([0037](0037-the-engine-for-windows-games.md)), unpatched, without umu-launcher, Steam or its runtime.
- **It draws on the compositor through its Wayland driver**, with no X server and no second compositor.
- **The client says what a window is; the compositor never guesses.** For the windows of games:
  - A window that asks for fullscreen has the size of its place, or that of the display its engine offers it, enlarged to its place ([0048](0048-what-a-machine-can-run.md)).
  - One that does not keeps its own size. The compositor enlarges or reduces it to its place, its shape kept, with the filter it already uses for a frame of another size.
  - A window with a parent (`xdg_toplevel.set_parent`) is a dialog: centred over its main window, at that window's scale or smaller if it would not fit, and above it. A window without one is a main window, whatever the order in which windows appear.
  - A popup (`xdg_popup`), which Proton uses for menus, lists and tooltips, is above its window, at its scale and where the game puts it. It takes the touches on it, and never the keyboard.
  - Whatever a game leaves uncovered or transparent is black.
- **Every window is told that the compositor decorates it** (`xdg-decoration`, always server-side), and Hearth draws no decoration. Proton takes up version 2 of the protocol only and draws a title bar without it. Smithay 0.7.1 offers version 1, so the compositor creates the global itself, until a release of Smithay offers version 2.
- **`hearth-emu` is unchanged.** It is fullscreen, and draws its bars itself. "Picture", "Around the picture" and "Fill the screen" do not apply to PC games.

### What the engine's own record decides
This record covers the picture and the choice of Proton. The engine that starts Windows games needs its own record before it ships. The prototype gives it these facts, measured with Wine 11.23 where Proton is not named:

- **Pause.** Freezing the control group stops all nine Wine processes in under 2 ms, with no processor time used while frozen, and the game goes on afterwards. Wine cannot stop a game inside `Pause()`, so the record must say what makes a save durable and what [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) and [0013](0013-game-saves.md) promise.
- **End of a game.** Wine's background processes outlive the game and keep Wayland connections, and a launcher may end before its game does. The record must define the end of a game and map it to the exit statuses of the [engine manifest](../../protocols/engine-manifest.md).
- **Environment.** A Windows environment is 382 MiB. One whose `windows`, `Program Files` and `ProgramData` link to a shared read-only copy is 3 MiB and starts, with Wine's own update of the environment turned off. Games write to these directories and installers write everywhere, so the layers for the system, the game and the player, and what an update or a rollback of Wine does to them, are to be decided.
- **Installers.** NSIS, Inno Setup (which GOG uses) and MSI installers ran with no window, in a complete writable environment.
- **Keyboard.** Wine reads `wl_keyboard`, which engine input forbids to engines, and enables text input whenever a window takes focus. The [on-screen keyboard](../design/README.md) must open on request in PC games.
- **Controllers.** Wine reads them through SDL. With `SDL_JOYSTICK_DISABLE_UDEV=1`, SDL follows `/dev/input` with inotify, as engine input asks, and controllers that came and went during a game were followed; without it, a second one was not seen. The controllers were synthetic, without InputPlumber or the sandbox.
- **Connections.** Each Wine process opens its own Wayland connection, where the manifest allows an engine one, and the compositor reports the game gone when the last one closes. The record must say who notices a lost connection.
- **Vibration.** Wine drives it alone, so the "Vibration" setting needs a way in.
- **Buttons of dialogs.** Nothing presses them with a controller yet; the way out is HOME, then closing the game.
- **Launch.** Proton's script shows a window for an instant before that of the game, and prepares an environment itself. The record must say what Hearth runs of that script, and how a game's fixes are found without Steam.

### Size
Proton-CachyOS takes 582 MiB, compressed as in the image (erofs, zstd), with .NET (wine-mono), HTML views (wine-gecko), DXVK and vkd3d-proton inside. The parts of plain Wine that do the same take 513 MiB. Proton is under many licences, listed in its [source](https://github.com/CachyOS/proton-cachyos); the record of the engine lists them before it ships, and leaves out the parts Hearth has no use for.

Vulkan drivers and the libraries of Proton that the image lacks come on top; those for AMD and Intel are about 62 MiB before compression. `/usr` took 2 GiB before compression at the end of "One game", and [0027](0027-verified-system-in-two-slots.md) reconsiders its slots near 6 GiB. It runs 32-bit games without 32-bit Linux libraries.

## Alternatives rejected
- **Xwayland.** With one X screen for the whole game, the compositor cannot tell a small game from its dialog. With one window per X window, it would have to be an X11 window manager, which 0006 excludes.
- **gamescope**: excluded by 0006 for its single output. It is a second compositor, and starts Xwayland itself.
- **Plain Wine**: smaller, and with the same picture, but without the patches for commercial games, their videos and their launchers, nor the fixes for single games. Heroic and Lutris have both left builds of Wine for builds of Proton.
- **GE-Proton**: more frequent versions, but it has no variant for the libraries of the system: it needs the Steam Linux Runtime, a download and a second set of system libraries in the image.
- **umu-launcher**: it brings the runtime and finds the fixes of a game. The first is not needed, and the second is in Proton itself.
- **Patching Proton to accept version 1 of `xdg-decoration`**: Hearth would build and carry a modified Proton for what the compositor can offer itself.
- **Every window fullscreen**, as before this record: dialogs and splash screens are stretched.
- **Taking a window opened over another for a dialog**: a game that opens while its splash screen is still there would be shown tiny. The prototype did this first.
- **Asking the engine to draw its own black around the picture**, as 0016 does: Wine draws windows, not screens.
- **Wine's virtual desktop**: it does not contain the windows with the Wayland driver.

## Consequences
- Hearth follows the versions of Proton-CachyOS, and patches it only for a fault that nothing outside it can solve ([0037](0037-the-engine-for-windows-games.md)). A new version comes with a system update, and is tested before it ships.
- Proton-CachyOS calls its Wayland driver experimental, and Hearth depends on it.
- A window that is not fullscreen is composed instead of being handed to a display plane, unless the plane can scale it. A fullscreen game can still use one.
- The cross-fade between home and a game draws home on top both ways, over the opaque game. A game is now several layers (its black, its windows), and each fading over the other would darken its picture for the 250 ms.
- A game that needs a mouse is not playable: the seat has no pointer. [0056](0056-a-pointer-moved-by-the-controller.md) proposes one, after the beta.
- When a game asks for a smaller display mode, a program that draws with GDI shows a white strip at its right. Direct3D 11 is right. This is a defect of Wine, the same in Proton-CachyOS, where the strip also shows beside a Direct3D 11 picture when the program painted its window with GDI.
- Unverified: any real GPU, so speed, tearing and direct scan-out; `xdg_toplevel.set_maximized` from a game; Direct3D 12, never run; commercial games, so what Proton's fixes bring is taken from its sources; Direct3D under Proton in the sandbox, whose first frame was not waited for; a change of output during a PC game.

## What would change it
The `native` variant ending, needing umu-launcher, or failing on a game that the same version runs in Steam's runtime; its Wayland driver failing on real hardware where the X11 driver does not.
