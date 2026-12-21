# Architecture

The components of Hearth and how they fit. Decisions are justified in [`docs/adr/`](docs/adr/README.md). Every section, component and directory below is marked with the milestone that delivers it; `hearth-compositor`, `hearth-games`, `hearth-emu` and `hearth-library` exist so far.

## Processes (M0, M1)

Three isolated first-party processes, with systemd as the process manager, and a fourth that runs only when the shell cannot start. The shell and a game can each crash and restart without taking down the others; a compositor crash restarts the shell and ends the game.

| Process | Role | Unit |
|---|---|---|
| `hearth-compositor` | Owns the screen: outputs, orientation, surface roles, composition, transitions. No cursor. (M0, [0006](docs/adr/0006-in-house-smithay-compositor.md)) | `hearth-compositor.service`, user, `Type=notify` with watchdog |
| `hearth-shell` | Home screen, overlay, library, settings, game supervision. Qt Quick view over Rust state, through cxx-qt; its behaviour and look are specified in [`docs/design/`](docs/design/README.md). (M1, [0010](docs/adr/0010-ui-toolkit-by-prototype.md)) | `hearth-shell.service`, user |
| `hearth-emu` | Game host: one libretro core, GPU presentation, PipeWire audio, saves. One process per game. (M1) | transient unit per game |
| `hearth-recovery` | Failure screens when the shell cannot start: restart and factory reset. Binds `hearth_shell_v1` in the shell's place; shares the design module, typeface, translations and `hearth-games` with it, and no state. (M1, [0015](docs/adr/0015-text-is-a-client-surface.md)) | `hearth-recovery.service`, user, started by the shell unit's `OnFailure=` |

The shell and the game are both Wayland clients of the compositor, which alone touches the display.

## Session (M0)

Autologin opens a logind session through `PAMName=`; the session starts a user target, which orders `hearth-compositor.service` before `hearth-shell.service`. The compositor takes the seat through libseat and reads input devices other than controllers through libinput: keyboards (M0), touch (M4) and volume keys (M1). It applies panel orientation, read from the DRM connector, and output layout before accepting any client.

## Boot, power off and failure (M1, M2)

No program draws before the compositor or after it ([0014](docs/adr/0014-no-splash-before-the-compositor.md)): the kernel keeps the firmware's picture where the driver allows and paints no text on the session's terminal (unverified); the compositor's first frame is a solid fill of the design system's `bgBase`; at power off nothing of Hearth draws once the session stops.

Text is always a client's surface ([0015](docs/adr/0015-text-is-a-client-surface.md)). The shell's first frame is the boot scene, `bgBase` and the wordmark; the compositor keeps the shell's last frame while no shell is bound, so a shell restart shows neither a black frame nor the wordmark. A shell that reaches its start limit is replaced by `hearth-recovery`. A session that cannot start at all ends with one English sentence shown by Plymouth, whose boot and shutdown units are masked (M2). The compositor contract below describes the compositor as built; the solid fill, the retained frame and its report on bind are not built yet.

## Compositor contract (M0)

