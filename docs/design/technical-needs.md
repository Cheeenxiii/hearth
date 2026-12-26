# Technical needs

What the shell needs from other components, gathered from the design documents so that each owner can see its share. Each need names what is required, why (a link to the section that depends on it) and its current state: whether an interface in [`protocols/`](../../protocols/README.md) or a decision in [`docs/adr/`](../adr/README.md) already covers it. "Unverified" marks what has not been checked against the pinned versions of systemd, InputPlumber or BlueZ. A need that waits for a decision is also an [open question](README.md#open-questions).

## Compositor and shell protocol

### Standby fill and boot scene

Where the compositor has nothing to show on an output it shows one solid fill of `bgBase`, with no mark of its own; the shell's first committed frame is the boot scene (`bgBase` and the Wordmark on every output), committed before the library or the first screen is loaded, and the shell cross-fades to the first screen itself ([lifecycle.md](lifecycle.md#boot)). State: decided by [ADR 0015](../adr/0015-text-is-a-client-surface.md). The compositor's solid fill and its cross-fade to the shell's first frame are built and covered at level 2, and [`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml) states it. The shell's boot scene is built; `cargo xtask shell-screens` captures it while the library is held, and again at a shutdown. Target: boot scene within 500 ms of the shell's start on a Steam Deck, measured at level 4 ([ADR 0015](../adr/0015-text-is-a-client-surface.md)).

### Retained frame across a shell restart

After the shell's client disconnects, the compositor keeps showing, on each output, the last frame of the toplevel that had the home role there, from its own reference to that frame's textures, and keeps a game's state as it was, so that a shell restart is invisible ([lifecycle.md](lifecycle.md#unrecoverable-failure)). On bind it tells the shell, per output, whether it holds a frame, and the shell shows the boot scene only where it does not. State: decided by [ADR 0015](../adr/0015-text-is-a-client-surface.md) and [ADR 0017](../adr/0017-shell-restart-and-output-power.md): the retained frame of each output's home toplevel (subsurfaces included) stays until a new home has faded in over it; overlays and notices are withdrawn; `retained_frame(output)` reports the retained frames on bind. Built and covered at level 2; `cargo xtask shell-screens` checks that a second shell shows no boot scene over the home of the first.

### Output power and dimming

A request that fades an output's picture to a level from 1 (normal) to 0 (black) in a given duration, and an event once the fade has ended. The compositor turns the output off (DPMS off) at the end of a fade to 0, and turns it on before a fade to any higher level. The shell dims every output to `idleDimLevel` ([lifecycle.md](lifecycle.md#idle)). Sleep fades to 0 and wake fades back to 1 ([lifecycle.md](lifecycle.md#sleep-and-wake)). State: `hearth_shell_v1.set_output_level(output, level, duration)` and `output_level` ([ADR 0017](../adr/0017-shell-restart-and-output-power.md)).

### Overlay dim level

The compositor must tell quick access from the other overlays: it dims every output under quick access with `scrimLight` (30 %), a dialog over the menu included, since the shell draws that dialog's `scrim` itself, and under any other overlay with `scrim` (60 %): the no-controller state, also when it shows over quick access ([design-system.md](design-system.md#colour), [templates.md](templates.md#layers)). The shell, which owns the two tokens, sends the level with the overlay role and changes it while the overlay stays mapped. State: `hearth_shell_v1.set_overlay_dim(surface, level)` of [`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml), tested at level 2; the shell sends `scrimLight` with the quick access role and `scrim` with the no-controller state's.

### Failure screen

When `hearth-shell.service` reaches its start limit, `hearth-recovery` draws the failure screens and acts on them; the compositor draws no text and reads no input for them ([lifecycle.md](lifecycle.md#unrecoverable-failure)). State: built, as decided by [ADR 0015](../adr/0015-text-is-a-client-surface.md). It shares the design module, the typeface, `hearth-games` and `hearth-system` with the shell and nothing else; it binds `hearth_shell_v1`, so controller actions and system keys reach it like the shell, and does not take the [output policy](#output-configuration); `hearth-recovery.service` is started by `OnFailure=` of the shell unit; it restarts through logind and requests the factory reset through its system unit ([Factory reset request](#factory-reset-request)), with the session user's polkit rights. While a game is in the foreground it waits for HOME or the game's end, then stops the game through `hearth-games`. The screens are captured by `cargo xtask shell-screens`, and the level 3 `recovery` scenario has a console whose shell cannot start erased from them (unverified: a game stopped by HOME there).

### Controller list and player order

The compositor reports to the shell each controller that holds a player slot: a stable id, its name as the device reports it, its player number, the device path (to match UPower batteries) and its connection (USB, Bluetooth); it reports every connect and disconnect, including a loss during play ([feedback.md](feedback.md#controllers), [content.md](content.md#controllers)). The shell never opens an input device ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)). State: decided by [ADR 0023](../adr/0023-controllers-in-the-shell-protocol.md): `hearth_shell_v1.controller` creates one `hearth_controller_v1` per controller (`name`, `connection`, `device`, `button_labels`, `player`, `active`, `removed`), with `controllers_done` after each change; a controller's battery is the UPower device whose `NativePath` lies directly under `device`, or whose `Serial` is its Bluetooth address when BlueZ reads it. Built (level 2, against a fake InputPlumber). Unverified until level 3: InputPlumber's `TargetDevices` and object manager as the list of controllers, the udev lookup and the UPower match.

### Player order request

A request through which the shell sets the order of the players after the player has pressed A on each controller in turn ([content.md](content.md#change-player-order)). State: decided by [ADR 0023](../adr/0023-controllers-in-the-shell-protocol.md): `hearth_shell_v1.set_player_order(ids)`; the compositor has InputPlumber create the virtual gamepads again in that order (`GamepadOrder`), so games that number gamepads by order of appearance follow it, hearth-emu by [engine input](../../protocols/engine-input.md) with no order passed to it. `action` names the controller that pressed A. Built (level 2, against a fake InputPlumber). Unverified until level 3: InputPlumber's behaviour on a write of `GamepadOrder`; the order seen by native games.

### Controller family

The family of the active controller, so that hints show the matching button glyphs ([interaction.md](interaction.md#button-glyphs)). State: `hearth_shell_v1.button_labels`, from the udev property `HEARTH_BUTTON_LABELS` that the image's hwdb sets ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)). `controller_sheet`, from `HEARTH_CONTROLLER_SHEET`, will name the sheet of its machine in the same way ([ADR 0071](../adr/0071-the-controls-a-machine-has.md)). The controller scenario checks it with a wired Xbox 360 controller; the other controllers are unverified. To check among them: a controller that InputPlumber reads through hidraw, whose udev record InputPlumber removes and adds again while it takes the controller, so that a lookup in between would find no labels.

### Confirm button

Which face button is `accept` on each controller ([interaction.md](interaction.md#confirm-button)). State: decided by [ADR 0044](../adr/0044-confirm-follows-the-controller.md). Built: the request `hearth_shell_v1.set_confirm_button`, the event `confirm_button`, the setting, and the hints of the shell and of the recovery client. Not built: what apps get, which is the two buttons exchanged by their controllers' profiles and the button their hints show.

### Raw input of one controller

Button and axis events of a single controller, for the test page ([content.md](content.md#controller-test)). State: decided by [ADR 0023](../adr/0023-controllers-in-the-shell-protocol.md): `hearth_controller_v1.start_input` returns a `hearth_controller_input_v1` with a first event that tells which button confirms, then `button` and `axis` events, fed from an InputPlumber debug target while that controller is in intercept mode 1; granted only while no game is connected, because that input also reaches the controller's virtual gamepad. Built (level 2, against a fake InputPlumber). Unverified until level 3: the debug target, its report format and its re-creation by a write of `GamepadOrder` in the pinned InputPlumber.

### Buttons games see

Each controller shows its buttons to games as the chosen layout wants them, and to the shell as they are ([content.md](content.md#controllers)). State: `hearth_shell_v1.set_game_buttons` carries the choice for each family of labels, and the compositor has InputPlumber apply it while a game has focus ([ADR 0034](../adr/0034-button-layouts-of-games.md)). Unverified until level 3: a real event through a loaded profile, and that the left and top face buttons of each controller are where [ADR 0034](../adr/0034-button-layouts-of-games.md) says.

### Mute and brightness keys

`system_key` values `mute`, `brightness_up` and `brightness_down`, for devices that have such keys ([feedback.md](feedback.md#volume-and-brightness)). State: `system_key` has `mute`, `brightness_up` and `brightness_down` ([ADR 0017](../adr/0017-shell-restart-and-output-power.md)); those of a device InputPlumber manages arrive through its virtual keyboard (unverified on a real device). The shell acts on all of them and shows the level indicator, tested in its state; `cargo xtask shell-screens` presses a volume key over home and over a game.

### Output configuration

Every connected display advertised, enabled or not, with its built-in flag, identity and enabled state, and one request that chooses the enabled displays and the primary one ([multi-screen.md](multi-screen.md#compositor-contract), [feedback.md](feedback.md#displays)). State: decided by [ADR 0026](../adr/0026-display-switching-without-dialogs.md) and implemented in the compositor: `hearth_display_v1`, `take_output_policy`, `configure_outputs` and `output_configuration` of [`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml), with the default without a policy, the invariant, the starting level and the held frame, tested at level 2; level 3 checks that the external display is primary on the docked twin. The shell takes the output policy and has the display modes, their memory, the lid, the quick access Screen row, Settings > Display and the notices, tested in its state; `cargo xtask shell-screens` connects a display to the real shell, changes the screen from the menu and disconnects it. To implement: Screen arrangement. Unverified: enabling an external display while the panel is still lit, then turning the panel off, on each driver.

### Built-in flag for the game host

The compositor's `built_in` flag of the output a game is on, given to the game host with the output, so that a device whose profile overrides the flag gets the built-in panel's look ([ADR 0024](../adr/0024-original-screen.md#fit-to-the-screen-and-to-the-machine), [multi-screen.md](multi-screen.md#game-continuity)). State: the game host tells a built-in panel by its connector name; to implement.

### Screen layout request

A request through which the shell asks for a layout of a two-screen game on one output ([multi-screen.md](multi-screen.md#one-output)). State: [`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml) fixes side by side; [open question 2](README.md#open-questions).

### Idle signal during play

During play the shell receives no input, so it cannot tell that the player is idle; the compositor, which sees all input, reports it through `ext-idle-notify-v1`. Over an app the idle timers follow it ([ADR 0041](../adr/0041-recipes.md#dimming-and-sleep)); with a game it is needed only to blank a secondary output ([multi-screen.md](multi-screen.md#secondary-output-during-a-one-screen-game)); no idle timer runs while a game is played ([lifecycle.md](lifecycle.md#idle)). State: decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md) (`ext-idle-notify-v1`, controller input counted in every intercept mode), implemented.

### HOME and quick button during a game

Delivery of HOME with the real times of its press and of its release, which tell a press from a hold ([interaction.md](interaction.md#holding-home)), of the device's quick button, which opens quick access, and of the keyboard's Super key, to the shell while a game has focus. State: `quick` reaches the shell in every state like `guide`, and Super is sent as `guide` ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)); the compositor writes no intercept mode while HOME is held in pass mode, since the write would make up its release ([ADR 0038](../adr/0038-home-goes-home.md)); the image's InputPlumber profile delivers the quick button in every intercept mode, unverified until the image runs the Steam Deck controller twin.

### Volume keys of a managed device

The volume keys of a device InputPlumber manages act at home and while a game has the controller ([feedback.md](feedback.md#level-indicator)). State: covered, from InputPlumber's source at the version the image builds. Its device configurations take these keys as keyboard events, which it writes to its virtual keyboard in the intercept modes 1 and 3; the compositor reads that keyboard through libinput like any other. A HOME press in a game switched the device to mode 2, where these events go to D-Bus instead: a key held across it was pressed on one side and released on the other. A patch in `image/inputplumber/patches` makes that switch go to mode 3, so that they have one path. Unverified on a real device.

## Game host (hearth-emu, org.hearth.Game1)

### Picture settings

The game host draws the picture, its rendering, the fill of the bars and "Fill the screen" ([experience.md](experience.md#the-game-picture), [content.md](content.md#display)). State: decided by [ADR 0016](../adr/0016-game-host-draws-around-the-picture.md) and implemented in `hearth-emu` and `hearth-games`: the `{picture}`, `{surround}` and `{fill_screen}` placeholders of the engine manifest ([engine-manifest.md](../../protocols/engine-manifest.md)), the `Picture`, `Surround` and `FillScreen` properties of [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml), and the blur pass with its design-system values, tested at level 2 (cost on a low-end GPU unverified). The value `original` is decided by [ADR 0024](../adr/0024-original-screen.md) and implemented for `nes`, `snes`, `md` and `gba` at the levels Reference, Fast and Lightest of its ladder (Full and HD are not ported yet); its thresholds and its look on real GPUs and panels are unverified until level 3 and a device. The shell's settings pass the values to `Launch`, and a change reaches an open game at once, still paused (thaw, write the properties, freeze).

### Atomic saves

`hearth-emu` writes a save to a temporary file, then renames it, so that the last save is intact after a crash or a power cut ([experience.md](experience.md#notices), [lifecycle.md](lifecycle.md#power-off-and-restart)). State: decided in [ADR 0013](../adr/0013-game-saves.md) and stated in [engine-manifest.md](../../protocols/engine-manifest.md#saves): two generations, each written, synced and renamed into place; durable within 5 s of the game writing it and before `Pause()` returns.

### Date and size of a save

Game details tells when a game's save was last written, and its size ([content.md](content.md#game-details)). The save directory belongs to the engine, and the shell never reads inside it ([engine-manifest.md](../../protocols/engine-manifest.md#saves)), so the engine has to state both, for a game that is not running too. State: to design; the Save row is absent until then.

### Save failure report

The game host reports that a save could not be written, and why (no space or another cause), and retries at its next write and every 5 s while the game runs ([feedback.md](feedback.md#storage)). State: `SaveError` in `org.hearth.Game1` (`""`, `"no-space"` or `"failed"`, announced with PropertiesChanged; [org.hearth.Game1.xml](../../protocols/dbus/org.hearth.Game1.xml)); status 7 of [engine-manifest.md](../../protocols/engine-manifest.md#exit-statuses) covers a game that ended with its save unwritten.

### Rumble

Vibration of the controller from the game, forwarded by the game host and InputPlumber ([content.md](content.md#controllers)). State: implemented in `hearth-emu` and `hearth-games`: libretro's rumble interface becomes one `FF_RUMBLE` effect on the player's virtual gamepad ([engine-input.md](../../protocols/engine-input.md)), silent while paused, when the setting is off and when the gamepad leaves; the `{vibration}` placeholder and the `Vibration` property of [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) carry the setting, which the compositor also applies to every engine through InputPlumber ([ADR 0037](../adr/0037-the-engine-for-windows-games.md)); the policy is tested without a device at level 1. Unverified until level 3: InputPlumber forwarding the effect from its virtual gamepad to the physical controller. The shell's setting passes the value to `Launch`, and reaches an open game as the [picture settings](#picture-settings) do.

## System image and services

### Boot loader and kernel command line

State: decided by [ADR 0014](../adr/0014-no-splash-before-the-compositor.md) ([lifecycle.md](lifecycle.md#boot)). In the image: systemd-boot with `timeout 0` and the editor off; a unified kernel image without a splash section; the kernel command line `quiet loglevel=3 systemd.show_status=false rd.udev.log_level=3 vt.global_cursor_default=0` with `fbcon=vc:2-6`; no getty (`NAutoVTs=0`, `ReserveVT=0`); GPU drivers in the initrd; a restart when boot fails in the initrd or after it, or enters rescue mode (emergency and rescue units that restart the machine, `panic=5`, `systemd.crash_action=reboot`). The self-test drive shows the text and does not restart ([ADR 0061](../adr/0061-a-drive-that-tests-a-machine.md)). The check of the state partition makes every repair without asking, since damage that it leaves ends every start (`fsck.repair=yes`; unverified at level 3). Level 3 scenarios prove the restart from emergency mode, in the initrd and after it, and from rescue mode; the boot scenario films the outputs that the shell lights, a television in CI, and checks the film from the compositor's first picture to the power-off; the kernel panic and service manager crash restarts, the boot loader settings and the absence of text on screen before the compositor are not exercised yet. To implement: `hearth-session.service` ordered after only what a logind session needs. Boot counting with 3 tries on every unified kernel image, the `+3` suffix written by sysupdate, is placed in the image by [ADR 0001](../adr/0001-mkosi-on-pinned-arch.md). Unverified on the pinned kernel: `fbcon=vc:2-6` and deferred takeover; the compositor's first commit not being a mode set. Targets: the compositor's first frame within 3 s of the kernel's start on a Steam Deck (level 4, with level 3 recording the interval on the twin); the level 3 film also checked from power on to the compositor's first picture.

### Splash before the compositor

None. State: decided by [ADR 0014](../adr/0014-no-splash-before-the-compositor.md): nothing draws before the compositor or after it, so the firmware's picture or a dark screen shows until the compositor's first frame, a flat `bgBase`. On hardware whose driver cannot keep the firmware's picture the screen is dark in between. Nothing remains to implement beyond [Boot loader and kernel command line](#boot-loader-and-kernel-command-line).

### Boot confirmation

`boot-complete.target` is reached only after the first frame of the first screen, which proves the shell can show one: a oneshot system unit required by that target waits for `hearth-shell.service` to be ready. Neither the recovery client nor the last-resort sentence confirms a boot ([ADR 0015](../adr/0015-text-is-a-client-surface.md)). On a trial boot only, which is when systemd-bless-boot pulls the target in, the same unit restarts the machine when the shell reaches its start limit before its first frame, or after 120 s ([lifecycle.md](lifecycle.md#boot)). State: decided by [ADR 0028](../adr/0028-updates-and-installation-by-systemd.md). In the image: `hearth-confirm-boot.service`. Level 3 proves that a new version ends its trial at the first screen, and that one whose shell cannot start gives way to the previous version after three attempts; the 120 s limit is not exercised, and each attempt must end with the failure of this unit.

### Service restart and start limits

The shell is a `Type=notify` unit with a watchdog, tied to the compositor's unit and ordered after it; the start limit of `hearth-shell.service` (4 starts in 150 s, each at most 30 s long) starts `hearth-recovery.service`; the start limit that decides whether a session can run is counted on `hearth-session.service`, a system unit, whose `OnFailure=` starts the last-resort unit running Plymouth's daemon with a theme that shows `bgBase` and one English sentence ([lifecycle.md](lifecycle.md#unrecoverable-failure)). State: decided by [ADR 0015](../adr/0015-text-is-a-client-surface.md) (shell unit, recovery client and last resort). In the image: `hearth-shell.service` (`Requires=` and `After=` the compositor's unit), whose `OnFailure=` starts the recovery client; a compositor that fails is restarted within the session, and past its start limit (3 starts in 150 s) ends the user manager, and the session with it; `hearth-session.service` starts at most 3 sessions in 30 min, then `hearth-last-resort.service` shows the sentence with Plymouth and a theme of a few lines ([ADR 0008](../adr/0008-no-in-house-privileged-code.md) as amended), whose script language draws, computes and reads image files, and nothing else. Level 3 scenarios prove that a compositor that crashes, crashes while the shell starts, or hangs brings the shell back exactly once, without a new session, and that the sentence shows on every output when neither the shell nor the recovery client can draw.

### logind configuration

`HandlePowerKey=ignore`, `HandlePowerKeyLongPress=poweroff`, `HandleSuspendKey=ignore`, `HandleLidSwitch=suspend`, `HandleLidSwitchDocked=ignore` (a closed lid does not sleep the console while an external display is connected, [multi-screen.md](multi-screen.md#lid); the lid stays logind's, which is expected to re-check it when the docked state changes and to apply `HandleLidSwitch` once the last external display is gone and no docking station is attached, unverified; logind counts a system with more than one display as docked, unverified on the image, and also a docking station, unverified on target devices), `LidSwitchIgnoreInhibited=no` (the lid respects the inhibitor of a [write](lifecycle.md); logind ignores it by default, and looks at a closed lid again after each of its events, so it sleeps once the inhibitor goes: read in the source of logind 262), `IdleAction=ignore` (the shell owns idle) and `InhibitDelayMaxSec=5` ([lifecycle.md](lifecycle.md#sleep-and-wake)). State: in the image (`logind.conf.d/50-hearth.conf`); every level 3 scenario ends by holding the power key, which proves logind's long press handling; the short press, the suspend key and the lid (with and without an external display, during a write, and logind's re-check of the lid when the last external display goes while the lid is closed) are unverified until level 4.

### Backlight

The shell writes the enabled built-in panel's brightness, set from the quick access Brightness row, through logind `Session.SetBrightness("backlight", <name>, <raw>)`, allowed to the session's own seat, and `systemd-backlight@.service` restores it at boot ([feedback.md](feedback.md#brightness)). State: [ADR 0008](../adr/0008-no-in-house-privileged-code.md) covers logind for power actions only; the brightness call is a new use of it, implemented in the shell. The shell takes the backlight of sysfs the kernel ranks first (firmware, then platform, then raw) for that of the built-in panel; the match on a machine with several backlights, and the curve on real panels, are unverified.

### Audio levels and output kinds

WirePlumber keeps one level per output device, and PipeWire's default sink changes tell the shell when headphones, a TV or a Bluetooth device appears ([feedback.md](feedback.md#volume)). Headphones or a speaker that connect by Bluetooth take the sound from a built-in, display or USB output, as long as no output has been chosen by hand, which WirePlumber always prefers: it alone would leave it on a USB sound card, so the image ranks them first (`wireplumber.conf.d/50-hearth.conf`). State: the shell follows the default sink's level and changes it, through the card's route where the sink has one, tested against a private PipeWire graph whose sink has none; a route of a real card is unverified. PipeWire 1.6.12 can still drop a change of the default sink that happens while another client starts to follow it, so until the next change the shell shows and sets the level of the previous output, or none if that output is gone; it is [fixed upstream](https://gitlab.freedesktop.org/pipewire/pipewire/-/work_items/5612), not yet in a release. The kind of the output is the `port.type` of that route, read from PipeWire's code and unverified on a real card.

### Battery thresholds

UPower's `WarningLevel` thresholds are set in `/usr/lib/hearth/UPower.conf`, which a drop-in of its service names: low 15 %, critical 5 %, action 2 % with `CriticalPowerAction=PowerOff`; the shell never compares percentages itself ([feedback.md](feedback.md#battery)). State: in the image; the shell follows the display device, tested against a stand-in UPower; unverified with a real battery, since the VM twins have none.

### Charge limit

The shell turns the limit on and off with `EnableChargeThreshold` on each battery whose `ChargeThresholdSupported` is true, and shows it from `ChargeThresholdEnabled` and `ChargeEndThreshold` ([content.md](content.md#system)). UPower keeps it across restarts, and its own polkit policy allows it to the active session. State: tested against a stand-in UPower; unverified with a real battery and in the image.

### USB mounting

udisks2 mounts removable drives read-only (`ro,nosuid,nodev,noexec`) for the session user without a prompt, and reports `Drive.Removable` ([feedback.md](feedback.md#usb-drives)). State: in the image: `/usr/lib/hearth/mount_options.conf`, which `/etc/udisks2` links to, makes read-only the default and the only choice, and udisks2's own policy lets the session mount without a prompt; the level 3 services scenario mounts a USB drive from the session and checks that a writable mount is refused.

### Time and time zone

The shell sets the clock and the time zone through timedated (`SetTime`, `SetTimezone`) without a prompt ([lifecycle.md](lifecycle.md#first-boot), [content.md](content.md#settings)). State: the polkit rule is in the image; the level 3 services scenario sets the time zone from the session. `clock.rs` follows the time zone and sets it, the date and the time, tested against a fake timedated; ICU gives the names, the order and the offsets of the cities, which come from the tz database's `zone.tab`, and formats the clock, so the time shown and the time set follow the same rules. The first boot uses it; to implement: the Settings pages, which will share its editors.

While the console is connected, systemd-timesyncd keeps the clock ([content.md](content.md#language-and-region)). The shell starts it through systemd when NetworkManager reports a connection, and stops it when there is none: no boot target wants it, and it would go on asking without a network, since it only follows the links that systemd-networkd manages. timedated's `SetNTP` would not do: it enables the unit for every start, in `/etc`. timedated refuses `SetTime` while timesyncd runs, so on a network that gives no time the shell stops it, sets the time and starts it again. timesyncd would then move a clock that the player has set back forward again, to the last time it knew; a drop-in takes away the directory where it keeps it (`StateDirectory=`), which only a machine without a hardware clock needs. It is restarted at each change of network, as it only notices those that systemd-networkd tells of, and waits for up to 34 minutes between two questions. `network-time` holds while the console is connected and timesyncd has taken a time since it started, which its `NTPMessage` tells; timedated's `NTPSynchronized` stays true for hours after the network has gone and announces no change. The server is `time.cloudflare.com` ([ADR 0036](../adr/0036-networkmanager-for-an-optional-network.md)). State: in the image; the shell is tested against a fake timedated, timesyncd and systemd; the level 3 wireless scenario checks that the clock follows a time server of a network, that timesyncd stops when the console leaves it, and that a clock set back stays so on a network without one.

### Interface language

The interface language is the system locale: the shell sets it through localed (`SetLocale`) and keeps no copy in its own settings; `hearth-recovery` reads it the same way ([content.md](content.md#language-and-region), [lifecycle.md](lifecycle.md#first-boot)). State: decided by [ADR 0015](../adr/0015-text-is-a-client-surface.md) and [ADR 0030](../adr/0030-interface-translations.md). The shell reads the locale from localed and changes language as soon as it changes, in English and French; the image has the locales of both and the localed polkit rule, and the level 3 services scenario changes the language from the session. The first boot and Settings set it, and `hearth-recovery` reads it once, as it starts. Until one is chosen, the firmware's language stands for it; unverified on real firmware.

### Bluetooth

BlueZ runs on the system bus; the shell registers one agent and drives discovery and pairing ([feedback.md](feedback.md#bluetooth-pairing)). While the no-controller state shows, gamepads in pairing mode are paired without a question, one at a time ([feedback.md](feedback.md#pairing-without-a-controller)). The shell matches a BlueZ device to the controller the compositor reports, to know that it works and which one was pressed: by the Bluetooth address, which the kernel gives as `HID_UNIQ` of the input device under the reported `device` path (unverified through InputPlumber). A paired gamepad seen in pairing mode for 20 s and still not connected has lost its pairing: it is removed and paired again. The log names a device by the last two bytes of its address only. State: BlueZ is in the image and starts when an adapter appears, and again whenever it ends (unverified in the image): nobody could start it without a controller. `hearth-wireless` is the client; the shell pairs gamepads with it in the no-controller state, which the level 3 wireless scenario runs with an emulated low-energy gamepad. Settings > Controllers pairs, lists and forgets controllers and keyboards, and Settings > Sound headphones and speakers. The shell alone turns the adapters on and off, [airplane mode](content.md#airplane-mode) included, once it knows which the player wants: `/usr/lib/hearth/bluetooth.conf`, which `/etc/bluetooth/main.conf` links to, stops BlueZ from turning them on by itself (`AutoEnable=false`), or a console left in airplane mode would transmit during its start. An adapter that rfkill blocks (`PowerState` `off-blocked`) is not asked. Headphones connect through the profiles that PipeWire registers with BlueZ; the wireless scenario pairs emulated ones from the player's session and plays a sound to them. Unverified: real adapters and controllers, and controllers that do not use low energy.

### Network

NetworkManager with wpa_supplicant, on the system bus, driven by the shell over D-Bus and authorized by polkit ([content.md](content.md#network)). State: decided by [ADR 0036](../adr/0036-networkmanager-for-an-optional-network.md); the services are in the image; `hearth-wireless` is the client, with which the level 3 wireless scenario joins and forgets networks from the player's session, over the kernel's simulated radios, and turns off and on a cable that connects from the first start; Settings > Network drives it.

- **Defaults.** The image leaves Wi-Fi disabled, although NetworkManager's own default is enabled. A plugged cable connects by itself, through the one wired profile, which the image holds in `/usr/lib`; NetworkManager creates none of its own (`no-auto-default=*`). The Wi-Fi toggle is `WirelessEnabled`, which NetworkManager keeps; the wired toggle is the presence of the wired profile, whose deletion NetworkManager records in `/etc` (`<uuid>.nmmeta`). The shell stores neither.
- **Never waited for.** No boot target wants NetworkManager or systemd-resolved, which is masked in the initrd. The shell asks the bus to start the first (`StartServiceByName`), again every minute while that fails, and nothing on screen waits for it; NetworkManager starts the second when a network gives name servers. The image adds the activation file of NetworkManager, which the package lacks, and the alias `dbus-org.freedesktop.resolve1.service`. Wanted at boot, both would come before `network.target`, for which logins wait, and one that hangs would hold the first screen. systemd-networkd, which the console does not use, is masked in the initrd too: the state it leaves in `/run`, offline, would keep systemd-timesyncd from ever asking for the time.
- **No connectivity check.** `[connectivity] enabled=false`: the distribution's package turns on a periodic request to its own server.
- **No public server, no name given.** The distribution's systemd-resolved falls back on public name servers when a network gives none (`FallbackDNS=` clears them), and NetworkManager would take the console's name from the network (`hostname-mode=none`).
- **No listening service.** systemd-resolved's LLMNR and multicast DNS are off, under the rule of [ADR 0020](../adr/0020-offline-first-and-player-engines.md) that nothing of the console listens.
- **polkit.** For the session user, without a prompt: `org.freedesktop.NetworkManager.enable-disable-wifi`, `network-control`, `wifi.scan` and `settings.modify.system`.
- **Saved networks** are system connections, in files that only root reads, on the state partition; a factory reset deletes them with it. They are not encrypted, and the polkit rule lets the processes of the player's session read them, passwords included, through NetworkManager; a game's sandbox does not reach the system bus. The log holds no network name.
- **No secret agent.** The shell registers none, so that a password NetworkManager wants outside a join fails silently. A join passes the password with the connection.
- **Joining.** A new connection is added in memory and saved only once it is active, so that a failed or cancelled one leaves nothing; a new password for a saved network replaces the old one only then. A hidden network is first searched by its name (`RequestScan` with `ssids`), which tells whether it asks for a password; the search ends after two scans or 60 s, and the profile is marked hidden. Each step of the address configuration has a limit of 20 s, and the whole join 60 s.
- **Failures** come from the device's `StateReason`: no secrets (wrong password), `SSID_NOT_FOUND` (out of range), the IP configuration and DHCP reasons (no address), anything else (other). A wrong password is recognised with WPA2 and WPA3 on the simulated radio; unverified on real drivers.
- **Disconnect** turns off the profile's `autoconnect` and deactivates the connection, so that another known network may still be joined; Connect turns it on again.
- **Reading.** Names are bytes, not text: the shell keeps the bytes and shows a cleaned form (invalid UTF-8 replaced; control, invisible and direction characters removed).
- **Radio rules.** Without a country, some channels are searched passively or not used, so a network may be missing. How the console learns its country is open.

Unverified: that NetworkManager's own searches while disconnected do not disturb a game.

### Update source

systemd-sysupdate transfer definitions for the `/usr` image, its verity data and the unified kernel image, with the source on the USB drive that udisks2 mounted. The shell drives them through `org.freedesktop.sysupdate1` and its `Job.Progress` ([lifecycle.md](lifecycle.md#update)). State: decided by [ADR 0028](../adr/0028-updates-and-installation-by-systemd.md). In the image: the transfer definitions, which read `/run/hearth/update`, a link that the player's session makes to the drive udisks2 mounted; level 3 proves an update from a USB drive that the player's session starts. `hearth-update-prepare.service` frees the slot of an interrupted or failed update; level 3 cuts the power at random instants of an update and proves that the console starts with the player's data and that a later attempt succeeds. `hearth-update-discard.service` removes at start an update whose kernel image a power cut left unusable; level 3 empties the kernel image of a first update and proves that a second one succeeds. An attempt after a rollback is not covered yet. The shell offers the update of a drive and applies it from Settings > System > System update; level 3 applies every update there with a gamepad. To implement: the battery's level before an update.

The component `online` of systemd-sysupdate has the same transfers with the latest release on GitHub as their source ([ADR 0049](../adr/0049-updates-over-the-network.md)). In the image; level 3 downloads, checks and starts an update from a server that answers in place of GitHub. The shell looks there by itself while "Look for updates" is on. Unverified: a download from GitHub itself, which needs a first release.

### Update authenticity

An update read from a USB drive or downloaded is checked before it can be started, so that a damaged update is reported as such ([lifecycle.md](lifecycle.md#update)). State: decided by [ADR 0028](../adr/0028-updates-and-installation-by-systemd.md): a signed `SHA256SUMS`, checked by systemd-sysupdate, which treats the drive as a download source. In the image, with a public key made for each build tree, or the one of a release ([ADR 0060](../adr/0060-releases-signed-outside-ci.md)); the release key does not exist yet. dm-verity refuses every block that does not match the kernel image's root hash: in the image; level 3 covers damage that keeps `/usr` from being mounted ([ADR 0027](../adr/0027-verified-system-in-two-slots.md)).

### Factory reset request

systemd's `systemd-factory-reset-request.service` requests a factory reset for the next boot, after `hearth-update-prepare.service` ([ADR 0028](../adr/0028-updates-and-installation-by-systemd.md)), so that systemd-repart re-creates the state partition (`FactoryReset=yes`) before it is mounted; the unit then restarts the console ([lifecycle.md](lifecycle.md#factory-reset)). State: in the image; requested from Settings. Level 3 goes there with a gamepad while an update is being written, and proves that the same version starts again without the player's data, and leads to the first boot.

### Installation service

`hearth-install@<disk>.service` runs systemd-repart over its Varlink interface `io.systemd.Repart`, with the image's install definitions: `CopyBlocks=auto` for `/usr` and its hash tree, `CopyFiles=` for the boot partition and for the state that the shell leaves in `/run/hearth-install/state`, such as the chosen language. The unit first reads all of `/usr` through dm-verity, so that a damaged medium stops the installation before the disk is erased (unverified with a damaged medium). Its progress is in `/run/hearth-install/progress`, as JSON texts that each start with the byte 0x1E (RFC 7464); whether it succeeded is the unit's result. It refuses the disk the system runs from. The shell lists the disks through udisks2; disks smaller than the minimum and the boot drive are not offered ([lifecycle.md](lifecycle.md#installation)). State: decided by [ADR 0028](../adr/0028-updates-and-installation-by-systemd.md). In the image; level 3 installs from a USB drive with a gamepad, from the choice of the language to the end, on a disk that held the same version, then restarts the machine from that disk. The Power off that ends the installer, a failed write and a shell that restarts meanwhile are covered by unit tests only.

### Installer detection

The kernel command line holds `hearth.installer` when the installer profile of the kernel image started, which only the installation medium does by itself ([lifecycle.md](lifecycle.md#installation)). State: decided by [ADR 0028](../adr/0028-updates-and-installation-by-systemd.md), in the image; the shell reads it.

### polkit rules

For the session user, without a prompt: logind power and inhibitors (already granted to the active local session; verified only in the documentation); timedated `set-time` and `set-timezone`; NetworkManager's `settings.modify.system` ([Network](#network)); localed `set-locale`; `org.freedesktop.systemd1.manage-units` limited to `hearth-update-prepare.service` and `systemd-factory-reset-request.service`, and to restarting and stopping `systemd-timesyncd.service`; `hearth-install@.service`, which refuses to start outside the installer ([ADR 0028](../adr/0028-updates-and-installation-by-systemd.md)); udisks2's own policy already lets the active local session mount removable drives. State: `usr/share/polkit-1/rules.d/50-hearth.rules` holds all of them.

### Log size

journald keeps the shell's and the game host's logs under a size limit, so that logs never take the space of games and saves; no screen shows them ([content.md](content.md#storage), [review-checklist.md](review-checklist.md)). State: in the image: persistent logs, at most 256 MB.

## Library and packages

### Supported file types

The list of extensions in the import help is generated from the systems the console supports ([content.md](content.md#import-help)). State: specified in [ADR 0018](../adr/0018-game-library.md); `hearth_library::extensions` returns the list for the systems that have an engine.

### Duplicate detection before copying

Before copying, a candidate whose name and size match a game imported earlier is marked "Already on the console"; during the copy the game id (SHA-256) decides ([content.md](content.md#import)). State: implemented in `hearth-library` ([ADR 0018](../adr/0018-game-library.md)); the heuristic is unverified on real collections.

### Player profiles

The library lists the profiles, oldest first, with the current one, adds, renames and removes them, changes their picture, makes one current, and gives a game's history and saves by profile ([content.md](content.md#profiles)). State: implemented in `hearth-library` ([ADR 0029](../adr/0029-player-profiles.md)).

### Package format

A `.hearth` package carries its title and art, an integrity check and the package format it uses, so that the import can report "Damaged file" and "Needs a newer Hearth" ([content.md](content.md#import)). State: format 1 is specified in [ADR 0018](../adr/0018-game-library.md); the reader runs in the user process ([ADR 0008](../adr/0008-no-in-house-privileged-code.md)) and is tested at level 1 with every truncation and a byte change at every third offset of a package.
