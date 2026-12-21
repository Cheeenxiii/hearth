# Multiple screens

Every output shows a `home` toplevel of the shell; the HOME menu and notices are always on the primary output ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml)). Focus and the hint bar are only ever on the primary output. "Two-screen game" means a game made for two screens; the interface never names its platform.

## Display modes

When an external display is connected and the device has a built-in panel (and its lid is not closed, [Lid](#lid)), the player chooses which screens are on. The condition is `screen-choice` in [navigation.md](navigation.md#schema).

| Mode | Enabled outputs | Primary |
|---|---|---|
| External | The external display | The external display |
| This screen | The built-in panel | The built-in panel |
| Both | Both | The external display; the built-in panel shows its [companion](#secondary-output-home-in-the-foreground) |

Hearth shows one output at a time to a game, never a mirror of it: the game is on the primary output, and the other output, in Both, follows the rules of the sections below. With a two-screen game in Both, the game's screens fill the two outputs ([Two-screen game on two outputs](#two-screen-game-on-two-outputs)).

- **Where to change it.** The "Screen" row of the [HOME menu](experience.md#the-home-menu), a value row whose values left and right cycle in the order above, and the same setting in [Settings > Display](content.md#display). Both rows are present only while `screen-choice` holds: otherwise there is no choice to make, and they are [hidden](navigation.md#within-a-screen). A change applies at once, with no dialog, and the game keeps running ([Game continuity](#game-continuity)).
- **Icons.** `tv` for External, `stay_current_landscape` for This screen, `devices` for Both ([icon table](design-system.md#icons)). The icon of the current mode shows at the bottom left of Home, beside the connected controllers, and in the bottom row of the HOME menu, while `screen-choice` holds.
- **Machines without a built-in panel** have no mode: every connected output is on, and [Arrangement](#arrangement) chooses the primary.

## Hotplug

A display that connects or disconnects is handled like a console in a dock: no dialog, no question and no pause, whatever is on screen, a game included.

- **Connect.** The mode remembered for that display applies. A display never seen before gets External: the new display becomes the primary output and the built-in panel turns off, in one atomic step ([Compositor contract](#compositor-contract)). Games and Home move to the new primary output.
- **Disconnect.** When the display was the one in use, the built-in panel comes back and is primary. The mode remembered for the display is not changed by its removal, so the next connection applies it.
- **Return during sleep or wake.** An output that disappears and returns during sleep, or within 5 s of waking, is not a change: a television on HDMI may report a disconnect and reconnect on wake. Its mode is restored with no notice and no intermediate switch to the built-in panel. After those 5 s a disconnect is an ordinary one.
- **Notice.** Either change shows one notice naming the display that is now primary: "Now showing on <display name>", or "Now showing on this screen" for the built-in panel ([feedback.md](feedback.md#displays)). A change the player makes with the Screen row shows no notice: the picture is the feedback. When the change also moves the audio output, only this notice shows: it implies that the audio moved ([feedback.md](feedback.md#volume)).
- **Memory.** The mode is remembered per external display, keyed on the display's EDID identity: make, model and serial together. Two displays that report the same three values share one memory; this collision is accepted. A display that reports no EDID has no identity and is never remembered: External applies at each connection. The memory is part of the shell's settings struct.

## Lid

With an external display connected, closing the lid disables the built-in panel: the mode is External while the lid is closed, whatever is remembered, and the lid does not put the device to sleep ([logind configuration](technical-needs.md#logind-configuration)). While the lid is closed `screen-choice` does not hold, so the Screen row is hidden; opening the lid applies the remembered mode again. The shell reads the lid from logind (`LidClosed`). With no external display connected, a closed lid sleeps the device as before ([lifecycle.md](lifecycle.md#sleep-and-wake)). When the lid is closed and the last external display disconnects, the shell does not enable the built-in panel: it requests sleep from logind (`Suspend`, [Power requests](navigation.md#system-events)), since logind decided nothing when the lid closed. A lid that closes or opens and changes which display shows the picture raises the same notice "Now showing on <display name>" as a hotplug ([Hotplug](#hotplug)). In Both, closing the lid turns the built-in panel off and the external display stays primary; opening it turns the panel on again in Both.

## Secondary output, home in the foreground

A companion view of the focused game: art (`companionArt`), "Paused" if suspended, title in display type, then three plain rows (as a [Row](design-system.md#components): label in body type in `textPrimary`, value in `textSecondary`): play time, last played, last save. In the library and settings it shows the same for the focused game, or the time and date when nothing applies. It updates with focus, cross-fading in `durationSlow`, and never takes focus.

## Secondary output during a one-screen game

The compositor dims the secondary home. The shell shows one block, its left edge at `marginX`, in `textTertiary` on flat `bgBase`: the time (`companionClockSize`), then a heading line "Now playing: <title>", then a caption line with the HOME glyph and "opens the menu". To limit burn-in on OLED panels the block moves to a new position within `burnInShift` every minute. Blanking the output after a period without input needs an idle signal that only the compositor can give, since the shell receives no input during play ([open question 5](README.md#open-questions)).

## Two-screen game on two outputs

Screen 0 on the primary output, screen 1 on the secondary, each scaled to fit. The HOME menu opens on the primary output; the secondary is dimmed by the compositor while it is open.

## One output

A two-screen game alone on one output is shown side by side, as [`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml) defines; scale and spacing are the compositor's. The HOME menu's "Screen layout" row (M4), a value row that left and right cycle, offers, once the protocol carries it ([open question 2](README.md#open-questions)):

| Layout | Description |
|---|---|
| Side by side | Both screens at the same scale (default on landscape outputs) |
| Stacked | Screen 0 above screen 1 (default on portrait outputs) |
| Large and small | Screen 0 large, screen 1 small in a corner |
| Screen 0 only, screen 1 only | One screen at a time: these are two values of the row, so the row also chooses which screen shows |

## Arrangement

On a machine with no built-in panel and two or more outputs, Settings > Display > Screen arrangement shows the outputs as rectangles in their logical arrangement and lets the user choose the primary one: the shell owns the setting and sends it to the compositor as the primary of its [output configuration](#compositor-contract) ([open question 4](README.md#open-questions), decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md), amended by [ADR 0026](../adr/0026-display-switching-without-dialogs.md)). A machine with a built-in panel chooses by [display mode](#display-modes) instead.

Controls: a T3 page (name in heading type) with one row per output, each a device row with the `tv` icon, the output's name as label and its size as value ("<name>", "1920 × 1080"), the current primary marked by `check` on the right. It is a single-choice page: it opens and returns on the current primary, and A on a row makes it primary at once and closes the page ([navigation.md](navigation.md#within-a-screen)); the HOME menu, notices and focus move to it. B returns to the Screen arrangement row without a change. Hints: B Back, A Choose. The rectangles above are a picture and take no focus; every action is reachable with the rows.

## Compositor contract

The boundary between the shell, which holds the policy, and the compositor, which holds the outputs ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml); [ADR 0026](../adr/0026-display-switching-without-dialogs.md)).

- **One atomic request.** `configure_outputs` carries the enabled outputs and the primary output together, and the compositor applies them in one atomic commit: turning the panel off and the external display on never takes two steps, so no frame shows with no output, or with both in a state the player did not choose. An event answers every request with the resulting enabled outputs and primary: the request's own values, or, when the compositor could not apply it, the previous state. A request that enables no output is refused the same way. `set_primary_output` is replaced by it.
- **Built-in flag.** Each output carries a `built_in` flag, derived from the connector type (eDP, LVDS, DSI), with an override in the device profile for a machine whose panel the connector does not tell ([ADR 0009](../adr/0009-inputplumber-and-standard-hardware-knowledge.md): hardware knowledge is data, never code naming a machine).
- **Identity.** An output is identified by its EDID make, model and serial. The compositor reports the three; the shell builds the key of its memory from them.
- **Policy in the shell.** Hotplug policy, the per-display memory, the mode and the lid live in the shell. While the shell is bound the compositor changes nothing by itself. A shell that binds again applies its policy to the outputs as they are; the configuration the compositor holds survives a shell restart, as the primary output did ([ADR 0017](../adr/0017-shell-restart-and-output-power.md)).
- **No shell bound.** The compositor's default: a new external display becomes the primary output and the built-in panel stays on.

## Game continuity

A change of output never pauses a game and never ends it.

- **One output at a time.** The game's toplevel is on the primary output only; nothing is mirrored.
- **Last frame held.** The compositor keeps showing the game's last frame until the new output shows the game's first frame at its new size, so the picture never goes black. The game receives the new size through the usual configure sequence and keeps running.
- **Audio.** Audio follows the active display through the shell's audio policy: the new primary display's audio becomes the output, except that headphones win: while headphones are the output, a display change leaves it alone ([feedback.md](feedback.md#volume)).
- **Level cache.** The game host keeps the per-display level cache, so switching back to a display seen before is instant.
- **Original screen.** The game's "Original screen" setting ([ADR 0024](../adr/0024-original-screen.md)) settles again from the new output's panel kind: built-in panel or television.

## Open questions

- **Games through Proton that do not handle a resize.** A game that expects a fixed display size may not follow the new size of a change of output; whether it shows a wrong picture, stays on the old size or must restart is unverified. No Proton engine ships yet ([ADR 0020](../adr/0020-offline-first-and-player-engines.md)).
- **Gap on disconnect.** When the last enabled output disappears, the compositor lights nothing until the shell's request enables the built-in panel; whether the compositor enables the built-in panel itself at that moment, as its default does with no shell bound, is not agreed.
