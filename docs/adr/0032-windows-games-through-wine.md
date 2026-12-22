# 0032: Windows games run in Wine, drawn straight on the compositor

Status: proposed (2026-12-22). Would amend [0006](0006-in-house-smithay-compositor.md): a game's window that does not ask for fullscreen keeps its own size. Would extend [0020](0020-offline-first-and-player-engines.md) with the first engine that is not a libretro core.

## Context
The next system Hearth plays is the PC: Windows games without DRM, installed from a USB drive, offline and with a controller. The player must see a game, never Windows: no title bar, cursor, desktop or error box of Wine. Two questions had to be settled by a prototype before building: how a Windows game reaches the compositor, and whether the image ships Wine or Proton.

The prototype ran on 2026-12-22 outside the product code, with the packages of the image's Arch snapshot: Wine 11.23, Xwayland, gamescope 3.17.2, and Proton-CachyOS 11.0-20261204 in place of Valve's build. Everything ran without a network, on the headless compositor at 1280x720 with a software Vulkan driver; controllers ran in a virtual machine without udevd, as in the game sandbox. The programs were a purpose-written test program and three free games: OpenTTD, Neverball (32-bit) and Hedgewars.

| Path | Result |
|---|---|
| Wine's Wayland driver, compositor as it is | No window: the driver requires `wp_viewporter` |
| The same, with `wp_viewporter` only | Games appear about 1.5 s after launch; a small window, such as an error box, is stretched to the whole screen |
| The same, with the window rules below | Splash screens, windowed games, dialogs and popups are placed correctly |
| Rootful Xwayland | No title bars and correct dialogs, but windowed games are not enlarged, a 4:3 mode is stretched to 16:9, and typed text is wrong |
| gamescope | Not evaluated: it stops at start on a software Vulkan driver |

## Decision
- **Wine draws straight on the compositor** through its own Wayland driver. No X server and no second compositor.
- **The image ships Wine, DXVK and vkd3d-proton**, built or pinned like the rest of the image, and not Proton. Wine is built with one patch of about twenty lines in its Wayland driver, which leaves out the title bar and frame of windows, as its X11 driver does when a window manager draws them. The patch goes away when Wine's Wayland driver does this itself.
- **The compositor gains an addition, not a redesign**, for games only:
  - `wp_viewporter`, and `xdg-decoration` always answered with server-side decoration, which Hearth never draws;
  - a window that asks for fullscreen is configured to the output's size, as today; one that does not keeps its own size and is enlarged to fit, its shape kept, on black;
  - a window mapped above another window of the same game is centred over it at its own size;
  - whatever a game does not cover is black.
- **A Windows environment has two parts.** The system part (`windows`, `Program Files`, `ProgramData`) is made when the image is built and is read-only. The player's part (registry files and user directory, about 3 MiB) is the environment's root and lives in `{save_dir}`. It must be the root, not links to single files: Wine replaces a registry file by a rename, but rewrites one in place when it is a symbolic link.
- **The game's directory stays read-only.** What a game writes beside its program goes to an overlay whose upper layer is in `{save_dir}`.
- **An engine program of Hearth starts Wine.** It prepares the environment before anything is shown, implements [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml), and ends when the game's own process ends: Wine's background processes outlive the game and keep the Wayland connection, so neither a closed connection nor a mapped window tells the state of the game. It turns off Wine's crash window, since the shell has its own notice.
- **Controllers keep the contract of [engine input](../../protocols/engine-input.md).** Wine reads them through SDL with `SDL_JOYSTICK_DISABLE_UDEV=1`, which makes SDL follow `/dev/input` with inotify. Without it, a controller connected during a game was not seen.
- **Installers run hidden**, with the installer's own silent options, and the result becomes the game's content. An installer that cannot run silently is outside this decision.