- **Socket**: `$XDG_RUNTIME_DIR/wayland-hearth`, created once the outputs present at startup carry their mode and panel transform. Client units set `WAYLAND_DISPLAY=wayland-hearth`.
- **Service**: `READY=1` once the socket listens and every output shows its first frame; `WATCHDOG=1` every half `WatchdogSec=`, withheld while an output has had a frame to show for more than one second without showing it (unverified: no level 2 scenario can stall a frame; the VM fault tests will); `STOPPING=1` on SIGTERM. A panic aborts, so systemd-coredump records it (unverified until the level 3 crash scenario).
- **Journal**: `first-frame output=<name> <W>x<H>` for each output, hot-plugged ones included, with the size clients see (a Steam Deck LCD panel reads `1280x800`).
- **Globals**: `wl_compositor`, `wl_subcompositor`, `wl_shm`, `linux-dmabuf` (DRM engine), `wl_output` with `xdg-output`, `xdg_wm_base`, and a `wl_seat` with a keyboard only. Clients on the main socket also see `wp_security_context_manager_v1` and `hearth_shell_v1`; game clients see `hearth_game_v1`. Popups are dismissed.
- **Clients** (M1): a client of the main socket is the shell. A client of a security context with sandbox engine `org.hearth` and an instance id is that game; a game is gone when its last client disconnects. Any other client is never shown.
- **Placement** (M1): every toplevel is fullscreen. The primary output is the one the shell last chose with `set_primary_output`, across shell restarts, until it is disconnected, else the first connected one; every change re-places the toplevels and is sent as `primary_output` ([0012](docs/adr/0012-shell-protocol-input-and-outputs.md)). A shell toplevel is shown only once `hearth_shell_v1` gave it a role, and only while a `hearth_shell_v1` object exists: home on the output named by `xdg_toplevel.set_fullscreen` (primary by default), overlays and notices on the primary output. Game screen 0 fills the primary output; screen 1 fills the second output, or both share the primary output side by side. An output a single-screen game leaves unused shows its home dimmed.
- **Foreground** (M1): home or one game. A change cross-fades for 250 ms; `foreground` is sent when it completes. While an overlay is mapped, a black layer at 60 % fades in over 150 ms over every output, under the overlay. Without a `hearth_shell_v1` object, an output whose foreground is home shows the compositor's image. Games outside the foreground stay mapped, hidden, `suspended` once they have shown a frame, without frame callbacks. What is still sent to a frozen game (configures, output and registry events) grows only with foreground changes and output hot-plugs, a few hundred bytes each, which the kernel socket buffer absorbs ahead of the Wayland server's own; the buffer limit is not raised (unverified: no level 2 scenario freezes a game).
- **Focus** (M1, [0011](docs/adr/0011-input-focus-in-the-compositor.md)): the keyboard goes to the topmost overlay, else to the foreground's toplevel on the primary output. Controllers: each InputPlumber composite device is set to intercept mode 3 while home is the foreground or an overlay is mapped, mode 1 otherwise; intercepted actions go to the shell while it has focus, Guide and Quick always; after a Guide or Quick event in mode 1 the mode is written again 500 ms later. Volume and power keys are taken from the keyboard stream and sent to the shell as system keys; Super is recognised from the keymap before it changes the keyboard state, so no client sees it as a modifier, and is sent as Guide in every state ([0012](docs/adr/0012-shell-protocol-input-and-outputs.md)). Button labels: each composite device takes `HEARTH_BUTTON_LABELS` (`xbox`, `playstation`, `nintendo`; otherwise `position`) from the first of its `SourceDevicePaths` nodes, or their udev parents, carrying it, looked up when the device appears or its sources change; `button_labels` is sent on bind and when the controller whose input last reached the shell has other labels (unverified: the udev lookup needs real devices, level 3).
- **Direct scan-out** (DRM engine, M1; unverified until level 3): planes show client buffers directly whenever nothing covers them. Surfaces shown on an output receive dmabuf feedback with a scan-out tranche for the formats its planes accept while a plane shows them, render feedback otherwise.
- **DRM engine** (unverified: it has not run yet; level 3 exercises it): the seat's primary GPU through libseat, the preferred mode of every connected connector, its `panel orientation` property as the output transform, connector hot-plug, session pause and resume.
- **Headless engine**, a display backend rather than a test hook: the session never starts it, and it is reachable only with `--headless`. `hearth-compositor --headless --output NAME:WIDTHxHEIGHT[:ORIENTATION] --control PATH`, where the size is the panel's native mode and the orientation one of `normal`, `upside-down`, `left-side-up`, `right-side-up`. The control socket takes one command per line and answers `ok` or `error MESSAGE`: `connect SPEC`, `disconnect NAME`, `capture NAME PATH` (the last frame as scanned out, as an RGBA PNG).

## Games (M1; dual screen M4)

