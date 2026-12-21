# Multiple screens

Every output shows a `home` toplevel of the shell; the HOME menu and notices are always on the primary output ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml)). Focus and the hint bar are only ever on the primary output. "Two-screen game" means a game made for two screens; the interface never names its platform.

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

With two outputs, Settings > Display > Screen arrangement shows both outputs as rectangles in their logical arrangement and lets the user choose the primary one: the shell owns the setting and sends it to the compositor ([open question 4](README.md#open-questions), decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)).

Controls: a T3 page (name in heading type) with one row per output, each a device row with the `tv` icon, the output's name as label and its size as value ("<name>", "1920 × 1080"), the current primary marked by `check` on the right. It is a single-choice page: it opens and returns on the current primary, and A on a row makes it primary at once and closes the page ([navigation.md](navigation.md#within-a-screen)); the HOME menu, notices and focus move to it as in [feedback.md](feedback.md#displays). B returns to the Screen arrangement row without a change. Hints: B Back, A Choose. The rectangles above are a picture and take no focus; every action is reachable with the rows.
