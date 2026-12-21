# Technical needs

What the shell needs from other components, gathered from the design documents so that each owner can see its share. Each need names what is required, why (a link to the section that depends on it) and its current state: whether an interface in [`protocols/`](../../protocols/README.md) or a decision in [`docs/adr/`](../adr/README.md) already covers it. "Unverified" marks what has not been checked against the pinned versions of systemd, InputPlumber or BlueZ. A need that waits for a decision is also an [open question](README.md#open-questions).

## Compositor and shell protocol

### Boot screen hand-off

From its first frame until the shell's first frame, the compositor shows the boot screen (`bgBase`, the wordmark centred after panel transform) on every output instead of black, and cross-fades to the shell's toplevel in `durationSlow` when it maps ([lifecycle.md](lifecycle.md#boot)). State: not in [`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml), which has outputs show black when no shell is bound. The compositor parses no fonts ([ADR 0006](../adr/0006-in-house-smithay-compositor.md)), so how it shows the wordmark is [open question 9](README.md#open-questions). Taking over from whatever draws the splash before the compositor without a black frame is unverified.

### Last frame kept across a shell restart

While no `hearth_shell_v1` object is bound, the compositor keeps the last frame of the shell's toplevels on each output and keeps a foreground game running and visible, so that a shell restart is invisible ([lifecycle.md](lifecycle.md#unrecoverable-failure)). State: the protocol currently says outputs whose foreground is home show black; it must change.

### Output power and dimming

A request such as `set_output_state(output, state, duration_ms)` with the states `on`, `dimmed` (the picture at `idleDimLevel`) and `off` (fade to black, then DPMS off), and a `done` event once the fade ends. The shell uses `dimmed` only for outputs without a backlight it controls; for internal panels it lowers the backlight itself ([lifecycle.md](lifecycle.md#idle), [Backlight](#backlight)). Sleep and wake use `off` and `on` ([lifecycle.md](lifecycle.md#sleep-and-wake)). State: not in `hearth-shell-v1`.

### Failure screen

When `hearth-shell.service` enters the failed state, the compositor shows the failure screen on the primary output and the boot screen on the others, reads `accept`, `action` (Y) and `back` from InputPlumber (intercept mode 3) and the keyboard, and acts: logind `Reboot`, or `hearth-factory-reset.service` then `Reboot`; it withdraws the screen when the shell unit is active again ([lifecycle.md](lifecycle.md#unrecoverable-failure)). State: not specified. [ADR 0006](../adr/0006-in-house-smithay-compositor.md) keeps fonts out of the compositor, so the text of the screen is [open question 9](README.md#open-questions).

### Controller list and player order

The compositor reports to the shell each controller that holds a player slot: a stable id, its name as the device reports it, its player number, the device path (to match UPower batteries) and its connection (USB, Bluetooth); it reports every connect and disconnect, including a loss during play ([feedback.md](feedback.md#controllers), [content.md](content.md#controllers)). The shell never opens an input device ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)). State: not in `hearth-shell-v1`; the matching of UPower devices to controllers is unverified.

### Player order request

A request through which the shell sets the order of the players after the player has pressed A on each controller in turn ([content.md](content.md#change-player-order)). State: [engine input](../../protocols/engine-input.md) defines player 1 as the oldest connected gamepad, with no override; the override must be specified there and in `hearth-shell-v1`.

### Controller family

The family of the active controller, so that hints show the matching button glyphs ([interaction.md](interaction.md#button-glyphs)). State: `hearth_shell_v1.button_labels`, from the udev property `HEARTH_BUTTON_LABELS` that the image's hwdb sets ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md); the udev lookup is unverified until level 3).

### Raw input of one controller

Button and axis events of a single controller, for the test page ([content.md](content.md#controller-page)). State: not in `hearth-shell-v1`; until it exists the page is not shipped.

### Mute and brightness keys

`system_key` values `mute`, `brightness_up` and `brightness_down`, for devices that have such keys ([feedback.md](feedback.md#volume-and-brightness)). State: the enum has `volume_up`, `volume_down` and `power` only.

### Primary output choice

A request carrying the player's choice of primary output ([feedback.md](feedback.md#displays), [multi-screen.md](multi-screen.md#arrangement)). State: `hearth_shell_v1.set_primary_output`, sent by the shell after every bind; the compositor keeps it across shell restarts until that output is disconnected ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)).

### Screen layout request

A request through which the shell asks for a layout of a two-screen game on one output ([multi-screen.md](multi-screen.md#one-output)). State: [`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml) fixes side by side; [open question 2](README.md#open-questions).

### Idle signal during play

During play the shell receives no input, so it cannot tell that the player is idle; the compositor, which sees all input, would report it, for example through `ext-idle-notify-v1` (unverified). It is needed only to blank a secondary output ([multi-screen.md](multi-screen.md#secondary-output-during-a-one-screen-game)); no idle timer runs during play ([lifecycle.md](lifecycle.md#idle)). State: decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md) (`ext-idle-notify-v1`, controller input counted in every intercept mode), implemented in M4.

### HOME and quick button during a game

Delivery of the device's quick button, and of the keyboard's Super key, to the shell while a game has focus ([interaction.md](interaction.md#actions)). State: `quick` reaches the shell in every state like `guide`, and Super is sent as `guide` ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)); how InputPlumber delivers the quick button in pass mode is unverified until the image runs the Steam Deck controller twin.

## Game host (hearth-emu, org.hearth.Game1)

### Picture settings

The game host draws the picture, its sharpness, the fill of the bars and "Fill the screen", so it must receive these settings from the shell ([experience.md](experience.md#the-game-picture), [content.md](content.md#display)). State: [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) has `Pause`, `Resume`, `State` and `PlayTime` only; [open question 3](README.md#open-questions).

### Atomic saves

`hearth-emu` writes a save to a temporary file, then renames it, so that the last save is intact after a crash or a power cut ([experience.md](experience.md#notices), [lifecycle.md](lifecycle.md#power-off-and-restart)). State: decided in [ADR 0013](../adr/0013-game-saves.md) and stated in [engine-manifest.md](../../protocols/engine-manifest.md#saves): two generations, each written, synced and renamed into place; durable within 5 s of the game writing it and before `Pause()` returns.

### Save failure report

The game host reports that a save could not be written, and why (no space or another cause), and retries at its next write ([feedback.md](feedback.md#storage)). State: not in `org.hearth.Game1`; the exit statuses of [engine-manifest.md](../../protocols/engine-manifest.md#exit-statuses) cover exits only.

### Rumble

Vibration of the controller from the game, forwarded by the game host and InputPlumber ([content.md](content.md#controllers)). State: not specified; unverified.

## System image and services

### Boot loader and kernel command line

systemd-boot with `timeout 0` and the editor off; a kernel command line that prints nothing (`quiet loglevel=3 systemd.show_status=false rd.udev.log_level=3 vt.global_cursor_default=0`); boot counting with 3 tries on every unified kernel image, the `+3` suffix written by sysupdate ([lifecycle.md](lifecycle.md#boot)). State: [ADR 0001](../adr/0001-mkosi-on-pinned-arch.md) places boot counting in the image; the settings themselves are not written.

### Boot splash before the compositor

No black frame and no flicker between the firmware's logo and the shell's first frame, and the same screen on restart and power off ([lifecycle.md](lifecycle.md#boot), [lifecycle.md](lifecycle.md#power-off-and-restart)). The boot screen shows only the Wordmark, drawn from the interface typeface and the `bgBase` colour. State: which component draws it before the compositor runs is [open question 8](README.md#open-questions); it needs an ADR.

### Boot confirmation

`boot-complete.target` is reached only after the shell's first frame: a oneshot system unit ordered `Before=boot-complete.target`, which the shell triggers over D-Bus (a polkit rule limited to that unit). On a trial boot only (`systemd-bless-boot` status `indeterminate`), a unit restarts the machine if the target is not reached within 120 s ([lifecycle.md](lifecycle.md#boot)). State: [ADR 0001](../adr/0001-mkosi-on-pinned-arch.md) covers boot counting and rollback only; this unit wiring is a new need, unverified.

### Service restart limits

`hearth-shell.service` with `Restart=always`, `RestartSec=1`, `StartLimitIntervalSec=60`, `StartLimitBurst=4`; the compositor unit with the same limit and an `OnFailure=` that reaches a system unit able to show the message of case 3 ([lifecycle.md](lifecycle.md#unrecoverable-failure)). State: not written; how a user unit's failure reaches a system unit is unverified.

### logind configuration

`HandlePowerKey=ignore`, `HandlePowerKeyLongPress=poweroff`, `HandleSuspendKey=ignore`, `HandleLidSwitch=suspend`, `IdleAction=ignore` (the shell owns idle) and `InhibitDelayMaxSec=5` ([lifecycle.md](lifecycle.md#sleep-and-wake)). State: `hearth-shell-v1` and [ADR 0011](../adr/0011-input-focus-in-the-compositor.md) assume the power key settings; none is written.

### Backlight

The shell writes the primary panel's brightness through logind `Session.SetBrightness("backlight", <name>, <raw>)`, allowed to the session's own seat, and `systemd-backlight@.service` restores it at boot ([feedback.md](feedback.md#brightness), [lifecycle.md](lifecycle.md#idle)). State: [ADR 0008](../adr/0008-no-in-house-privileged-code.md) covers logind for power actions only; the brightness call is a new use of it, and matching a backlight to an output and the curve on real panels are unverified.

### Audio levels and output kinds

WirePlumber keeps one level per output device, and PipeWire's default sink changes tell the shell when headphones, a TV or a Bluetooth device appears ([feedback.md](feedback.md#volume)). Telling the kinds apart from node properties (`device.form-factor`, port type) is unverified.

### Battery thresholds

UPower's `WarningLevel` thresholds are set in `/etc/UPower/UPower.conf`: low 15 %, critical 5 %, action 2 % with `CriticalPowerAction=PowerOff`; the shell never compares percentages itself ([feedback.md](feedback.md#battery)). State: not written in the image.

### USB mounting

udisks2 mounts removable drives read-only (`ro,nosuid,nodev,noexec`) for the session user without a prompt, and reports `Drive.Removable` ([feedback.md](feedback.md#usb-drives)). State: the polkit rule is not written; unverified.

### Time and time zone

The shell sets the clock and the time zone through timedated (`SetTime`, `SetTimezone`) without a prompt ([lifecycle.md](lifecycle.md#first-boot), [content.md](content.md#settings)). State: the polkit rule is not written.

### Bluetooth

BlueZ runs on the system bus; the shell registers one agent and drives discovery and pairing ([feedback.md](feedback.md#bluetooth-pairing)). The first gamepad-class device in pairing mode is paired without a question while the first-boot controller step shows ([lifecycle.md](lifecycle.md#first-boot)). State: not specified beyond the design; unverified.

### Update source

systemd-sysupdate transfer definitions for the `/usr` image, its verity data and the unified kernel image, with the source on the USB drive that udisks2 mounted. Preferred: `org.freedesktop.sysupdate1` with a per-call source path and `Job.Progress`; whether it accepts a source path is unverified. Fallback: a template unit `hearth-update@<escaped mount path>.service` running `systemd-sysupdate --transfer-source=<path> update`, with progress in the unit's status text ([lifecycle.md](lifecycle.md#update)). State: [ADR 0008](../adr/0008-no-in-house-privileged-code.md) allows either path.

### Update authenticity

An update read from a USB drive is checked before it is written, so that a damaged update is reported as such ([lifecycle.md](lifecycle.md#update)). State: [ADR 0001](../adr/0001-mkosi-on-pinned-arch.md) records that sysupdate's `Verify=` applies only to downloaded sources and that trust comes from the signed image and dm-verity at boot; an early check, for example a signed `SHA256SUMS`, is a convenience whose form is open.

### Factory reset request

`hearth-factory-reset.service` requests a factory reset for the next boot (systemd 258's request, unverified in the pinned snapshot), so that systemd-repart re-creates `/var` (`FactoryReset=yes`) before it is mounted; the shell then calls logind `Reboot` ([lifecycle.md](lifecycle.md#factory-reset)). State: not written.

### Installation unit

`hearth-install@<disk>.service` runs systemd-repart with the image's install definitions (`CopyBlocks=auto` for `/usr` and verity, the ESP with systemd-boot and the kernel image), a fresh `/var` holding the chosen language, and reports progress through the unit's status text (unverified). It refuses a disk smaller than the minimum and the boot drive itself ([lifecycle.md](lifecycle.md#installation)). State: [ADR 0008](../adr/0008-no-in-house-privileged-code.md) names the unit; the definitions are not written.

### Installer detection

The shell reads `LoaderDevicePartUUID` (readable by the session user, unverified) and udisks2's `Drive.Removable` to know that it runs from a USB drive ([lifecycle.md](lifecycle.md#installation)).

### polkit rules

For the session user, without a prompt: logind power and inhibitors (already granted to the active local session; verified only in the documentation); timedated `set-time` and `set-timezone`; `org.freedesktop.systemd1.manage-units` limited to `hearth-install@*.service`, `hearth-update@*.service`, `hearth-factory-reset.service` and the boot-confirmation unit; `org.freedesktop.sysupdate1` update actions if that path is used ([ADR 0008](../adr/0008-no-in-house-privileged-code.md)). State: not written.

### Log size

journald keeps the shell's and the game host's logs under a size limit, so that logs never take the space of games and saves; no screen shows them ([content.md](content.md#storage), [review-checklist.md](review-checklist.md)). State: not written.

## Library and packages

### Supported file types

The list of extensions in the import help is generated from the systems the console supports ([content.md](content.md#import-help)). State: [engine-manifest.md](../../protocols/engine-manifest.md#system-ids) lists system ids; a list of extensions per system is not specified.

### Duplicate detection before copying

Before copying, a candidate whose name and size match a game imported earlier is marked "Already on the console"; during the copy the game id (SHA-256) decides ([content.md](content.md#import)). State: the heuristic is unverified; the game id is in [engine-manifest.md](../../protocols/engine-manifest.md#game-ids).

### Package format

A `.hearth` package carries its title and art, an integrity check and the version of Hearth that made it, so that the import can report "Damaged file" and "Needs a newer Hearth" ([content.md](content.md#import)). State: no format is specified; the package reader is fuzzed at level 1 of [ADR 0005](../adr/0005-four-level-cloud-validation.md) and runs in the user process ([ADR 0008](../adr/0008-no-in-house-privileged-code.md)).