A game is a Wayland client running in a transient systemd unit ([0007](docs/adr/0007-games-as-transient-systemd-units.md)). It survives a shell crash; the restarted shell finds it again. A data manifest describes each engine's command ([engines and game units](protocols/engine-manifest.md)). The shell starts, pauses, stops and recovers game units through the `hearth-games` library (M1). In v1 the only engine is `hearth-emu`. Dual-screen systems (DS, 3DS) produce one frame that the host crops into one toplevel per screen; the compositor places screens on outputs ([`hearth-game-v1`](protocols/wayland/hearth-game-v1.xml)). Everything inside a game's toplevel belongs to the engine: picture placement, scaling and what fills the bars, black by default or the game's own frame blurred; the shell passes the picture settings at launch and, for an open game, over `org.hearth.Game1` (M1, [0016](docs/adr/0016-game-host-draws-around-the-picture.md)).

Pause has two phases: cooperative (the host finishes the frame, corks and discards its audio, writes the save and acknowledges), then guaranteed (the unit's cgroup is frozen). A host that does not acknowledge within 2 s gets the second phase only.

`hearth-emu` (M1) loads the core named by its manifest and runs on one thread driven by `wl_surface.frame`: each refresh emulates the frames due and draws the latest with OpenGL ES. The core's frame goes straight into a texture; the GPU converts and scales it, sharp-bilinear at the game's aspect ratio. When the display refreshes within 1 % of the game's rate, each refresh shows exactly one frame and audio is resampled to match, as on the original hardware. Saves are committed to one atomic container per game within 5 s of each change ([0013](docs/adr/0013-game-saves.md)).

## Library (M3)

The `hearth-library` crate keeps the games on the console under `/var/lib/hearth/library/`: one SQLite database and one directory per game id holding the game file and its cover ([0018](docs/adr/0018-game-library.md)). The shell scans a drive that udisks2 mounted, then imports the chosen games one at a time, each copied to a staging directory, hashed, synced and moved into place, so a game is never half-imported. Games come as raw files, inside ZIP archives or as `.hearth` packages; titles come from the package, from the No-Intro DATs of libretro-database installed in the image under `/usr/share/hearth/catalog/`, or from the file name. Covers come only from packages.

## Privileges and IPC (M1-M3)

Hearth ships no code that runs as root ([0008](docs/adr/0008-no-in-house-privileged-code.md)). udisks2 mounts USB drives read-only (M3); logind powers off and reboots (M1); systemd-sysupdate applies updates (M2); template system units install to disk (`hearth-install@<disk>.service`, systemd-repart; M2) and export logs (M5); polkit authorizes.

- Compositor and shell (M1): the private Wayland protocol [`hearth-shell-v1`](protocols/wayland/hearth-shell-v1.xml) (foreground, controller actions and system keys); shell windows are `xdg_toplevel`s given a role (home, overlay, notice) through that protocol. Games connect through a `wp_security_context_v1` created by the shell and never see this global; they get [`hearth-game-v1`](protocols/wayland/hearth-game-v1.xml) (screen assignment). All interfaces are listed in [`protocols/`](protocols/README.md).
- Shell, game host and system services (M1): D-Bus, through zbus. The game host serves [`org.hearth.Game1`](protocols/dbus/org.hearth.Game1.xml) over peer-to-peer D-Bus on a socket in its unit's runtime directory, since game units reach no bus; engines are described by [manifests](protocols/engine-manifest.md), which also define the game sandbox.

## Input and hardware knowledge (M1)

InputPlumber is the single owner of controllers and exposes a normalized virtual gamepad; its intercept mode withdraws input from the game while the overlay is shown ([0009](docs/adr/0009-inputplumber-and-standard-hardware-knowledge.md)). The compositor owns input focus for every device ([0011](docs/adr/0011-input-focus-in-the-compositor.md)): it sets InputPlumber's intercept mode from what is on screen and forwards HOME, navigation and system keys to the shell over `hearth-shell-v1`, whatever the game's state. The shell never opens an input device. Buttons follow their label, not their position; InputPlumber profiles apply that rule.

No code or data file in Hearth names a machine. Hardware knowledge lives in the kernel (panel orientation quirks), udev hwdb (Hearth-specific properties matched by DMI), InputPlumber profiles and `modprobe.d`.

## Image (M0; verification and A/B M2)

mkosi on a date-pinned Arch snapshot, built under `image/` (M0) ([0001](docs/adr/0001-mkosi-on-pinned-arch.md)). `/usr` is an erofs image verified by dm-verity, whose root hash is carried by a signed unified kernel image (M2). systemd-sysupdate writes slots A and B; systemd-boot counts boot attempts; an update is confirmed when the home screen shows its first frame, otherwise the previous slot boots (M2). `/var` is its own partition (M0), created by systemd-repart; `/etc` holds no state, and a factory reset empties `/var`. Player data lives under `/var/lib/hearth/`. Cores (M1, M3, M4) come from the pinned Arch repositories or from build recipes pinned to a commit in this repository; each passes a conformance suite in CI. There are two variants: production (offline) and development (SSH, network) (M0).

## Test levels (M0)

Four levels; the judge is the assembled product ([0005](docs/adr/0005-four-level-cloud-validation.md)). No milestone depends on a real machine.

1. **Logic**: unit, property and fuzz tests; UI state on a virtual clock. Anywhere, in seconds.
2. **Assembled product**: real binaries on the compositor's headless engine (virtual outputs of any size and orientation, hot-plug, exact frame capture), Pixman rendering, with the shell drawing through Mesa's pinned software OpenGL; replayed input from M1. Runs in an agent container.
3. **Image in a VM**: the real image under QEMU (`cargo xtask vm`) with hardware twins from `tests/twins/` (DMI strings, panel; uhid controllers M1) and injected faults as each milestone adds the feature (killed processes M0-M1, power loss during update M2, USB removal during import M3). Runs in CI.
4. **Real hardware**: a self-test USB drive (M5), used exceptionally; results in [`docs/hardware-log.md`](docs/hardware-log.md).

The harness acts from outside, through signals and systemd. Product binaries carry no test hooks.

## Milestones

One active at a time; each closes with a scenario passing in CI on the real image.

| Milestone | Content | Exit criterion |
|---|---|---|
| M0 Foundation | `hearth-compositor` (DRM and headless engines), session as user units, image with `/var`, VM harness | The VM boots to the compositor's frame on one and two outputs, rotated panel included; hot-plug without a crash; a crash triggered from outside leaves a log and a dump |
| M0b UI prototype | Home and overlay prototyped in Slint and in Qt Quick, outside the product | Done: Qt Quick, recorded in ADR 0010 |
| M1 One game | libretro host with mGBA in a transient unit, two-phase pause, sound, input focus in the compositor with InputPlumber, Steam Deck twin | Ten minutes of replayed play; 50 home-to-game round trips; shell killed during play while the game continues; real power-off |
| M2 Installable and updatable | dm-verity, signed UKI, A/B, installation, rollback | Update interrupted at 100 random instants: the VM always boots again, data intact |
| M3 Library and import | Library, USB import (raw ROMs, `.hearth` packages), settings, NES, SNES, Mega Drive | In a VM without network: games imported, corrupt package rejected, cover art without restart, save restored |
| M4 Breadth and dual screen | PS1, DS, 3DS, touch; compositor dual-screen support exists since M0 | In a two-screen VM: ten minutes on both, second screen added and removed without a crash |
| M5 Polish | Overlay polish, Bluetooth, first boot, self-test drive | 72-hour VM endurance run with no crash or leak |

Out of scope before beta: save states, PC stores, LAN sync, achievements, album, graphical packaging tool, Wii U, ARM.

## Open risks

In order of risk, none tested yet: Smithay direct scan-out and synchronization on virtio-gpu and real GPUs; InputPlumber with generic external controllers, its added latency and its behavior with uhid in a VM; compositor session takeover from a user unit; maturity of the sysupdate D-Bus service in the snapshot's systemd; software OpenGL without `/dev/dri` for the headless engine and for the Qt Quick shell running on it; Qt Quick performance on a real GPU.
