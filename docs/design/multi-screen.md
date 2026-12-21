# Multiple screens

Every enabled output shows a `home` toplevel of the shell; the HOME menu and notices are always on the primary output ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml)). Focus and the hint bar are only ever on the primary output. "Two-screen game" means a game made for two screens; the interface never names its platform.

## Display modes

When an external display is connected and the device has a built-in panel (and its lid is not closed, [Lid](#lid)), the player chooses which screens are on. The condition is `screen-choice` in [navigation.md](navigation.md#schema).

| Mode | Enabled outputs | Primary |
|---|---|---|
| External | The external display | The external display |
| This screen | The built-in panel | The built-in panel |
| Both | Both | The external display; the built-in panel shows its [companion](#secondary-output-home-in-the-foreground) |

A game's picture is never duplicated: each of its screens is on exactly one output. A one-screen game is on the primary output, and the other output, in Both, follows the rules of the sections below. With a two-screen game in Both, screen 0 is on the primary output and screen 1 on the other ([Two-screen game on two outputs](#two-screen-game-on-two-outputs)).

- **Where to change it.** The "Screen" row of the [HOME menu](experience.md#the-home-menu), a value row whose values left and right cycle in the order above, and the same setting in [Settings > Display](content.md#display). Both rows are present only while `screen-choice` holds: otherwise there is no choice to make, and they are [hidden](navigation.md#within-a-screen). Their value does not repeat while a direction is held, and it applies once it has rested for 1 s (a timer of the shell's Rust state), so going from External to Both never runs a modeset per step; a value that has not rested yet applies at once when focus leaves the row or the menu closes, but sleep, or a change of the connected displays or of the lid, discards it. The change needs no dialog and the game keeps running ([Game continuity](#game-continuity)).
- **Icons.** `tv` for External, `stay_current_landscape` for This screen, `devices` for Both ([icon table](design-system.md#icons)). The icon of the current mode shows at the bottom left of Home, beside the connected controllers, and at the left of the HOME menu's bottom row, while `screen-choice` holds. The Screen row of the HOME menu shows its value as text; its own icon is `monitor` in every mode.
- **Several external displays.** With a built-in panel, the mode applies to one external display, the one in use, and every other external display stays off, in every mode. The mode is remembered for that display only ([Memory](#hotplug)). A display that connects becomes the one in use, except one that returns within the window of [Hotplug](#hotplug), which takes back the role it had: in use or off. A starting shell, which cannot tell a boot from its own restart, keeps the enabled external display as the one in use when exactly one external display is enabled. Otherwise, at its start as when the one in use disconnects, the one in use is the connected display most recently used in the [memory](#hotplug), or, when none is in it, the first in the order the compositor advertises ([Compositor contract](#compositor-contract)).
- **Machines without a built-in panel** have no mode: every connected output is on, and [Arrangement](#arrangement) chooses the primary.

## Hotplug

A display that connects or disconnects is handled like a console in a dock: no dialog, no question and no pause, whatever is on screen, a game included.

- **Connect.** With a built-in panel, the mode remembered for that display applies to it. A display never seen before gets External: the new display becomes the primary output and the built-in panel turns off, in one request ([Compositor contract](#compositor-contract)). Games and Home move to the new primary output. Without a built-in panel, the new output is enabled; if it is the primary chosen in [Screen arrangement](#arrangement), it becomes the primary again, and otherwise the primary stays.
- **Disconnect.** A disconnect always applies at once. When the display was the one in use, the compositor itself makes the built-in panel primary, enabling it if it was off ([Compositor contract](#compositor-contract)), so it lights immediately unless the screen is off, and the shell then applies its policy. The mode remembered for the display is not changed by its removal, so the next connection applies it.
- **Return during sleep or wake.** If the same output returns during sleep or within 5 s of waking, it gets back what it had with no notice (its remembered mode, or, without a built-in panel, its place as primary, whether chosen or not), and the return withdraws the notice that the disconnect raised, accepting one brief switch in between: a television on HDMI may report a disconnect and reconnect on wake. The 5 s window is a timer in the shell's Rust state, started at wake. After those 5 s a return is an ordinary connection.
- **Notice.** A change that moves the picture to another display shows one notice naming the display that is now primary: "Now showing on <display name>", or "Now showing on this screen" for the built-in panel ([feedback.md](feedback.md#displays)). A connection whose remembered mode leaves the picture where it was (This screen) shows no notice, and a change made with the Screen row or in Screen arrangement shows neither this notice nor the [audio notice](feedback.md#volume): the player made it and sees it. When another change moves the audio output as well, only this notice shows: it implies that the audio moved ([feedback.md](feedback.md#volume)).
- **Idle.** A display change while the screen is dimmed or off, or while the console sleeps, follows the idle state ([lifecycle.md](lifecycle.md#idle)): the new primary output is dimmed, or kept off, to match it, and the change does not wake the screen. An output that becomes enabled while the screen is dimmed may show at full brightness until the shell dims it.
- **Memory.** The mode is remembered per external display. The key is the display's EDID identity: make, model and serial together. Two displays that report the same three values share one memory; this collision is accepted. A display with no EDID is keyed on its connector name. The memory keeps the 16 most recently used displays, a connection or a change of mode being a use, and forgets the oldest. It is part of the shell's settings struct.
- **Refused request.** When the compositor refuses a `configure_outputs` ([Compositor contract](#compositor-contract)), the Screen row returns to the mode in effect, the shell stores neither a mode nor a chosen primary, and the notice "The console couldn't switch screens" shows ([feedback.md](feedback.md#displays)).

## Lid

The lid stays logind's: it alone decides whether a closed lid sleeps the device ([logind configuration](technical-needs.md#logind-configuration)). The shell's only role is the display mode while the lid is closed and the device is docked.

With an external display connected, closing the lid disables the built-in panel: the mode is External while the lid is closed, whatever is remembered, and the lid does not put the device to sleep (`HandleLidSwitchDocked=ignore`). While the lid is closed `screen-choice` does not hold, so the Screen row is hidden; opening the lid applies the remembered mode again. The shell reads the lid from logind (`LidClosed`). With no external display connected and no docking station attached, a closed lid sleeps the device as before ([lifecycle.md](lifecycle.md#sleep-and-wake)). When the last external display disconnects with the lid closed, the device is no longer docked, unless a docking station is attached, which logind also counts as docked (unverified on target devices): logind re-checks the lid when the docked state changes and applies `HandleLidSwitch` (unverified, [technical-needs.md](technical-needs.md#logind-configuration)), and the shell requests nothing. A lid that closes or opens and changes which display shows the picture raises the same notice "Now showing on <display name>" as a hotplug ([Hotplug](#hotplug)). In Both, closing the lid turns the built-in panel off and the external display stays primary; opening it turns the panel on again in Both.

## Secondary output, home in the foreground

A companion view of the focused game: art (`companionArt`), "Paused" if suspended, title in display type, then three plain rows (as a [Row](design-system.md#components): label in body type in `textPrimary`, value in `textSecondary`): play time, last played, last save. In the library and settings it shows the same for the focused game, or the time and date when nothing applies. It updates with focus, cross-fading in `durationSlow`, and never takes focus.

## Secondary output during a one-screen game

The compositor dims the secondary home. The shell shows one block, its left edge at `marginX`, in `textTertiary` on flat `bgBase`: the time (`companionClockSize`), then a heading line "Now playing: <title>", then a caption line with the HOME glyph and "opens the menu". To limit burn-in on OLED panels the block moves to a new position within `burnInShift` every minute. Blanking the output after a period without input needs an idle signal that only the compositor can give, since the shell receives no input during play ([open question 5](README.md#open-questions)).

## Two-screen game on two outputs

Screen 0 on the primary output, screen 1 on the secondary, each scaled to fit. The HOME menu opens on the primary output; the secondary is dimmed by the compositor while it is open.

## One output

A two-screen game alone on one output is shown side by side, as [`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml) defines; scale and spacing are the compositor's. The HOME menu's "Screen layout" row (M4), a value row that left and right cycle, shows only while both screens share one output and offers, once the protocol carries it ([open question 2](README.md#open-questions)):

| Layout | Description |
|---|---|
| Side by side | Both screens at the same scale (default on landscape outputs) |
| Stacked | Screen 0 above screen 1 (default on portrait outputs) |
| Large and small | Screen 0 large, screen 1 small in a corner |
| Screen 0 only, screen 1 only | One screen at a time: these are two values of the row, so the row also chooses which screen shows |

## Arrangement

On a machine with no built-in panel and two or more outputs, Settings > Display > Screen arrangement shows the outputs as rectangles in their logical arrangement and lets the user choose the primary one: the shell owns the setting and sends it to the compositor as the primary of its [output configuration](#compositor-contract) ([open question 4](README.md#open-questions), decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md), amended by [ADR 0026](../adr/0026-display-switching-without-dialogs.md)). A machine with a built-in panel chooses by [display mode](#display-modes) instead.

The chosen primary is stored under the display's identity, the same key as the mode [memory](#hotplug). It is kept while the display is away, and the shell sends it again when the display reconnects.

Controls: a T3 page (name in heading type) with one row per output, each a device row with the `tv` icon, the output's name as label and its size as value ("<name>", "1920 × 1080"), the current primary marked by `check` on the right. It is a single-choice page: it opens and returns on the current primary, and A on a row makes it primary at once and closes the page ([navigation.md](navigation.md#within-a-screen)); the HOME menu, notices and focus move to it. B returns to the Screen arrangement row without a change. Hints: B Back, A Choose. The rectangles above are a picture and take no focus; every action is reachable with the rows.

## Compositor contract

The boundary between the shell, which holds the policy, and the compositor, which holds the outputs ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml); [ADR 0026](../adr/0026-display-switching-without-dialogs.md)).

- **Every connected output is advertised.** The compositor advertises each connected output, enabled or not, as a `hearth_display_v1` object carrying its built-in flag and its identity, says which are enabled in `output_configuration`, and reports the connection and the removal of a disabled output as of an enabled one. It advertises the outputs in connection order and keeps that order across shell restarts. `wl_output` exists for enabled outputs only.
- **One request, one answer.** `configure_outputs` names outputs by these output objects and carries the enabled outputs and the primary output together, and the compositor applies them as one change: it enables the new outputs before it disables the old ones, so there is no moment with no output, and reports no intermediate state. Both displays may be lit briefly during the change. An event answers every request with the resulting enabled outputs and primary and the serial of the request it answers: the request's own values, or, when the compositor could not apply it, the previous state. An event the compositor sends without a request carries serial 0, so it is never read as a refusal. A request that enables no output, whose primary is not one of its enabled outputs, or that names a removed output is refused the same way. `set_primary_output` is replaced by it.
- **Built-in flag.** Each output carries a `built_in` flag, derived from the connector type (eDP, LVDS, DSI), with an override, the udev property `HEARTH_BUILT_IN` of the connector's device, for a machine whose panel the connector does not tell ([ADR 0009](../adr/0009-inputplumber-and-standard-hardware-knowledge.md): hardware knowledge is data, never code naming a machine).
- **Identity.** An output's identity is its EDID make, model and serial, or its connector name for a display with no EDID; the shell builds the key of its memory from it ([Memory](#hotplug)). The output object also carries the connector name, which is the name of an enabled output's `wl_output`.
- **Policy in the shell.** Hotplug policy, the per-display memory and the mode live in the shell, and so does the lid's display mode. The shell takes the output policy with a request on its `hearth_shell_v1` binding; binding alone does not take it, and the recovery client does not make the request ([technical need](technical-needs.md#output-configuration)). While the shell holds the output policy the compositor changes nothing by itself, except as the invariant below requires. A shell that takes it again applies its policy to the outputs as they are; the configuration the compositor holds survives a shell restart, as the primary output does ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md), "Primary output").
- **Never no output, never no primary (invariant).** Whenever no output is enabled and one is connected, after a disconnection as after a connection, the compositor itself enables the built-in panel, or else the first connected output, as the primary. When the primary output disappears and others stay enabled, it makes the built-in panel primary, or else the first enabled output. It reports the result in the event that answers `configure_outputs`, sent without a request, and the shell then applies its own policy. Neither a hung shell nor the recovery client can therefore leave no output enabled; a lid closed over the only enabled panel while no client holds the policy leaves the configuration as it is, and opening the lid shows the panel.
- **Starting level.** An output that becomes enabled starts at level 0 when the last primary output was at 0 or fading to it, so nothing lights while the screen is off. Otherwise it starts at 1. While no `hearth_shell_v1` object exists it always starts at 1, and destroying the object forgets the last level, so a lost shell never leaves a display dark. The shell then brings every output that becomes enabled to its current [idle state](lifecycle.md#idle): level 1 and the player's brightness when active or waking, dimmed by the means that output uses, or level 0 when off or asleep. The starting level only prevents a flash; it never decides what stays on screen.
- **No output policy.** While no client holds the output policy (no shell is bound, or only the recovery client is), the compositor applies its default. On a device with a built-in panel, a new external display becomes the primary output and the built-in panel stays on. Without a built-in panel, a new output is enabled and the primary stays. The invariant holds, no display mode applies and the lid is logind's alone.

## Game continuity

A change of output never pauses a game and never ends it.

- **Never duplicated.** Each screen of the game is on exactly one output: a one-screen game on the primary output, the two screens of a two-screen game as [Two-screen game on two outputs](#two-screen-game-on-two-outputs) says. Nothing is mirrored.
- **Last frame held.** The compositor keeps showing the game's last frame until the new output shows the game's first frame at its new size, so the picture never goes black. The held frame is scaled to fit and centred on black, playing or paused, as the [bars](design-system.md#game-picture) are, and so is that of a game that keeps another size; for a paused game the first frame at the new size comes after Resume. The game receives the new size through the usual configure sequence and keeps running.
- **Audio.** The shell's audio policy moves the audio to the new primary display only when the current audio output is the previous display's or the built-in speakers. Headphones and a speaker the player chose stay ([feedback.md](feedback.md#volume)).
- **Original screen.** The game's "Original screen" setting settles again on the new output, as [ADR 0024](../adr/0024-original-screen.md#fit-to-the-screen-and-to-the-machine) specifies: a level already in the engine's cache for that output applies at once, and an output not yet in it is measured during the held frame, a short hitch with no pause. The game host tells a built-in panel by its connector name; a device whose profile overrides the compositor's `built_in` flag needs the game host to learn that flag too ([technical-needs.md](technical-needs.md#built-in-flag-for-the-game-host)).

## Open questions

- **A machine that cannot drive both displays at once.** The new output is enabled before the old one is disabled, which needs hardware that can drive both for a moment. Where it cannot, the change is refused and the picture stays; whether any target machine is in this case is unverified.
- **Games through Proton that do not handle a resize.** A game that expects a fixed display size may not follow the new size of a change of output; whether it shows a wrong picture, stays on the old size or must restart is unverified. No Proton engine ships yet ([ADR 0020](../adr/0020-offline-first-and-player-engines.md)).