### Evidence
| Requirement | Result |
|---|---|
| Pause from outside | The control group with nine Wine processes froze in 0.8 ms, used no processor time for 10 s while displays changed, and resumed at the same rate. The game sees one long frame |
| Cursor | The seat has no pointer, so none can appear; the Windows cursor functions still succeed |
| Direct3D 11 | Runs with DXVK and with Wine's own implementation, paced by the compositor |
| Controllers | Buttons and sticks reach XInput; a second controller, a removal and a return during the game are seen |
| Sound | Neverball plays through the PipeWire socket the sandbox already has; the samples were not checked |
| Silent installers | OpenTTD and Hedgewars (both NSIS) installed with no window; two installs of OpenTTD gave identical files |
| Read-only game directory | A program wrote its log through the overlay and the lower directory did not change. The overlay was mounted as root |
| Text | Text committed by an input method reached a Windows text field intact, accents included. Virtual keys lost the first character |

Compressed as in the image (erofs, zstd):

| Component | Size | Licence |
|---|---|---|
| Wine | 146 MiB | LGPL-2.1-or-later |
| wine-mono (.NET games) | 87 MiB | GPL-2.0-or-later, LGPL-2.1, MPL-1.1 |
| wine-gecko (HTML views) | 101 MiB | MPL-2.0 |
| DXVK, vkd3d-proton | 24 MiB | zlib, LGPL-2.1 |
| Video and audio codecs | 28 MiB | not checked one by one |
| Prepared system part | 127 MiB | as Wine |
| **Total** | **513 MiB** | |
| Proton-CachyOS, for comparison | 582 MiB | many components, not checked one by one |

The image holds about 2 GiB today, so the 8 GiB slot and the 6 GiB threshold of [0027](0027-verified-system-in-two-slots.md) are not in question. Wine runs 32-bit games without any 32-bit Linux library.

## Alternatives rejected
- **Xwayland**: the compositor would see one opaque screen holding every window, so it could neither enlarge a small game nor centre a dialog without a window manager for X11. It stays the fallback if Wine's Wayland driver fails on real hardware: it already runs on the prototype.
- **gamescope**: rejected by [0006](0006-in-house-smithay-compositor.md) for its single output; it is a second compositor and starts Xwayland itself.
- **Proton**: it is made to run inside Steam's runtime, and it brings Steam components Hearth has no use for. Its display behaviour was the same as Wine's in every case compared except one popup, which was not visible with Proton and was not investigated. Its fixes for single games are its one advantage; a player can bring it in developer mode ([0020](0020-offline-first-and-player-engines.md)).
- **Wine's virtual desktop**, to contain every window: it does not contain them with the Wayland driver.
- **Wine without the patch**: every windowed game shows a Windows title bar.
- **One complete environment per player and game**: 382 MiB each and 15 s to create, against 3 MiB and 0.04 s.

## Consequences
- Hearth builds Wine itself, and carries the patch across versions.
- The engine manifest needs a system id for PC games, and a game needs an entry program, arguments and a working directory.
- What an installer writes outside the game's directory (registry keys, shared libraries) must be kept with the game, once for all players.
- A game that needs a mouse is not playable: there is no pointer. Controller-only games are the target; a pointer moved by the controller would be a separate decision.
- A text field cannot be told from any other window, because Wine enables text input for each window that takes focus. The on-screen keyboard must open on request in a PC game.
- In a mode smaller than the screen, a program that draws with GDI is shown with a white strip; Direct3D games are right. This is Wine's own behaviour, the same with Proton-CachyOS.

## Unproven
- Any real GPU: speed, tearing, direct scan-out, HDR.
- Direct3D 12: vkd3d-proton was never run.
- Commercial games, and Inno Setup (used by GOG) and MSI installers.
- Wine inside the real game sandbox, and the overlay without root there.
- A change of output size during a game, vibration, and InputPlumber's own virtual gamepads.
- An update of Wine over players' existing environments.

## What would change it
Wine's Wayland driver failing on real hardware in a way the X11 driver does not would bring Xwayland back, with the window management it needs. A body of games that only Proton's fixes make playable would reopen Wine against Proton.
