# System feedback

How the shell reports hardware and system events: notices, the level indicator, and the few events that pause a game. Layers and templates are those of [templates.md](templates.md); strings are the English source. `<title>` is the game's title, `<n>` a player number, `<name>` a name reported by the device. The shell never opens an input device ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)): hardware facts come from the compositor over [`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml) and from UPower, BlueZ, udisks2, logind and PipeWire over D-Bus or their client libraries.

## Notice rules

### Anatomy

A notice is the [Notice component](design-system.md#components) on the notice layer, its sentence in `textPrimary`. A controller notice shows the player's numbered dot (`accent`, player number, `playerDot` across) instead of an icon; the dot or icon sits in an `iconSize` box, so the sentences of all notices start at the same x. A notice is one sentence with no final full stop. Text wraps: English strings are written to fit two lines at `noticeMaxWidth`, and a long one takes a third line in the narrower space beside quick access.

| Tone | Icon colour | Use |
|---|---|---|
| info | `textPrimary` | Connections, removals, outputs |
| success | `success` | Charging, charged |
| warning | `warning` | Low battery, storage almost full, unreadable drive |
| danger | `danger` | Failed save, game failures ([experience.md](experience.md#notices)) |

### Classes, durations and sound

| Class | Examples | Duration | Sound, outside a game |
|---|---|---|---|
| Info | Controller connected, USB drive connected, display changed | 3 s (6 s for two-part sentences) | `notice` |
| Warning | Battery low, controller battery low, storage almost full | 6 s | `notice` |
| Failure | Save failed, game crashed and the other notices of [experience.md](experience.md#notices) | 6 s | `error` |
| Interrupting | Battery critical, controller lost during a game | T6 Dialog or quick access, until answered | `error` with the dialog |

Durations are timers of the Rust state, counted from the moment the notice is on screen. No interface sound plays while a game is in the foreground ([design-system.md](design-system.md#sound)): notices shown during play are silent. Sounds of a dialog over quick access play, as those of quick access do.

### Stacking and queueing

- At most three notices, newest on top, `space2` apart (stacked downward from `marginTop`). Failure notices go above info and warning notices whatever their age.
- A fourth notice removes the oldest info notice at once (fade, `durationFast`). If the three visible are warnings or failures, the new notice waits; a waiting info notice is dropped once its own duration has passed.
- Each notice has a key: its kind and subject (a controller slot, a drive, a game, the battery). A notice whose key is visible replaces the text in place (cross-fade, `durationFast`), restarts the timer, and plays no sound. "Controller 2 disconnected" then "Controller 2 connected" therefore show as one notice.
- For 5 s after the first home frame and after waking, controller connection notices are not shown: controllers reconnecting then are expected. The controllers at the bottom left of Home show them.
- On sleep, every notice and the level indicator are withdrawn; deferred notices are kept, and the result of an import, when it was still shown, shows again after the wake: with the lid closed, the console sleeps as soon as the import ends. After a shell restart nothing is re-shown except the critical battery dialog, whose condition is evaluated again.

### Placement

Top right of the primary output, at the level indicator's place: top `marginTop`, right edge at W − `marginX`, over the right group of Home's status bar, which is hidden under them while a notice shows, as under the level indicator. While quick access is open, notices stack to the left of the panel instead, their right edge at W − `overlayPanelWidth` − `space4` and their width at most the space between `marginX` and that edge: they never cover the menu. Stacked notices go downward, `space2` apart, and share the width of the widest. A notice and the [level indicator](#level-indicator) never show together: while the indicator shows, it replaces the notices (they are hidden, their timers stopped), and they come back when it hides, for the time they had left. Notices keep their place while a panel opened from the left is open. The notice layer is above dialogs and the scrim. Secondary outputs never show notices or the level indicator ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml) places both on the primary output).

Motion: in, fade (`durationBase`, `easingEnter`) and drop by `noticeDrop` to its place on a spring ([design-system.md](design-system.md#motion)); out, fade (`durationBase`, `easingExit`); others move to their new place (`durationBase`, `easingMove`). Reduced motion: fades only.

### During a game

A notice is shown during play when it concerns the play itself; housekeeping is deferred.

| Shown during play (silent) | Deferred to the next time home or quick access appears | Dropped during play |
|---|---|---|
| Level indicator, battery low and almost empty, controller connected, disconnected and low battery, audio output changed, display changed, USB drive connected, save failed, a picture taken or not | Storage almost full, storage full, an update online (until home appears, [lifecycle.md](lifecycle.md#update)) | Charging, battery charged |

A deferred notice is dropped if its condition no longer holds when it would show. Deferred notices show once, in event order, after the quick access slide or the home transition ends.

### What never interrupts

A network never interrupts: see [Network](#network). Notices never take focus, never dim the screen and never pause a game. Two events pause a running game without the player asking, each until its dialog closes: battery critical, and any player's controller lost during play (no setting turns this off). A change of display never pauses ([multi-screen.md](multi-screen.md#game-continuity)). Nothing else opens a dialog or takes focus while a game is in the foreground.

## Volume and brightness

The interface changes these two values only in [quick access](experience.md#quick-access). The keys below change them too and show the indicator; neither is a second place in the interface.

### Level indicator

Layer: the [LevelIndicator component](design-system.md#components), top right of the primary output at `marginTop` and `marginX`, the place notices also use. It never takes focus. It sits over the right group of Home's status bar (Wi-Fi, battery, time), which is hidden under it while the indicator is shown, and it replaces the [notices](#placement) while it shows. It shows on every screen, in game included, appears with a `durationFast` fade, and fades out (`durationBase`) 1.5 s after the last change. One indicator at a time: a change of the other level replaces its content.

It is not shown while [quick access](experience.md#quick-access) is open: its Volume and Brightness rows show the value and move instead, and the rows nudge at a limit.

A notice that arrives while the indicator shows waits for the indicator to hide, then as for [room](#stacking-and-queueing), and shows for its full time. The keys do nothing while the level they change does not exist (no audio output, no backlight), while the console sleeps and once it shuts down; a key pressed within 500 ms of waking is [swallowed](lifecycle.md#sleep-and-wake) like any other, and so is one that lights a [dimmed or dark screen](lifecycle.md#idle). A level key belongs to no layer: held, it goes on repeating across a change of layer, where a direction stops. The indicator is withdrawn when its level goes.

State: implemented in the shell, for the volume, mute and brightness keys. Unverified: the keys of a real device.

### Volume

| | |
|---|---|
| Source | `hearth_shell_v1.system_key` `volume_up`, `volume_down` (keyboards, TV remotes and device keys through libinput; devices InputPlumber manages through its [virtual keyboard](technical-needs.md#volume-keys-of-a-managed-device)) |
| Owner | WirePlumber keeps the level of each output device; the shell sets the default sink's volume ([`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml)). Each output (speakers, headphones, TV, Bluetooth) keeps its own level. |
| Steps | 5 % steps, 0 to 100, on the perceptual (cubic) scale WirePlumber exposes, unverified. A held key repeats as [navigation repeat](interaction.md#navigation-repeat) does. |
| Limits | At 100 or 0 a further press nudges the indicator by `boundaryNudge` and plays `boundary` outside a game. |
| Mute | Level 0 is silent and shows the `speaker-x` icon. A `mute` key, where the device has one, toggles mute and keeps the level; volume up while muted unmutes at the kept level plus one step; volume down while muted lowers the kept level and stays muted. Needs a `mute` system key ([technical-needs.md](technical-needs.md#mute-and-brightness-keys)). |
| Sound | `move` at the new level, the `mute` key that unmutes included, outside a game only; none while muted. |
| Strings | Value: the number. Muted: "Muted". |

Audio output changed (headphones plugged, Bluetooth audio connected, TV audio appeared), source PipeWire default sink change: info notice, icon `speaker-high`, 3 s, shown during play, once the output has held for 1 s: the sound server passes by others on its way to it. None for the output of the start. When a display change moves the audio output as well, only the [display notice](#displays) shows: it implies that the audio moved, and the audio notice is not shown for a move to or from a display within 5 s. A change made with the Screen row or in Screen arrangement shows neither notice: the player made it and sees it.

| Output kind | String |
|---|---|
| Built-in speakers | "Sound: console speakers" |
| Headphone jack, USB headset | "Sound: headphones" |
| Display audio | "Sound: <name>" (the display's name, else "Sound: TV") |
| Bluetooth, and any other | "Sound: <name>" |

The kind is the `port.type` of the active route of the sink's card, but for a Bluetooth device; the names are the description of the card, or of a sink that has none, and, for a display, the `device.product.name` of the route. Unverified on real cards.

### Brightness

| | |
|---|---|
| Source | Brightness keys where the device has them, as `system_key` `brightness_up`, `brightness_down` ([technical-needs.md](technical-needs.md#mute-and-brightness-keys)); otherwise only quick access changes it. |
| Device | The backlight of the enabled built-in panel, primary or not, under `/sys/class/backlight/` (read). Without an enabled built-in panel that has a backlight, the keys do nothing and the Brightness row is hidden. Matching a backlight to a panel when there are several is unverified; several enabled built-in panels follow the same percentage (unverified). |
| Write | logind `org.freedesktop.login1.Session.SetBrightness("backlight", <name>, <raw>)`, allowed to the session's own seat without root. Restored at boot by `systemd-backlight@.service`. |
| Steps | 5 % steps, 5 to 100: the panel is never turned off by brightness. Raw value `max(1, round(max_brightness × (p/100)²))`, unverified on real panels. Repeat as volume. |
| Limits, sound | As volume. |
| Strings | Value: the number. |

## Battery

Source: UPower's display device (`/org/freedesktop/UPower/devices/DisplayDevice`): `IsPresent`, `Type`, `Percentage`, `State`, `WarningLevel`, `TimeToEmpty`. The thresholds are UPower's (`/usr/lib/hearth/UPower.conf`, [technical-needs.md](technical-needs.md#battery-thresholds)); the shell follows `WarningLevel` for everything in this section. It compares the percentage itself only where an update or an installation asks for a charge of its own ([lifecycle.md](lifecycle.md#update)). Without a battery (`IsPresent` false or `Type` not battery) nothing in this section exists and the status bar shows no battery.

Status area: battery icon filled in five steps, the nearest quarter of the charge, then the percentage; the icon in `warning` at low and in `danger` at critical, `battery-charging` while charging.

| Event (UPower) | Layer | String | Duration | Home | Game |
|---|---|---|---|---|---|
| `WarningLevel` low (15 %), discharging | Notice, warning, `battery-low` icon | "Battery low: <p> %" | 6 s | yes | yes |
| `WarningLevel` critical (5 %), discharging | T6 Dialog, see below | | until answered | yes | pauses the game |
| Each further percent after the dialog was closed | Notice, warning | "Battery almost empty: <p> %" | 6 s | yes | yes |
| `State` charging or pending-charge, from discharging | Notice, success, `battery-charging` icon | "Charging: <p> %" | 3 s | yes | dropped |
| `State` fully-charged, once per connection of the charger | Notice, success | "Battery charged" | 3 s | yes | dropped |

Low and critical each show once per discharge; charging resets them. A shell that starts on a low battery only colours the icon, since it cannot tell a power on from its own restart; from the critical level, it warns. An unknown `State` keeps the one before it. Connecting the charger during a game withdraws a battery warning that still shows. All on the primary output.

### Critical battery

1. With a game in the foreground, under quick access or not, the shell pauses it (`Pause()`, then `FreezeUnit`), so the cartridge save is written, until the dialog closes. On home, settings, first boot or the installer, nothing is paused.
2. A T6 Dialog opens over what shows, titled "Battery almost empty". Its body and buttons depend on the situation; focus is on the safe choice:

   | Situation | Body | Buttons |
   |---|---|---|
   | Sleep available | In a game: "The game is paused. Connect the charger, or the console will sleep in <s> s." Elsewhere: "Connect the charger, or the console will sleep in <s> s." | "Sleep" (focused), then "Keep playing" when a game is paused under the dialog, otherwise "Cancel" |
   | Sleep unavailable (first boot, the installer, devices that cannot sleep) | As above with "power off" for "sleep"; in a game it adds "Progress since the game's last save will be lost." | "Keep playing" or "Cancel" (focused), the safe choice, then "Power off" |
   | A write in progress ([System events](navigation.md#system-events)) | "Connect the charger now." | "OK" (focused) |

   The count starts at 60 and updates each second. If sleep becomes available or unavailable, or a write starts or ends, while the dialog is open, it starts anew: its own body and buttons, focus on the safe choice, a new count, and a screen that lights if it was [dimmed or off](lifecycle.md#idle). "Keep playing" closes the layers and resumes the game (Playing); "Cancel" and "OK" close the dialog. B closes the dialog only, one level, like [Controller lost](#controller-lost-during-a-game): the game resumes, under quick access when it was open. HOME goes home; held, or `quick`: [Exceptions to quick access](navigation.md#exceptions-to-quick-access).
3. At zero, or on "Sleep" or "Power off": the shell requests sleep from logind, or power off where sleep is unavailable; when sleep starts, the layers close as [Closing layers](navigation.md#navigation-stack) states. If logind refuses, the dialog stays and the notice "The console couldn't go to sleep" or "The console couldn't power off" shows ([lifecycle.md](lifecycle.md#sleep-and-wake)); the count, which stands still until logind answers, starts again. On waking, if the battery is still critical and discharging, the dialog opens again with a new count. During a write there is no count.
4. Charger connected while the dialog is open: the dialog closes and the "Charging" notice shows; the place under the dialog shows, focus as it was, without waiting for the answer to a request that the dialog made, and a game in the foreground resumes, unless no controller is left: the [no-controller state](#no-controller) then opens and keeps it paused.
5. Once the dialog is closed without sleeping, it does not return during this discharge; the per-percent notice replaces it.
6. At UPower's action level (2 %), UPower powers off through logind (`CriticalPowerAction=PowerOff`), during a write too. The shell holds a logind delay inhibitor (`shutdown:sleep`) for the whole session; on `PrepareForShutdown(true)` or `PrepareForSleep(true)` it pauses a running game (save written, 2 s at most), then releases the lock. The power-off sequence is in [lifecycle.md](lifecycle.md#power-off-and-restart).

Sound: `error` when the dialog opens.

## Controllers

Source: the compositor, the only InputPlumber client, reports controllers to the shell ([technical-needs.md](technical-needs.md#controller-list-and-player-order)). Controller batteries come from UPower devices of type gaming input, matched to a controller through the device path the compositor reports, or by the Bluetooth address for one that BlueZ reads (unverified on a controller).

Player numbers are the compositor's ([ADR 0023](../adr/0023-controllers-in-the-shell-protocol.md)) and games follow them ([engine input](../../protocols/engine-input.md)): a controller takes the lowest free number; during a game a freed number goes to the next gamepad that appears; when InputPlumber restarts, each controller comes back to its place; and outside a game the numbers are closed up and a handheld's built-in controls are the last player. Player 1 is therefore the oldest gamepad the player connected, or the built-in controls while there is none; a gamepad connected during a game goes before them when the game ends. Home shows, at the bottom left, one `game-controller` icon, then one numbered dot per player, in order ([Home](experience.md#home)). The player can reorder players in Settings > Controllers ([content.md](content.md#change-player-order)).

| Event | Layer | String | Duration | Home | Game |
|---|---|---|---|---|---|
| Controller connected | Notice, player dot | "Controller <n> connected" | 3 s | yes | yes |
| Controller disconnected, not playing | Notice, info, `game-controller` icon | "Controller <n> disconnected" | 3 s | yes | — |
| Controller battery low (UPower `WarningLevel` low, or `BatteryLevel` low for devices that report levels only) | Notice, warning, `battery-low` icon | "Controller <n> battery low" | 6 s | yes | yes |
| Controller lost during play | T6 Dialog, below | | until answered | — | pauses |

Low battery shows once per controller per connection.

### No controller

Whenever no device can drive the interface (no gamepad and no keyboard), and after the same 5 s grace as controller notices, counted from the first screen (home, or a step of the first boot or of the installer) and from waking, so that controllers reconnecting at boot or after waking never flash it (they get 20 s when InputPlumber went away, `controllers_interrupted`, as it may take 15 s to be started again: the game goes on meanwhile, but one that the critical battery dialog paused waits for them), the no-controller state shows over the current screen on the primary output: home, the library, Settings, a first-boot step, the installer, an update. It is a [layer of its own](templates.md#layers), drawn as a T6 card in the centre, without buttons or hints: over any screen, a text alone would cross the one under it. The card holds the title "No controller" and the body "Turn on your controller or connect one with a cable. To add a wireless one, hold its pairing button until its light flashes quickly." (without a Bluetooth adapter: "Connect a controller with a cable."), which change while a gamepad [is being paired](#pairing-without-a-controller). It takes every input, so nothing under it acts, and it closes by itself as soon as a controller or a keyboard connects (a gamepad it has just paired: at its first press). A game in the foreground is paused under it, and resumes when it closes. The [critical battery](#critical-battery) dialog opens over it, and while that dialog is open the state waits for it to close.

- **Listening.** While the state shows or waits, automatic pairing is active, whatever screen is under it: the adapter is powered and discovering, and a gamepad found in pairing mode is paired without a question, as [Pairing without a controller](#pairing-without-a-controller) specifies. A wired controller needs nothing; it connects as it is plugged in. A wireless controller already paired reconnects by itself when it is turned on.
- **What counts.** A gamepad or a keyboard, as the kernel and udev tell them; some receivers of wireless mice pass for a keyboard, and then keep the state from showing (unverified how common). With a keyboard connected and no gamepad, the interface works normally in the keyboard-only mode of [ADR 0011](../adr/0011-input-focus-in-the-compositor.md) and the state does not show; a keyboard that connects closes it, like a controller.
- **Touch.** ([ADR 0058](../adr/0058-home-by-touch.md)) A touch screen of the primary output counts as a keyboard does on home and the library, during a launch, and, to build, in an app used by touch, while the layer in front [answers a finger](interaction.md#touch). There the state shows in two cases only: a finger taps what needs a controller, or the last gamepad disconnects on home or in the library with no keyboard left, the screen lit and the grace over. Missed then, it does not show later. Automatic pairing runs while it shows. A tap anywhere closes it, with the layers under it that a finger does not use, and the card ends with the line "Tap to close.". In a game, in another app, on the other screens, in the first boot and in the installer, a touch screen does not count, and a touch does nothing to the state.
- **Handhelds.** Built-in controls are a gamepad connected from boot, so the state never shows on them.
- **During a game.** The loss of the last gamepad pauses the game as in [Controller lost during a game](#controller-lost-during-a-game). With no gamepad and no keyboard left, the no-controller state replaces that section's dialog; with a keyboard connected, the dialog stays. When a controller connects the state closes and the game resumes.
- **Installer.** The installer shows the same state ([lifecycle.md](lifecycle.md#installation)); the automatic pairing is its only way to pair.

### Controller lost during a game

When any player's controller disappears while a game is in the foreground, under quick access or not, whatever the cause (out of battery, turned off, out of range, unplugged), the shell tells it. While the console sleeps and in the 5 s after waking, as in the 20 s after a [`controllers_interrupted`](#no-controller), controllers may come back by themselves: the game goes on unless the dialog is already open, and those still missing when that time ends count as lost then:

1. The shell pauses the game (`Pause()`, then `FreezeUnit`) until the dialog closes, also while the dialog has yet to open (2).
2. A T6 Dialog opens over what shows: title "Controller <n> disconnected", body "The game is paused. Turn controller <n> back on or reconnect it to continue with it.", one button "Continue without it" (focused), which closes every layer and resumes the game. Several controllers lost: "Controllers 2 and 3 disconnected", "The game is paused. Turn them back on or reconnect them to continue with them.", "Continue without them". No notice shows beside the dialog. While the [critical battery](#critical-battery) dialog is open, or a request to sleep or power off waits for its answer, this one waits and opens after it, whatever answered that one; when the player goes home instead, a notice tells it. Sleep closes the dialog without an answer: it opens again after waking if the controller is still missing.
3. B closes the dialog and the game goes on, as after "Continue without it", under quick access when it was open. HOME goes home, the game suspended; held, or `quick`: [Exceptions to quick access](navigation.md#exceptions-to-quick-access).
4. The dialog closes once as many controllers have connected as were lost, whatever their numbers: a controller that comes back takes the lowest free one, which may not be the one it had. The game goes on, and the "Controller <n> connected" notice shows.
5. If no gamepad and no keyboard remain, the [no-controller state](#no-controller) replaces the dialog, and a gamepad or keyboard that connects closes it. With a keyboard connected, the dialog stays. The power key still requests sleep, and a hold of 5 s powers off; a power menu does not open over the no-controller state ([Idle and the no-controller state](navigation.md#system-events)).
6. If the game ends under the dialog, the dialog closes and Home shows, under quick access when it was open ([End of a game](navigation.md#end-of-a-game)).

With no game in the foreground (home, settings), and, to build, in an app used by touch where [a touch screen counts](#no-controller), a disconnection is a notice only. Sound: `error` with the dialog.

State: implemented in the shell. Unverified: a real wireless controller out of range.

## Bluetooth pairing

Milestone: Network and wireless. BlueZ on the system bus (`org.bluez`). The shell registers one agent at start (`AgentManager1.RegisterAgent` with capability `DisplayYesNo`, then `RequestDefaultAgent`).

Entry points: Settings > Controllers > "Pair a controller" (gamepads and keyboards) and Settings > Sound > "Pair headphones" (audio devices). Both rows are hidden without an adapter. Template: T4 Stage.

| Region | Content |
|---|---|
| Left | Title "Pair a controller" or "Pair headphones". Body: "Hold the controller's pairing button until its light flashes quickly." or "Put the headphones in pairing mode." |
| Right | Section "Controllers found" or "Headphones found"; one row per device, led by the icon of its type (`game-controller`, `keyboard` or `headphones`), label the device's `Alias`, value its state; under the rows a spinner and "Searching…" in `textTertiary` |
| Hints | B "Back", A "Choose"; a row that is connecting is [unavailable](navigation.md#within-a-screen): greyed, with the reason line "Connecting…", and A on it shows that notice |

Behaviour, in the pairing page; the [no-controller state](#pairing-without-a-controller) follows it except where it says otherwise:

- The console's adapters are on (`Adapter1.Powered`) except in [airplane mode](content.md#airplane-mode), which greys the row that opens the page and closes the page itself; so does the loss of the last adapter.
- On open: a discovery filter (`Transport: auto`, `DuplicateData: true`), `StartDiscovery()`; `StopDiscovery()` on leaving. With several adapters, one is used at a time, those that are on first; when a search cannot start on one, the next is tried, in turn, and the page says that Bluetooth cannot search only when no adapter can. An adapter that a switch of the device keeps off cannot search: the description reads "Bluetooth is turned off by a switch on this device." in place of the spinner line.
- The console accepts pairings only while the page or the no-controller state shows (`Adapter1.Pairable`), and is never visible to other devices (`Discoverable` false). Paired devices reconnect at any time. They are listed whatever adapter they are paired with, and forgetting one removes its pairing on every adapter.
- Rows: devices with `Device1` not yet paired, and paired ones that [need pairing again](#a-pairing-the-controller-has-lost), filtered by `Icon` (`input-gaming`, `input-keyboard`; or `audio-headset`, `audio-headphones`, `audio-card`). Devices whose alias is only an address, or has nothing to see in it, are hidden. New devices are appended, so rows never move under the focus.
- A on a row: value "Connecting…"; `Pair()`, then `Trusted = true`, then `Connect()`, repeated until the device is connected or the pairing's time is up, as BlueZ may still be busy with it. Success returns to the page it came from (Settings > Controllers or Sound) with the new device focused, a press of A meant for the page ignored; the usual "Controller <n> connected" or "Sound: <name>" notice shows.
- One device pairs at a time: while one connects, the other rows are greyed too, with the reason line "Wait for the other device", which A shows as a notice. A pairing has 30 s, after which it fails. B leaves and cancels it (`CancelPairing`), and what it had paired is removed.
- Failure: a pairing dialog closes; the row's value reads "Couldn't connect"; the description under the list reads "Put it in pairing mode again, then choose it." Focus stays.
- **Gamepads pair without confirmation** ("Just Works", unverified: a gamepad has no display and no keyboard, so BlueZ should ask the agent nothing and the pairing complete on A on its row, or automatically in the [no-controller state](#no-controller)). A confirmation never stands between a player and a controller they cannot yet use.
- `RequestConfirmation`: shown only for a device that can display a code (BlueZ asks for it only then; headphones and speakers are expected not to, unverified): T6 Dialog "Pair with <name>?", body "Check that <name> shows <code>.", buttons "Cancel" (focused) and "Pair".
- `DisplayPasskey` (keyboards): T6 Dialog "Pair with <name>", body "Type <code> on the keyboard, then press Enter.", button "Cancel"; on success it closes with the pairing list, and the page that opened pairing returns as above ([Navigation stack](navigation.md#navigation-stack)).
- Every pairing dialog focuses Cancel, and B cancels it.
- `RequestPinCode` (old devices): answered "0000" without asking (unverified for the devices concerned).
- `RequestAuthorization`: accepted for the device being paired here, rejected for any other. `AuthorizeService`: accepted for trusted devices only.
- Nothing found after 30 s: the description reads "No controller found yet. Hold the pairing button until the light flashes quickly." or "No headphones found yet. Put them in pairing mode, near the console." The search continues.
- Paired devices reconnect on their own when turned on (`Trusted`). Forgetting a device is the row "Forget this device" on its page in Settings ([content.md](content.md#controller-page), [content.md](content.md#headphones-page)).

### Pairing without a controller

A television console may have no controller that was ever paired, no cable and no keyboard. The [no-controller state](#no-controller) is then the only screen, and it takes the player to a working controller without any input but the controller's own buttons.

| State | Title | Body |
|---|---|---|
| Searching | "No controller" | The body of the [no-controller state](#no-controller), then a [Spinner](design-system.md#components) and "Searching…" in `textTertiary` (only with a Bluetooth adapter) |
| Pairing | "Connecting <name>" | "Keep the controller near the console." and a Spinner |
| Paired | "Press a button on <name>" (several paired: "Press a button on your controller") | "Any button starts using this controller." |
| Failed | "Couldn't connect <name>" | "Hold its pairing button again until its light flashes quickly, or connect it with a cable." |

- **Which devices.** Gamepads only (`Icon` `input-gaming`), whose name is known. What a device says of itself is not proof, so whatever input devices it brings, a keyboard included, count for nothing before its press as a gamepad. A keyboard, headphones, a phone or a device whose kind is not known yet is ignored: a keyboard pairs from Settings, or connects with a cable.
- **Several at once.** Gamepads found within 2 s of the first are compared, and the one with the strongest signal, the nearest as a rule, is paired first. One pairs at a time, and the search pauses meanwhile. The others follow, whether the first failed or waits for its press: the search goes on during that wait, so a gamepad nobody holds never keeps the player's own out. Each time a gamepad that waits is passed over, it moves up, so devices that keep coming never keep the player's own from its turn. The first one pressed is used, and the others lose their pairing.
- **The first press.** A gamepad paired here is not in use until one of its buttons is pressed: the state then closes, the press is swallowed, and the "Controller <n> connected" notice shows. This is how a neighbour's controller is told from the player's: one that nobody presses within 30 s is disconnected and its pairing removed. It is tried again after 30 s, behind the other gamepads found then, so a slow player loses nothing. A controller connected with a cable, a controller already paired and a keyboard not paired here close the state at any time, without a press; a gamepad still waiting for its press then loses its pairing. BlueZ trusts the pressed one only (`Trusted`): a gamepad paired without that trust is removed as soon as Bluetooth is on, whatever interrupted its pairing, a crash or a power cut included.
- **Failure.** A gamepad that needs a code, or that is not connected as a controller within 30 s of being found, has failed: what was paired is removed, the Failed text shows until the next gamepad is found or for 10 s, and the search goes on. The same gamepad is tried again whenever it is found again, behind those not tried yet but never passed over for ever, without limit.
- **The state closes** only when the compositor reports the controller, never on BlueZ's word alone, so a gamepad that pairs and cannot drive the interface is a failure and not a dead end.
- **Screen off.** The search goes on while the screen is dimmed or off ([Idle](lifecycle.md#idle)), and a gamepad found turns it on, once: the same one tried again does not keep the television lit. The loss of the last controller does not: controllers turn themselves off when they are left alone, which must not light the television. During sleep there is no search; the power key wakes the console ([exception (c)](experience.md#principles)).
- **What remains.** Someone within range who makes a device pass for a gamepad and presses its button while this state shows controls the console, as with any controller that pairs without a code. The state shows only without a controller, and a notice says that one connected.
- **An adapter kept off by a switch** counts as none: the body is "Connect a controller with a cable."
- No sound until the state closes, but `error` on a failure.

### A pairing the controller has lost

A controller paired with the console, then with another device, no longer knows the console, which still knows it: it never reconnects, and it is in neither list if paired devices are left out. A paired gamepad that the search finds in pairing mode and that is not connected may be in this case. In the pairing page it has a row at once, and A removes the old pairing and pairs it as a new one. In the no-controller state nobody chose it, and anyone nearby can announce its address: the old pairing is removed only once the gamepad has been seen in pairing mode for 20 s without connecting, at three moments at least. Two sightings count for the time between them, 10 s at most, so several short presses of the pairing button add up. Unverified: that a gamepad that is only turned on never announces itself as one in pairing mode.

### Names and screens

Device names are shown as the device reports them; they name the player's hardware, not a game platform, and are the one place a brand may appear outside the game's details. Two screens: the stage is on the primary output; the secondary shows its companion. Sound: `accept` on A; `error` on failure.

## Network

Milestone: Network and wireless. Hearth works without a network, so its absence or loss is not an event ([ADR 0020](../adr/0020-offline-first-and-player-engines.md)): no notice, dialog, badge, crossed-out icon or sound says that the console has no network, that it lost one, that it joined one by itself or that the clock was set by one, on any screen and during play.

- **Status area.** `airplane` in [airplane mode](content.md#airplane-mode). `wifi-high` while the console is connected by Wi-Fi, always the same icon whatever the signal, and nothing otherwise. A wired connection shows no icon.
- **What the player does** answers where they do it, in Settings > Network ([content.md](content.md#network)): a toggle shows its value, a join has its dialog, a disconnection or a network forgotten shows in the row. The only notices are those of A on a greyed row.

## Displays

Source: the compositor. The shell sees every connected output, enabled or not, as an output object of `hearth_shell_v1` with its built-in flag, identity and enabled state, the enabled ones also as `wl_output` globals (with `xdg-output` names and descriptions), and the primary as `hearth_shell_v1.primary_output`. The shell chooses the enabled outputs and the primary with one request ([Compositor contract](multi-screen.md#compositor-contract)); the compositor itself [keeps a connected output enabled and primary](multi-screen.md#compositor-contract) when the shell has not. Connecting a display is like docking a console: no dialog, no question and no pause, whatever is on screen.

| Event | What happens | Feedback |
|---|---|---|
| Display connected, built-in panel present | The mode remembered for the display applies to it, which becomes the external display in use; other external displays stay off; External for a display never seen ([multi-screen.md](multi-screen.md#hotplug)). When the picture moves, Home, quick access, notices and a running game move to the primary output; the game is not paused ([Game continuity](multi-screen.md#game-continuity)). | The picture moves: notice, info, `monitor` icon: "Now showing on <display name>", 3 s, on the new primary. The remembered mode leaves the picture where it was (for example This screen): none |
| Display disconnected, then the same output connected again during sleep or within 5 s of waking | The disconnect applied at once; the return restores what the output had (its remembered mode, or, without a built-in panel, its place as primary, whether chosen or not), accepting one brief switch ([multi-screen.md](multi-screen.md#hotplug)). The 5 s window is a timer of the shell's Rust state. | None for the return, which withdraws the notice of the disconnect |
| Lid closed or opened, and the display that shows the picture changes | The mode of the [lid](multi-screen.md#lid) applies. The lid's sleep is logind's, never the shell's. | The same notice, "Now showing on <display name>", 3 s |
| Display connected, no built-in panel | The shell enables it and creates a `home` toplevel for it. If it is the primary chosen in [Screen arrangement](multi-screen.md#arrangement), it becomes primary again, and Home, quick access, notices and a running game move to it; otherwise the primary stays and the new output shows the companion view ([multi-screen.md](multi-screen.md)). | The picture moves: notice, info, `monitor` icon: "Now showing on <display name>", 3 s, on the new primary. Otherwise none |
| Display disconnected, it was the primary, built-in panel present | The compositor makes the built-in panel primary at once, enabling it if it was off, and reports it; the shell then applies its policy. The mode remembered for the display is kept. A running game moves with it and is not paused. | Notice, info, `monitor` icon: "Now showing on this screen", 3 s |
| Display disconnected, it was the primary, no built-in panel, another remains | The compositor makes the first enabled output primary and reports it. Quick access, notices and focus move to it; shell windows take the new size from the configure sequence and lay out again without animation. A running game moves with it and is not paused. | Notice, info, `monitor` icon: "Now showing on <display name>", 3 s, on the new primary |
| Secondary output disabled, disconnected or made primary | Its companion is withdrawn. The toplevel of a disabled or disconnected output is destroyed, and a two-screen game that used it continues on the primary output ([multi-screen.md](multi-screen.md#one-output)). | None |
| Last output disconnected (only without a built-in panel) | A running game is not paused: it keeps running unseen, and nothing is drawn. This is accepted for the reason a docked handheld console keeps running when its television is unplugged: reconnecting resumes the picture, and the HOME button works on the next output. When an output returns, it shows what was on screen. Compositor behaviour with no output is unverified. | None |
| `configure_outputs` refused | The outputs stay as they were. The Screen row returns to the mode in effect, and no mode or chosen primary is stored. | Notice, failure, danger, `monitor` icon: "The console couldn't switch screens", 6 s |
| Output mode or size changed | Shell windows lay out again without animation. | None |

The notice names the display as it reports itself (the make and model of its identity) and, for the built-in panel, says "this screen"; with no make and model it reads "Now showing on the external display", and never shows a connector name. It is one sentence with no final full stop ([Anatomy](#anatomy)). All display notices share one key, so the latest replaces the text in place and a quick unplug and replug shows one notice. The notice shows only when the picture moves to another display: the player's own change with the Screen row shows none, nor does a connection that leaves the picture where it was.

## USB drives

Source: udisks2 (`org.freedesktop.UDisks2`, `ObjectManager`). The shell considers block devices with a `Filesystem` interface whose drive has `Removable` true or `ConnectionBus` `usb`, and `HintIgnore` false, but for a drive that holds a mount of the system itself (one outside `/run/media`, a drive for games apart): the console runs from it. It mounts them read-only with `Filesystem.Mount({"options": "ro,nosuid,nodev,noexec"})`; udisks2 chooses the mount point. Because every mount is read-only, removal is safe at any time but [during a copy to the drive](#copies-to-a-usb-drive): Hearth never asks to eject a drive, but for those [it prepared for games](#drives-for-games). What a drive holds (games to import, `.hearth` packages, a system update) is decided by [content.md](content.md#import) and [lifecycle.md](lifecycle.md#update).

| Event | Layer | String | Duration |
|---|---|---|---|
| Drive mounted | Nothing opens. The result of the scan is one Info notice, owned by [content.md](content.md#drive-events-notice-layer): games found, nothing found, or an update found | | |
| Mount failed (unsupported or damaged file system) | Notice, warning, `warning` icon | "This USB drive can't be read" | 6 s |
| Drive removed | A node on the stack that reads the drive acts by its own rule ([Events of a node](navigation.md#navigation-stack)): Import before the copy closes with the notice, info, `download-simple` icon; Update found → Waiting; Copy and Storage full → Drive removed; Applying → Stopped. The copy's own notice is [content.md](content.md#import)'s | "USB drive removed" | 3 s |

A drive with several partitions gives one notice, keyed by the drive: the drive counts as connected once the mount of each of them has ended, within 60 s. A partition that appears later is read with the others, from the start. Removal during a copy is [content.md](content.md#import)'s. Shown during play, silent. Sound outside a game: `notice`, for the mount failure too (Warning class).

### Copies to a USB drive

The one exception to the read-only mounts ([ADR 0086](../adr/0086-pictures-and-clips-of-games.md)): for the time of a copy of the album, the shell unmounts the largest file system of the drive, mounts it with `rw,nosuid,nodev,noexec`, copies, writes everything to the drive, then mounts it read-only again, whatever became of the copy. For everything else the drive stays connected meanwhile: no notice, no new scan.

| Case | What the copy does |
|---|---|
| Something reads the drive | It waits up to 10 s for that to end, then gives up as busy. No scan, import nor update of the drive starts until the copy has ended |
| The drive, or its file system, refuses to be written | Nothing is copied; the drive is mounted read-only again |
| The drive is pulled out | The copy ends. The files copied before are whole; the one under way is not there, or keeps an unfinished name that the next copy deletes |
| Something reads the drive at the end | The shell waits up to a minute. After that the drive stays writable, and the copy says that it is not safe to remove |
| The drive cannot be mounted again | It is safe to remove, and counts as a drive that cannot be read |
| The shell stops during a copy | The next one mounts the drive read-only again as it finds it |

The dialog of the [album](content.md#copy-to-a-usb-drive) tells how far the copy is and how it ended. While it is closed, a notice tells the end instead, with the `usb` icon. All of these share one key with the notices of [pictures](#pictures).

| End, or case | Class | String | Duration |
|---|---|---|---|
| Copied | Info | "<n> pictures copied, and the drive can be removed" | 6 s |
| Copied, but the drive could not be mounted read-only again | Info | "<n> pictures copied, but the drive is still in use: turn the console off before you remove it" | 6 s |
| Not copied, or not all, and the drive is still writable | Failure | "The copy stopped, and the drive is still in use: turn the console off before you remove it" | 6 s |
| No room | Failure | "Not enough space on the drive for these pictures" | 6 s |
| Not writable | Failure | "The drive can't be written to" | 6 s |
| Busy | Failure | "The drive is in use" | 6 s |
| Pulled out | Failure | "The drive was removed before the copy finished" | 6 s |
| Any other failure | Failure | "The pictures couldn't be copied" | 6 s |
| Stopped by the player | None | | |
| A on "Copy to a USB drive" without a drive | Info | "Connect a USB drive to copy pictures" | 3 s |
| Sleep, power off, an import from that drive or its update during a copy | Info | "Wait until the copy finishes" | 3 s |

## Pictures

Source: `hearth-album` ([`org.hearth.Album1`](../../protocols/dbus/org.hearth.Album1.xml)), for a [picture](content.md#taking-a-picture) of a game, and the files of the album.

| Event | Class | String | Duration |
|---|---|---|---|
| Picture saved | Info, `images` icon | "Picture saved" | 3 s |
| Not saved for lack of space | Failure, `hard-drive` icon | "The picture couldn't be saved because storage is full" | 6 s |
| Not saved, other cause, or no answer within 20 s | Failure | "The picture couldn't be saved" | 6 s |
| Files not deleted | Failure | "Some pictures couldn't be deleted" | 6 s |

Shown during play, silent.

## Drives for games

Source: udisks2, as above, for the partitions of the type that Hearth gives them ([ADR 0057](../adr/0057-games-on-a-second-drive.md)); they are the only ones mounted to be written for as long as they are there. One that comes or goes says nothing by itself: home shows its games dimmed while it is away. All of these notices have the `hard-drive` icon and share one key, except the first two, keyed by the game.

| Event | Layer | String | Duration |
|---|---|---|---|
| Drive removed while its game is open | Notice, danger; the game closes | "<title> was closed because its drive was removed" | 6 s |
| A on a game whose drive is not connected | Notice, info | "Connect the drive <name> to play this game" ("Connect the drive this game is on to play it" when the drive has no name) | 6 s |
| Drive prepared | Notice, info | "The drive is ready, and new games go to it" | 6 s |
| Drive not prepared, within 30 s of the end of the erasure for its file system to show | Notice, danger | "The drive couldn't be prepared for games" | 6 s |
| Drive ejected | Notice, info | "The drive can be removed now" | 6 s |
| Drive not ejected | Notice, danger | "The drive couldn't be ejected" | 6 s |
| Drive not forgotten | Notice, danger | "The drive couldn't be forgotten" | 6 s |
| A drive for games that cannot be read | Notice, warning | "The games on the drive can't be read" | 6 s |
| Sleep or power off while a drive is prepared | Notice, info | "Wait until the drive is ready" | 3 s |

## Storage

Source: the shell reads free space on the `/var` partition (`statvfs` on `/var/lib/hearth`) every 60 s, after each import and after each failed save. No service is involved.

| Threshold | Value |
|---|---|
| Almost full | less than 2 GB free |
| Full | less than 512 MB free; imports never copy below this reserve, so the space left is for saves ([content.md](content.md#import)) |

| Event | Layer | String | Duration | Home | Game |
|---|---|---|---|---|---|
| Crossed into almost full | Notice, warning, `hard-drive` icon | "Storage almost full: <size> left" | 6 s | yes | deferred |
| Crossed into full | Notice, warning, `hard-drive` icon | "Storage full: remove games in Settings to free space" | 6 s | yes | deferred |
| Import that does not fit | T4 Stage of [content.md](content.md#import) | | | | |
| Save failed for lack of space | Notice, danger, `hard-drive` icon | "Couldn't save <title>: storage is full, so keep the game open and free some space" | 6 s | yes | yes |
| Save failed, other cause | Notice, danger | "<title> couldn't save" | 6 s | yes | yes |

Almost full and full show once per boot and each time free space crosses the threshold downward. Settings > Storage shows the same state ([content.md](content.md#storage)). Sizes use decimal units with one decimal ("1.4 GB").

A failed save leaves the game running: its save is still in memory, and the engine tries again at its next write and every 5 s while the game runs. The failure notice repeats after 5 minutes of play while saves keep failing, and never sooner; a suspended game tries no save, so the 5 minutes start anew when it resumes. While a save has failed, the close confirmation ([experience.md](experience.md#close-a-game)) body reads "<title> couldn't save because storage is full. Progress since its last successful save will be lost.", without "because storage is full" for another cause; the [power menu](lifecycle.md#power-menu) says the same in place of its last sentence. The engine reports the failure through `SaveError` ([technical-needs.md](technical-needs.md#save-failure-report)). Two screens: primary output only.
