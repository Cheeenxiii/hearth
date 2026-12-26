# Power and lifecycle

Every moment between pressing the power button and the screen going dark, outside games and settings. Strings are the English source text. Privileged work goes through logind, systemd-sysupdate, systemd-repart and polkit over D-Bus ([ADR 0008](../adr/0008-no-in-house-privileged-code.md)); the shell runs as the session user. "Primary output" is the output that carries focus ([multi-screen.md](multi-screen.md)). Notices, sounds and templates are those of [design-system.md](design-system.md) and [templates.md](templates.md); needs outside the shell are in [technical-needs.md](technical-needs.md).

Rules that hold for every moment below:

- **One path to sleep and power off.** Whatever starts it (power key, menu, idle timer, lid, battery, update, the long press), sleep and power off go through logind, and the shell reacts to logind's `PrepareForSleep` and `PrepareForShutdown` signals while holding a `delay` inhibitor for `sleep:shutdown`. The same sequence therefore runs whoever asked.
- **A game is never lost silently.** Before sleep, the game is paused (`Pause()` writes its save, then the unit is frozen). Before power off or restart, the game is paused, then stopped. The confirmation that warns about lost progress appears only when the player chose the action.
- **Writes block sleep.** While a [write is in progress](navigation.md#system-events), the shell holds a `block` inhibitor for `sleep`: the power key then shows a notice instead of sleeping, and a lid that closes puts the console to sleep only once the write ends.
- **No black frame, no text.** Nothing draws between the firmware and the compositor, or after it; every glyph on screen comes from a client of the compositor ([ADR 0014](../adr/0014-no-splash-before-the-compositor.md), [ADR 0015](../adr/0015-text-is-a-client-surface.md)). The picture before the compositor is the firmware's or a dark screen, then a flat `bgBase` until the shell's boot scene ([Boot](#boot)). The exceptions are the screen while asleep and the screen after the session has stopped ([Power off and restart](#power-off-and-restart)), which are dark (after the session, the kernel's screen: usually dark, possibly the firmware's logo).

## Boot

**Trigger.** Power on, restart, or the restart that ends an update, a factory reset or an installation.

**Before the compositor.** The firmware's own logo cannot be removed and shows for as long as the firmware decides. systemd-boot shows no menu (`timeout 0`) and no text; the kernel and systemd print nothing (quiet, no status, no cursor). On the [self-test drive](../adr/0061-a-drive-that-tests-a-machine.md), they print the start. No program of the image draws until the compositor starts: the screen keeps the firmware's picture or, where the driver cannot keep it, is dark ([ADR 0014](../adr/0014-no-splash-before-the-compositor.md)).

**Standby fill.** The compositor's first frame on every output is a flat fill of `bgBase`, never black ([ADR 0015](../adr/0015-text-is-a-client-surface.md)). The shell's first frame fades in over it.

**Boot scene.** The shell's first frame is the boot scene, committed before the library or the first screen is loaded. The compositor cross-fades the standby fill to it. When the first screen is ready, the shell cross-fades to it itself. An output that already shows a retained frame (a shell restart, [Unrecoverable failure](#unrecoverable-failure)) skips the boot scene.

| Element | Value |
|---|---|
| Background | `bgBase`, full output, every output |
| Wordmark | The [Wordmark](design-system.md#components), its H `bootLogoSize` high, centred horizontally and vertically on each output, after panel orientation is applied |
| Movement | The flame catches in the arch of the H, alone and larger in the middle, and rises; its light shows the H, which takes its place in the name, then the letters. It lasts 2.2 s, after which the flame burns gently until the first screen. With reduced motion, the whole logo shows at once, still |
| Anything else | Nothing: no version, no tagline, no spinner, no progress, no text |
| Minimum time | None. A shell whose first screen is ready when its first frame is due shows that screen instead, and neither the wordmark nor its movement is ever held |
| Exit | The shell cross-fades the first screen over it in `durationSlow`, on each output separately |
| Sound | `boot` (677 ms) starts with the first frame of the first screen, whichever screen it is (home, first boot, installer), only on the first screen after power on; never after a shell restart or a wake. It follows the system volume and the interface sounds setting |

Targets, all unverified: under 15 s from the power button to the first screen on a supported device (the firmware's share is outside Hearth's control); the compositor's first frame within 3 s of the kernel's start, and the boot scene committed within 500 ms of the shell's start, on a Steam Deck ([ADR 0014](../adr/0014-no-splash-before-the-compositor.md), [ADR 0015](../adr/0015-text-is-a-client-surface.md)).

**Two screens.** Both outputs show the standby fill, then the boot scene. When the first screen is ready, the primary output shows the shell's screen and the secondary its companion ([multi-screen.md](multi-screen.md)).

**Boot after an update**. The shell records the version it applies ([Update](#update)). With the first screen:

| Booted version | Notice | Sound |
|---|---|---|
| The recorded version | "Updated to version <new>" (`check` icon, tone `success`, 3 s) | `notice`, after `boot` |
| Another one, when the recorded update was ready | "The update to version <new> didn't start, so this console is back on the version before it" (`warning` icon, tone `warning`, 6 s) | `notice`, after `boot` |

The record is then cleared. The notice appears on whatever screen is first (home or first boot), on the primary output.

**Confirming a boot**. A new version boots on trial: systemd-boot counts attempts. When the shell shows the first frame of its first screen, which proves it can show one, its unit is ready, which ends the trial. Neither the boot scene, the recovery client nor the last-resort sentence confirms a boot. A trial boot whose shell reaches its start limit before its first screen, or that does not reach one within 120 s, restarts; after three failed attempts systemd-boot starts the previous version, which produces the second notice above. The player sees only the firmware's picture, a dark screen or the boot scene during these restarts, and nothing at all when the failure comes before the compositor ([ADR 0014](../adr/0014-no-splash-before-the-compositor.md)).

**Back, HOME.** No effect until the first screen; presses are not queued ([Exceptions to B](navigation.md#exceptions-to-b), [Exceptions to HOME](navigation.md#exceptions-to-home)). While a game is being played after the shell failed, HOME, pressed or held, is what brings the failure screen up ([Unrecoverable failure](#unrecoverable-failure)).

## First boot

**Trigger.** The first screen after an installation or a factory reset: the shell finds no completed first-boot record under `/var/lib/hearth/`.

**Template.** T4 Stage on the primary output, one step per screen, [StepDots](design-system.md#components) at the bottom left, one per step. Secondary outputs show the boot scene (wordmark only) until home.

**Steps.** Each step's result is written as soon as the step is left, so a console powered off half way resumes at the first step not completed. A console installed from a USB drive starts at step 2, since the installer writes step 1's result ([Installation](#installation)).

| Step | Title | Body | Control group | Leaves on |
|---|---|---|---|---|
| 1 | "Language" | "Choose the language of the console. You can change it later in Settings." | List of languages, each written in itself. Focus starts on the language of the firmware, in which the step shows, if it is known and offered, otherwise on English. Focus moves apply nothing | A on a language: applied at once, next step |
| 2 | "Your controller" | "Press this button to check that it responds." with, under it, the [ButtonGlyph](design-system.md#components) of the confirm button at twice its size, never a letter | One row per connected controller, its [player dot](design-system.md#sizes) first: "Controller <n>" with a second line in caption type, `textSecondary`, the device name and its connection ("Xbox Wireless Controller · USB"), and the value "Responds" with a `check` icon in `success` once that controller's confirm button was pressed | A from the controller whose focused row shows the value |
| 3 | "Date and time" | "Set the clock of the console. You can change it later in Settings." | Rows: "Time zone" `caret-right`, "Date", "Time", "Time format" (24-hour, 12-hour), then a "Next" button | A on Next |
| 4 | "Interface size" | "You can change it later in Settings." | Rows "Standard", "Large", "Larger", the current one with a `check` icon and focused | A on a size: applied at once, next step |
| 5 | "Your profile" | "Choose a picture and a name. You can change them later from home." | The [avatar](design-system.md#components) of the first profile, `avatarTile` wide, `space4` above the rows "Name", with the name as its value, and "Picture", both `caret-right`, then a "Next" button (focused) | A on Next |
| 6 | "Your games" | "Copy your games onto a USB drive, then plug it into the console. Hearth offers to import them." | Buttons "How to prepare the drive" and "Go to home" (focused). While drives holding new games are connected, "Import <n> games" (n is the sum of the new games over the connected drives) shows before "Go to home" and is focused instead, unless the player has moved the focus | A on Go to home: home, with the step-6 record written. A on Import <n> games: the same, then Import opens over home ([content.md](content.md#import)) |

Details:

- **Step 2, checking.** A from any controller marks that controller's row "Responds" and moves focus to it; A again from the controller whose row is focused and responds goes to the next step. The hint follows the focused row: "Check" until it shows "Responds", then "Next".
- **Step 2, no controller.** If no gamepad and no keyboard is connected, the [no-controller state](feedback.md#no-controller) shows over the step, with its text. While it shows, a wireless controller in pairing mode is paired without a question, and its first press closes the state ([feedback.md](feedback.md#pairing-without-a-controller); unverified). A keyboard's Enter counts as the confirm button. When a controller or a keyboard connects, the state closes and the step shows its rows.
- **Step 3, time zone.** "Time zone" shows "<city> (UTC±hh:mm)", or "UTC" alone. A on it opens the list of regions over Date and time, then A on a region the region's cities, each focused on the current value or, on a console still on UTC, on the region and the city of the language's country, UTC staying the value until A on a city: the same two pages as in [Settings](content.md#language-and-region), shown without the Settings navigation column, with the same letter jump in the cities. A on a city applies it and closes both lists, Date and time showing with the Time zone row focused. B from the cities returns to the regions with the region focused; B from the regions returns to Date and time with the Time zone row focused, without change.
- **Step 3, date and time.** The initial value is the hardware clock, read as UTC. A on "Date" or "Time" enters editing: the field being edited (day, month, year; hours, minutes) is drawn with a `focusFill` fill and `textOnFocus` text within the focused row, the colons with `space2` on each side, up and down change it with navigation repeat, left and right move between fields. A keeps the new value, B restores the value from before editing, as a hold of HOME, which opens quick access, and the dimming of the screen do; each leaves editing ([hints](navigation.md#button-grammar)). The value is written through timedated (`SetTime`, `SetTimezone`) when A leaves editing; the time in quick access follows at once. "Time format" cycles with left and right; its default follows the language. This step is the date and time editor; Settings opens the same editor. While [the network sets the clock](content.md#language-and-region), "Date" and "Time" are greyed here too, and the body says so.
- **Steps 1 and 4 are list steps** and behave alike: focus starts on the current value, A applies the choice and goes to the next step, and coming back with B restores the current value. A step left by a row or a button focuses that element when returned to: Date and time focuses Next when B comes back from step 4, and the Time zone row when the time zone lists close.
- **Step 4.** The size applies at once to every output. It sets the same value as [Settings > Display > Interface size](content.md#display), which owns it.
- **Step 5.** The first player profile exists before the first step, with a picture and a [default name](content.md#pictures) ([ADR 0029](../adr/0029-player-profiles.md)): the step asks for nothing. "Name" and "Picture" open the same [text entry](keyboard.md#text-entry) and [pictures](content.md#pictures) as the [profile page](content.md#profile-page), and return to their row. The pictures have their title in the status bar, in the place of the controllers.
- **Step 6.** "How to prepare the drive" opens the same help page as Import ([content.md](content.md#import-help)). A on "Go to home" or "Import <n> games" finishes first boot and clears the stack to Home. "Import <n> games" then opens Import over home ([entry points](content.md#import)), so B there lands on home. On this step, a menu over it or not, the button stands for the notice of a drive with new games; over the help, the notice shows; every other drive event, and any drive on another step, shows its [notice](content.md#drive-events-notice-layer).

**Failure.** A clock or a time zone that timedated does not set stays as it was, with the notice "The console couldn't set its clock"; a language that localed does not set goes back to the system's, with "The console couldn't change its language"; a name or a picture that the library does not store stays as it was, with "The profile couldn't be changed" (Failure class: tone `danger`, 6 s, `error` sound). Neither stops the sequence.

**Back.** The previous step ([Navigation stack](navigation.md#navigation-stack)), also when first boot started later in the sequence (after a USB install, or resumed); on Language B does nothing ([Exceptions to B](navigation.md#exceptions-to-b)). In the city list B returns to the regions, and in a field being edited it ends editing first.

**HOME.** A press does nothing, since there is no home yet. Held, or `quick`: [quick access](experience.md#quick-access) with Volume, Screen (with `screen-choice`), Brightness and Power only. Its power menu has no Sleep (Restart, Power off, focus on Restart, since neither loses anything); no game can be open, so it has no warning body.

**Idle.** Dimming and screen off apply ([Idle](#idle)); sleep does not.

**Sound.** `boot` with the first frame of the first step ([Boot](#boot)); then the interface sounds (move, accept, back, boundary).

**What experience.md keeps.** The row "First boot" of the Screens table, pointing to this section, and the "First boot | HOME" row of the states table. Its journey and its power key section are one-sentence summaries linking here.

## Sleep and wake

**Availability.** Sleep exists only in the shell phase, where logind's `CanSuspend` answers `yes` (or `inhibited`, its answer while a write holds the inhibitor), and never while a write is in progress ([System events](navigation.md#system-events)). Elsewhere every Sleep entry is hidden, the power key's short press opens the [power menu](#power-menu) (during a write it shows a notice), and idle stops at screen off. Sleep on any given device is unverified until tested on it.

**Triggers.**

| Trigger | Source |
|---|---|
| Power key, short press | `hearth_shell_v1.system_key` power, released within 3 s; the shell calls logind `Suspend` ([system event](navigation.md#system-events)) |
| Sleep in quick access or the power menu, or in the critical battery dialog, or the end of that dialog's countdown | the shell calls logind `Suspend`; the menu or dialog stays until sleep starts |
| Idle timer | the shell calls logind `Suspend` ([Idle](#idle)) |
| Power menu left alone for 10 s | the shell calls logind `Suspend` ([Power menu](#power-menu)) |
| Lid closed with no external display connected and no docking station attached, battery critical | logind or UPower act on their own (the lid not during a write, which logind waits for); the shell sees only `PrepareForSleep`. The lid is logind's alone: with an external display connected it does not sleep the console, and logind re-checks it when the last external display disconnects (unverified). logind also counts a docking station as docked (unverified on target devices). The shell's only role is the display mode while the lid is closed and docked ([multi-screen.md](multi-screen.md#lid)) |

**Going to sleep**, on `PrepareForSleep(true)`:

1. The layers close as [Closing layers](navigation.md#navigation-stack) states, whatever asked for sleep. If a game is in the foreground, under quick access or not: `Pause()`, then `FreezeUnit` (2 s at most). If a game is launching: stop it, as a cancelled launch.
2. Notices are withdrawn. The H of the logo fades in over the picture of the primary output, on `bgBase`, and its flame falls to its embers, in half a second.
3. Every output fades to black in `durationSlow` and turns off (compositor), and the shell releases its delay inhibitor: the system suspends. logind's `InhibitDelayMaxSec` (5 s) bounds the whole sequence.

**Waking**, on `PrepareForSleep(false)`:

1. Every output turns on and fades from black in `durationSlow`. On the primary one, the flame of the H rises for half a second, then fades out in `durationSlow` over what step 1 of going to sleep left, with the stack as it was ([Closing layers](navigation.md#navigation-stack)). As the flame leaves, a game in the foreground thaws and resumes as soon as a controller or a keyboard is connected, or [where touch is enough](feedback.md#no-controller), to build, at once: the player is back where they were. A game suspended behind another screen stays suspended.
2. Every action is swallowed while the flame covers the picture, and without it the first one received in the first 500 ms after waking, so the press that woke the console does not also act and nothing acts unseen. Over a game the shell receives HOME, `quick` and the keys of the console only: another press goes to the game, if the hardware delivers the one that woke the console at all (unverified).
3. Time, battery and controllers refresh; controllers that reconnect raise their usual notices ([feedback.md](feedback.md#controllers)).

**The flame.** It is worth the half second that it takes, twice: the project owner chose it. It never holds a sleep that nobody sees, with the screen dimmed or off or the lid closed over the only picture, and shows only its embers then; it rises at every wake. With reduced motion there is none, nor over the boot scene: the outputs fade at once, and the game resumes at once.

**Failure.** If logind refuses, the node that asked stays as it is; if the kernel returns at once, the outputs fade back in. Either way the notice "The console couldn't go to sleep" shows (Failure class: tone `danger`, 6 s, `error` sound). While a write is in progress ([System events](navigation.md#system-events)), the power key shows "Wait until <operation> finishes" ("Wait until the update finishes", "Wait until the installation finishes" and "Wait until the import finishes"; Info class, 6 s) and does nothing else.

**Wake sources.** HOME on a paired controller wakes the console where the hardware allows it; this is the target for every supported controller, so that a console in a dock needs no reach for the power key. Whether it works depends on the device and its connection (Bluetooth wake from the adapter, USB remote wake from a wired controller), and is unverified on every device until tested on it. The power key always wakes the console and is the fallback; on laptops, opening the lid wakes it too. The HOME press that wakes is the first action after waking and is swallowed (step 2 of Waking), so it neither goes home nor, held longer, opens quick access.

**Sound.** `accept` when Sleep is chosen in a menu; nothing for the power key, nothing on wake.

**Two screens.** Both outputs fade out and off together and come back together. A television on HDMI may report a disconnect and reconnect on wake; that is handled by [hotplug](multi-screen.md#hotplug): the disconnect applies at once, and an output that returns during sleep or within 5 s of waking has its remembered mode restored with no notice ([feedback.md](feedback.md#displays)).

## Idle

**What counts as activity.** Any action or key the shell receives, any touch on text entry's keyboard, field or Cancel button and any touch on a screen of the shell ([Touch](interaction.md#touch)). So does a controller or a keyboard that connects, but for those that come back by themselves after the start, a wake or a restart of InputPlumber: a player turned it on. Where an input is swallowed below, a touch is swallowed until its finger lifts. The shell receives input only while it has focus (home, settings, dialogs, panels, quick access, first boot, update, installation), so idle timing applies only then. While a game is in the foreground, under quick access or not, it goes on and its picture is watched, and while one launches, or a [change of profile](content.md#profiles) waits, the player waits for it: no idle timer runs, and the console never dims or sleeps then. The timers start anew once the wait is over. A game paused under the [no-controller state](feedback.md#no-controller) has no player: the timers run.

**Over an app** ([ADR 0041](../adr/0041-recipes.md#dimming-and-sleep)) in the foreground, under quick access or not, the timers run from the last input, of a controller, the keyboard or a touch, which the compositor tells the shell of. They do not run while the app plays something and says so, for four hours without an input at most, and start anew once it is over. While the picture is dimmed or off, the app gets no input, and what it starts to play does not light the picture.

**Settings.** "Screen off after" and "Sleep after" (hidden without sleep) are in Settings > Display, with their values and defaults ([content.md](content.md#display)). As on the Switch, the console sleeps after one delay while its own screen shows the picture, and after another, longer, while an external display does.

**States.**

| State | Enters when | On screen | Leaves on |
|---|---|---|---|
| Active | any input | normal | — |
| Dimmed | 30 s before screen off | The compositor dims the picture of every output to `idleDimLevel` in `durationSlow`. The backlight stays as the player set it. Nothing moves underneath | any input: restored in `durationFast`; the input is swallowed |
| Screen off | the "Screen off after" delay | Outputs fade to black in `durationSlow` and turn off (compositor). Audio continues (a paused game makes none) | any input: outputs on in `durationSlow`; the input is swallowed |
| Asleep | the "Sleep after" delay, counted from the last input, or from when the picture moved between the console's screen and a television, if later | as [Sleep and wake](#sleep-and-wake) | wake |

A notice that appears while dimmed or off does not wake the screen; a gamepad found by the no-controller state does ([feedback.md](feedback.md#pairing-without-a-controller)), as does a controller or a keyboard that connects, which counts as activity; a system event that opens a layer or a screen, such as [critical battery](feedback.md#critical-battery), restores it and opens over the screen. The power key acts only as its system event ([Idle and the no-controller state](navigation.md#system-events)). While a [write is in progress](navigation.md#system-events), dimming and screen off apply, sleep does not; "Sleep after" then counts from the end of the write, if later than the last input, so that its result can be seen.

**Two screens.** One idle state for the console: all outputs dim and turn off together. A display change while the screen is dimmed or off follows this state and does not wake it ([multi-screen.md](multi-screen.md#hotplug)). The shell brings every output that becomes enabled to the current state, Active included ([multi-screen.md](multi-screen.md#compositor-contract)). Blanking a secondary output during play is a separate question ([README.md open question 5](README.md#open-questions)).

## Power menu

**Trigger.** A on Home's [power button](experience.md#home) or on Power in [quick access](experience.md#quick-access); the power key held for 3 s, and its short press where sleep is unavailable (it opens over the current screen, a game included). It never opens while a write is in progress ([System events](navigation.md#system-events)). With the quick access Sleep entry and the power key's short press, these are the only places where a player chooses a power action unprompted; dialogs that ask for one in context (critical battery, the installer, the end of an update or a factory reset) are not settings and keep their own buttons.

**Template.** T6 Dialog over the current screen, on the primary output; from quick access, it opens over the menu, which keeps Power as its focused entry and draws it unfocused. No art. The body is a vertical list of Rows at `rowHeight`, each with an icon, and there is no button row.

| Part | Text |
|---|---|
| Title | "Power" |
| Rows | "Sleep" (`moon`, focused), "Restart" (`arrow-clockwise`), "Power off" (`power`). Without sleep: "Restart" (focused), "Power off" |
| Warning, a game open (paused or suspended) | A line in label type, `textSecondary`, under the list: "Restarting or powering off closes <title>. Progress since the game's last save will be lost." (its last sentence changes while a save has failed, [feedback.md](feedback.md#storage)). For a game of a computer (to build, [ADR 0066](../adr/0066-games-of-a-computer.md)): "<title> stays open on <computer>." |

**An app used by touch.** To build ([ADR 0058](../adr/0058-home-by-touch.md)): opened by the power key over an app whose recipe has `touch = true`, the menu has a last row, "Home" (`house`), which does what HOME does. It is the way out by finger of an app whose own button does not answer.

Focus starts on Sleep, which keeps everything, including the game. Where Sleep is absent (first boot, the installer, devices that cannot sleep), focus starts on "Restart": neither entry loses anything, and Restart is first. No second confirmation: the warning shows when something would be lost.

**Left alone.** After 10 s without a press on it, the menu requests sleep, over a game too, where sleep is available. The power key counts as a press, and nothing is counted while the key is held, or while the critical battery dialog or the no-controller state covers the menu; the count starts again once the player sees it. It asks once: after a refusal the menu stays, and the count starts again at the next press. Both follow the Switch, whose power menu opens when the power button is held for 3 s and puts the console to sleep by itself ([Nintendo](https://en-americas-support.nintendo.com/app/answers/detail/a_id/22319)).

**Back.** Closes the menu; focus returns to Home's power button, to the Power entry of quick access, or to the screen it opened over. Once a choice has sent its request, the menu waits for logind's answer ([Power requests](navigation.md#system-events)). **HOME.** Goes home. Held, or `quick`: [Exceptions to quick access](navigation.md#exceptions-to-quick-access).

**Sound.** `panel open` on open, `accept` on a button, `back` on B.

**Two screens.** The dialog is on the primary output; secondary outputs keep their companion.

**Failure.** If logind refuses, the menu stays open and the notice "The console couldn't power off" or "The console couldn't restart" shows (Failure class: tone `danger`, 6 s, `error` sound).

## Power off and restart

**Triggers.** Power off or Restart in the power menu; Restart at the end of an update; Erase in the factory reset; Power off in the installer; logind's long press of the power key (5 s, logind's own threshold, unverified on every device); battery critical (UPower, through logind). Each button only requests the action from logind; the sequence below runs on logind's signal, whoever asked ([Power requests](navigation.md#system-events)). Erase asks systemd instead ([Factory reset](#factory-reset)), and the sequence runs once the reset is requested; the restart does not wait for step 1 then, since the saves are erased. A refused request leaves the screen or dialog that asked as it is, with the notice of its section. While a write is in progress, Restart and Erase are greyed and show "Wait until <operation> finishes" ([Writes in progress](navigation.md#system-events)).

**Sequence**, on `PrepareForShutdown(true)`:

1. If a game is open: `Pause()` (writes its save; 2 s at most), then stop its unit.
2. Every output cross-fades to the boot scene in `durationSlow` (shell). Notices are withdrawn; no hint shows. The H of the logo shows alone, in the middle, once the name has left if the scene showed already: its flame falls to its embers, leaps once and goes out, 0.65 s after logind's signal; then all is `bgBase`. With reduced motion, and in the recovery client, which reads no setting, the logo stays, still.
3. The shell releases its delay inhibitor as soon as the scene covers every output, without waiting for the flame. logind takes the display from the compositor as the session closes, 0.7 to 0.8 s after its signal in the test machine: the flame is out before, and where a machine stops faster, the screen goes dark over embers. The boot scene stays, drawn by the compositor, until the session stops. No component takes over after the compositor ([ADR 0014](../adr/0014-no-splash-before-the-compositor.md)).
4. The session stops and the kernel's screen shows: dark, or where the driver reused the firmware's framebuffer, possibly the firmware's logo (unverified). Power off: the machine powers off. Restart: the screen stays so until the firmware takes over, then [Boot](#boot) runs.

**Given up**, on `PrepareForShutdown(false)`: the shell takes its delay inhibitor again and Home shows, or the step of a [first boot](#first-boot) that is not done. A game that was not stopped yet is suspended.

**Sound.** `accept` on the button that started it; nothing after. No shutdown sound.

**Long press during a hang.** The key held 2 s past the power menu powers off through logind, which acts even if the shell is frozen; the compositor's last frame stays until the session stops. A long press while logind itself is stuck falls to the firmware's forced power off (about 10 s, device-dependent, unverified), which shows nothing: the screen goes dark.

**Back, HOME.** No effect once the sequence has started.

**Two screens.** Every output shows the boot scene, then the kernel's screen.

## Update

System update from a USB drive, the reference path, which never needs a network ([ADR 0020](../adr/0020-offline-first-and-player-engines.md)): the update is on a drive the player prepared. Beside it, once the console is connected, the stage also looks for the latest release online ([ADR 0049](../adr/0049-updates-over-the-network.md)). systemd-sysupdate writes the new version to the inactive slot (`/usr` image, verity data and kernel image); systemd-boot starts the newest version on trial at the next boot ([Boot](#boot)). Player data under `/var` is never written by an update.

**Trigger.** Settings > System > "System update" ([content.md](content.md#system)). The row opens the stage on the step the update is at: Applying while one is applied, Ready once it waits for the restart, Stopped until the player has seen why the last one ended, Found when a USB drive mounted by udisks2 holds an update newer than the running version, otherwise Waiting. With several such drives, Found offers the update of the one connected last. While the stage is in Waiting and the console is connected, by cable or Wi-Fi, it looks online: each time it opens, and when the console connects under it. It does not look a second time after an answer, and says nothing of a network that the console does not have. A connection lost ends the look; the next one starts another. Inserting the drive never opens the stage: it shows only a notice, but the stage in Waiting goes to Found ([content.md](content.md#drive-events-notice-layer)). A drive with the same or an older version offers nothing; no downgrade is offered. The drive layout belongs to the import help ([content.md](content.md#import-help)).

**Looking by itself.** While "Look for updates" is on in [Settings > System](content.md#system), the console also looks online when nothing waits for it: once after it starts or wakes, then 24 h after each answer, or 15 min after a look without one; once more when the switch is turned on, and when the connection that a look lost is back. It looks only while home shows, over a paused game or not, the console is connected, and no update is on a drive, being applied, ready or stopped. A new version gives the notice "Version <new> is available, ready to download from Settings > System" (Info class, `download-simple` icon, 6 s, sound `notice`), once for each version until the console restarts, and never for one that the stage showed. If the answer comes elsewhere than on home, or while the screen is dimmed or off, the notice waits for home and for the player; a launch withdraws it. There is no notice of a version that did not start: the stage still offers it. A look that finds nothing or fails says nothing.

**Template.** T4 Stage for every state, on the primary output. No step indicator.

| State | Title | Body | Control group | Hints |
|---|---|---|---|---|
| Waiting | "System update", `usb` icon | "Plug in a USB drive that holds an update. This console has version <current>." When the only update there is, on a drive, is damaged: "The update on this USB drive is damaged. This console is unchanged." | None, or what the look online came to, in `textSecondary`: `Spinner` for at least 500 ms and "Looking for an update online…"; "This console is up to date."; "The console couldn't look for an update online. Try again later." | B Back |
| Found, online | "System update" | "Version <new> is available online. This console has version <current>. Games, saves and settings are kept." | as Found | B Later, A Update |
| Found | "System update" | "Version <new> is on the USB drive. This console has version <current>. Games, saves and settings are kept." | Buttons "Update" (focused) and "Later" | B Later, A Update |
| Found, battery low (under 30 % and not charging) | "System update" | as Found | "Update" greyed in `textDisabled`, still focusable, with the line "Connect the charger to update." in `textSecondary` beneath it; A on it shows the notice "Connect the charger to update"; it stays focused ([Unavailable elements](navigation.md#within-a-screen)) | B Later, A Update |
| Applying | "Updating" | "Keep the USB drive connected until the update is ready." | Progress bar with the percentage beneath, in tabular figures | B Back |
| Applying, online | "Updating" | "Keep the console connected to the network until the update is ready." | as Applying | B Back |
| Ready | "Update ready" | "Restart to finish. The console restarts with version <new>." With a game open, a second paragraph: "Restarting closes <title>. Progress since the game's last save will be lost." | Buttons "Restart" (focused) and "Later" | B Later, A Restart |
| Stopped, drive removed | `usb`, "Update stopped" | "The USB drive was removed. This console is unchanged." | Button "OK" (focused) | B OK |
| Stopped, online, whatever the reason: systemd-sysupdate does not tell a lost connection from the rest | `network`, "Update stopped" | "The update couldn't be downloaded. This console is unchanged." | Button "OK" (focused) | B OK |
| Stopped, damaged update | `usb`, "Update stopped" | "The update on this USB drive is damaged. This console is unchanged." | Button "OK" (focused) | B OK |
| Stopped, write failure | `hard-drive`, "Update stopped" | "The update couldn't be written. This console is unchanged." | Button "OK" (focused) | B OK |

**Transitions.** The states of the update replace one another on the stack, so B and the buttons that leave go to the screen that opened the update ([navigation.md](navigation.md#navigation-stack)).

| From | Event | To | Effects |
|---|---|---|---|
| Found | Update | Applying | record version <new> in `/var/lib/hearth/update.toml`; start the sysupdate job for the drive's version; take the sleep block inhibitor |
| Found | Later, B | the screen that opened the update | |
| Waiting | a drive holds an update, or the look online finds one | Found | |
| Found, online | the console is no longer connected | Waiting | an A pressed within 500 ms does nothing |
| Found, online | a drive holds an update | Found, with that of the drive | the same |
| Found | drive removed | Waiting, or Found with the update of another drive | an A pressed within 500 ms does nothing: it was meant for the update that went |
| Applying | job progress | Applying | the bar follows the job's `Progress` (0 to 100); never estimated |
| Applying | B | the screen that opened the update | the job continues; Settings > System > System update opens Applying again |
| Applying | job done | Ready, replacing Applying, while Applying is on the stack; otherwise the notice "The system update is ready: restart to finish" (Info class, 6 s) | the record of version <new> says that it is ready; release the inhibitor |
| Applying | drive removed, connection lost, verification or write error | Stopped, replacing Applying, while Applying is on the stack. Otherwise the notice "The system update stopped, and this console is unchanged" (Failure class, 6 s) and Settings > System > System update opens Stopped, until the player closes it or a drive brings another update, damaged or not; Stopped never opens over a game or another screen | the inactive slot is left unused; release the inhibitor |
| Ready | Restart | [Power off and restart](#power-off-and-restart) | request logind `Reboot`; [greyed](navigation.md#within-a-screen) during a write ([Power off and restart](#power-off-and-restart)) |
| Ready | Later, B | the screen that opened the update | the new version starts at the next restart or power on; Settings > System > System update opens Ready again (with its warning about an open game) |
| Stopped | OK, B | the screen that opened the update | |

A power cut during Applying leaves the running version untouched; its record does not say that the update is ready, so the next boot shows no notice and the drive offers the update again. A power cut in the half minute or so after Ready can lose the update as well: the running version starts again and the drive offers the update again.

**Rollback.** Automatic, at boot ([Boot](#boot)): no screen, the notice only. The shell's settings and library formats under `/var/lib/hearth/` stay readable by the previous version, because a rollback boots it on data the newer version wrote. A version that failed to start is offered again as long as the drive is connected, and whenever it is inserted again; there is no manual rollback in v1.

**Sound.** `accept` and `back` on buttons; `error` when a Stopped state appears; none on completion.

**Two screens.** The stage on the primary output; secondary outputs keep their companion (time and date).

## Factory reset

**Trigger.** Settings > System > "Factory reset", or the failure screen ([Unrecoverable failure](#unrecoverable-failure)).

**Mechanism.** A factory reset empties the state partition, `/etc` and `/var`: the shell starts a polkit-authorized system unit, which requests it, then restarts the console; at the next boot systemd-repart re-creates the partition (`FactoryReset=yes`), and first boot runs. The system version does not change, unless an update waits for the restart: that version then starts, on trial, with the new state. The request holds until the next start, whatever starts it.

**Screens.**

| Step | Template | Text |
|---|---|---|
| Explain | T4 Stage | Title "Factory reset". Body "Erases every game, profile, save, setting, controller pairing and known network, then restarts the console as new. The system stays on version <current>." When an update waits for the restart, the last sentence is "The update to version <new> is kept." Control group: button "Back" (focused), then below it button "Erase everything" |
| Confirm | T6 Dialog over the stage | Title "Erase everything?". Body "<n> games, the settings and every profile with its saves will be erased. This can't be undone." (with one game: "1 game, the settings and every profile with its saves will be erased. This can't be undone."; with no game: "Profiles, saves and settings will be erased. This can't be undone."). Buttons "Cancel" (focused), "Erase" |
| Restart | Boot scene | [Power off and restart](#power-off-and-restart), then [Boot](#boot) |
| After | T4 Stage | [First boot](#first-boot), step 1 |

The erase at boot recreates a partition rather than overwriting it, so the standby fill and the boot scene show for at most a few seconds longer than usual (unverified on large disks).

**Back.** Explain: back to Settings > System (the "Back" button does the same). Confirm: Cancel, until Erase has sent its request ([Power requests](navigation.md#system-events)). **HOME.** Explain and Confirm: home; held, quick access.

**Failure.** If the request unit fails, the dialog stays and the notice "The console couldn't be reset" shows (Failure class: tone `danger`, 6 s, `error` sound); nothing is erased. The unit that makes the request also restarts the console, so the erase never waits for a later start. Neither sleep nor a new start of the shell stops a reset that the player confirmed.

**Sound.** `accept`, `back`; every button plays `accept`.

**Two screens.** Explain and Confirm on the primary output; secondary outputs keep their companion; then the boot scene everywhere.

## Installation

**Preparing and booting the drive.** The installer drive is prepared on a computer, outside the console: exception (a) of [principle 7](experience.md#principles). The console boots from it with the firmware's own boot key, which belongs to the firmware and not to Hearth (exception (b) of [principle 7](experience.md#principles)), so the documentation of each supported device names its key (there is no in-house hardware profile format, [ADR 0009](../adr/0009-inputplumber-and-standard-hardware-knowledge.md)). Steam Deck: hold Volume down and press Power to open the firmware's boot manager, then choose the drive (unverified: not confirmed against Valve's documentation). Once the installer runs, a controller is enough.

**Trigger.** The console booted from the installation medium, which its kernel command line tells ([technical-needs.md](technical-needs.md#installer-detection)). The USB image is an installer only; it does not offer play. With no controller connected, the [no-controller state](feedback.md#no-controller) shows over the installer, whatever its state.

**Flow**, T4 Stage on the primary output; [StepDots](design-system.md#components) at the bottom left (three dots: language, install, done). Secondary outputs show the boot scene.

| State | Title | Body | Control group | Hints |
|---|---|---|---|---|
| Language | "Language" | as [First boot](#first-boot) step 1 | Language list; A on a language opens Choose, or No drive when no internal drive is large enough | A Choose |
| Choose | "Install Hearth" | "Hearth will be installed on this console's internal storage. Everything on it will be erased, including any other system." | One row per internal drive large enough (its model, "Internal storage" when it is unknown, with its size as the value), then button "Install". Focus starts on the first drive row, or on "Install" when there is a single drive; that single drive row then shows its check in `textSecondary` and is not focusable | B Back, A Choose (a drive) or Install |
| Choose, battery low (under 50 % and not charging) | "Install Hearth" | as Choose | "Install" greyed in `textDisabled`, still focusable, with the line "Connect the charger to install." in `textSecondary` beneath it; A on it shows the notice "Connect the charger to install" ([Unavailable elements](navigation.md#within-a-screen)) | B Back, A Install |
| No drive | "Install Hearth" | "No internal storage large enough was found. Hearth needs at least 32 GB." (minimum unverified) | Button "Power off" | B Back, A Power off |
| Confirm | T6 Dialog: "Erase <model> · <size>?" | "Everything on it will be erased. This can't be undone." | "Cancel" (focused), "Erase and install"; if the battery got low meanwhile, "Erase and install" leads back to Choose with the notice "Connect the charger to install" | B Cancel |
| Installing | "Installing" | "Keep the USB drive connected and the console turned on." | Progress bar and percentage | none |
| Done | "Installation complete" | "Power off the console, remove the USB drive, then turn the console on." | Button "Power off" (focused) | A Power off |
| Failed | "Installation failed" | "The internal storage couldn't be written." | Buttons "Try again" (focused), "Power off"; with the battery low, "Try again" is greyed as "Install" in Choose | B Back, A Try again |

**Mechanism.** Install starts `hearth-install@<disk>.service`, in which systemd-repart copies the running version onto the chosen disk, authorized by polkit ([ADR 0028](../adr/0028-updates-and-installation-by-systemd.md)). The chosen language is copied to the new `/var` with first boot's step-1 record, so first boot on the internal storage starts at step 2 ([First boot](#first-boot)). Progress comes from the service; without it the bar cannot be shown ([technical-needs.md](technical-needs.md#installation-service)). A shell that restarts meanwhile asks systemd for that service, and shows Installing or Done again.

The installer ends with Power off rather than Restart because the running system lives on the USB drive and the firmware may boot it again.

**Back.** Choose and No drive: back to Language, its current value focused. Failed: back to Choose, Install focused; "Try again" leads there too once the drive chosen is gone, so that no other one is erased without being confirmed; both lead to No drive when no drive is left. Installing and Done: [Exceptions to B](navigation.md#exceptions-to-b). Done and Failed focus their first button. **HOME.** A press does nothing. Held, or `quick`: quick access with Volume, Screen (with `screen-choice`), Brightness and Power only, without Sleep in its power menu; during Installing without its Power entry (a long press still powers off; the internal storage is then left unbootable and the installer can run again).

**Idle.** Dimming and screen off apply; sleep is unavailable in the installer ([System events](navigation.md#system-events)).

**Sound.** `boot` with the first frame of the first screen; interface sounds; `error` on Failed.

**Two screens.** Primary output only; others show the boot scene.

## Unrecoverable failure

Three cases, from most to least likely. In none of them is a log line, unit name or error code shown.

**1. The shell cannot start**. `hearth-shell.service` restarts after a crash; a restart is invisible ([experience.md](experience.md#states-and-transitions)): the compositor keeps the last shell frame on screen until the new shell's first frame has faded in over it, and the game, if any, continues. When the unit reaches its start limit (4 starts in 150 s, each at most 30 s long), it enters the failed state and `hearth-recovery`, a separate client of the compositor, takes the shell's place and draws the failure screen on the primary output and the boot scene on the others ([ADR 0015](../adr/0015-text-is-a-client-surface.md); its needs are in [technical-needs.md](technical-needs.md#failure-screen)). The compositor draws no text. The recovery client reads the interface language from the system locale, like the shell.

While a game is being played, the recovery client shows nothing and the player keeps playing; a game that the shell left paused under its menu goes on. On HOME, pressed or held, or when the game ends, it stops the game, which lets the engine write its save, then shows the screen. A restart or a power off meanwhile waits for the game to stop, as in [Power off and restart](#power-off-and-restart).

| Screen | Content (centred under the wordmark, `bootMessageWidth` wide) | Hints (bottom right) |
|---|---|---|
| Failure | Title "The console couldn't start". Body "Restart it. If this keeps happening, a factory reset erases all data and may fix it." Below it, a list of rows: "Restart" (focused) and "Factory reset" | A "Choose" |
| Confirm | A T6 Dialog over the failure screen. Title "Erase everything?". Body "Games, profiles, saves and settings will be erased. This can't be undone." Buttons "Cancel" (focused) and "Erase" | B "Cancel" |

The wordmark moves up by half the text block's height so wordmark and text together are centred. The screen follows the button grammar: up and down move between the rows and A acts on the focused row. Restart restarts through logind. Factory reset opens Confirm with Cancel focused, B cancels it until Erase has sent its request ([Power requests](navigation.md#system-events)), and Erase requests the factory reset and restarts. The erase needs a move to Factory reset, a press of A, a move to Erase and a second press of A, so repeated presses of A cannot erase anything. Y has no meaning. Once the screen is shown, HOME, the power key's short press and every other action do nothing; the long press powers off (exception (c) of [principle 7](experience.md#principles)). No sound.

**Controllers on the failure screen.** The screen answers any controller that connects: paired controllers reconnect by themselves (they are trusted in BlueZ, which runs without the shell), and a wired one answers as it is plugged in. The recovery client registers no pairing agent and shows no [no-controller state](feedback.md#no-controller), so a controller that was never paired cannot be paired here; the power long press is the way out then (exception (c) of [principle 7](experience.md#principles)). The screen answers A, B and the directions only.

**2. A new version cannot start**. Handled by the boot trial ([Boot](#boot)): restarts, then the previous version and its notice.

**3. No session can run.** When the session cannot run (the compositor or the recovery client cannot start within their limits), Plymouth shows flat `bgBase` and one sentence, without the wordmark: "The console couldn't start. Hold the power button to turn it off." The sentence is in English whatever the interface language, because choosing a translation would need a program running as root ([ADR 0015](../adr/0015-text-is-a-client-surface.md)). No input other than the power key is read: this is exception (c) of [principle 7](experience.md#principles), since no program that reads a controller can run, and the sentence names the power button for that reason.

**Two screens.** Case 1: failure screen on the primary output, boot scene on the others. Case 3: the sentence on every output.

## Tokens and components

The screens here use the Wordmark, ProgressBar and StepDots components ([design-system.md](design-system.md#components)). Their sizes (`wordmarkSize`, `bootMessageWidth`, `meterHeight`, `stepDot`, `stepDotActive`) are in [Sizes](design-system.md#sizes); `idleDimLevel` is a `Tokens` value. This document adds no token.

The 500 ms wake swallow, the 500 ms of the flame around a sleep, the 30 s dim lead and the 120 s trial limit are constants of the Rust state, like the other input timings.
