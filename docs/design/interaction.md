# Interaction

## Actions

The shell receives semantic actions from the compositor ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml)); which physical button produces which action belongs to InputPlumber profiles ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)). Meaning in the shell:

| Action | Hint label | Meaning |
|---|---|---|
| `accept` | A | Activate the focused element |
| `back` | B | Go back one level ([Back](#back-and-home)) |
| `option` | ≡ | Options of the focused element (game options panel) |
| `action` | Y | The screen's own action: sort and filter in the library |
| `context`, `select` | | Reserved; no effect |
| `up`, `down`, `left`, `right` | | Move focus; adjust a focused value with left and right |
| `l1`, `r1` | L, R | Previous, next tab |
| `l2`, `r2` | two glyphs, L2 and R2 | Previous, next letter or page in the library |
| `guide` | ⌂ | HOME: opens the HOME menu ([experience](experience.md#the-home-menu)) |
| `quick` | ··· | The same HOME menu (the Steam Deck's ··· button); no other meaning |

A press acts on press, except `guide`, which acts on release. Keyboard keys from keyboards InputPlumber does not manage map to the same actions: arrows, Enter (accept), Escape (back), Super (guide). While a game has keyboard focus, these keys go to the game, except Super, which the compositor always sends to the shell as `guide` ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)).

## Button glyphs

Hint glyphs are [Kenney Input Prompts](assets.md) images (the ButtonGlyph component) for the active controller family. Until the shell knows the family ([open question 1](README.md#open-questions)), the generic set of Kenney Input Prompts is used. First boot names the confirm button by its glyph, never by a letter in text. One glyph stands for one button: L2 and R2 are two glyphs, never one combined label. Directional hints use the D-pad glyph from Kenney Input Prompts (horizontal or vertical variant), never arrow characters. A hint never names an action while nothing focused can perform it: a hint appears only when a focused target accepts that button.

## Focus

- Focus lives in the Rust state; QML only draws it. Exactly one element is focused on the primary output; secondary outputs show no focus.
- **Containers** (the recent row, the system row, a grid, a list, a dialog's buttons) remember their last focused child. Entering a container restores it; entering for the first time picks the child nearest to the element focus came from, along the axis of movement.
- **No wrap-around.** At an edge the focused element nudges by `boundaryNudge` in the direction pressed and back (`durationFast`), and the boundary sound plays. A held direction stops at the edge without repeating the nudge.
- **Grids** keep the column on up and down. Down from a column with no item in the last row goes to the last item.
- **Lists** in panels move one row at a time; the list scrolls by whole rows so the focused row keeps one row of context above and below it, and a panel header's opaque edge never cuts a row: the row above is fully inside the fade band or out of view.
- **Stable focus.** When the focused element disappears (a game removed, a tab emptied), focus goes to the next element, otherwise to the previous one, otherwise to the container's parent.
- **Modal layers** (panel, dialog) take focus on open and give it back, unchanged, on close. Only the top layer shows focus: a layer under a dialog draws its focused element in the unfocused style.
- **Destructive choices** default to the safe button (Cancel).

## Navigation repeat

A held direction moves once on press, again after 400 ms, then every 80 ms; after 1 s held, every 40 ms. These values are constants of the Rust shell, which owns repeat detection. The repeat stops on release or when another direction is pressed, which starts its own sequence. Tabs and jumps (L1, R1, L2, R2) repeat with the same curve. Scrolling during repeat follows a spring (`Tokens.scrollSpring`, `Tokens.scrollDamping`) so retargeting keeps velocity; moves are never queued beyond the current target.

## Back and HOME

HOME opens the [HOME menu](experience.md#the-home-menu) on every screen, over panels and dialogs included; the menu is the only thing HOME does. It never goes to a screen by itself: leaving a screen is B, or the menu's Home entry while a game is open. In the menu, HOME and B both close it.

| Where | B | HOME (short press) |
|---|---|---|
| Home, recent row | Boundary feedback | HOME menu |
| Home, system row | Focus back to the recent row | HOME menu |
| Library | Back to what opened it, focused: the Library tile, or the system row's Library button | HOME menu |
| Game options panel | Close the panel | HOME menu over the panel |
| Confirm dialog over home | Cancel | HOME menu over the dialog |
| Confirm dialog over the HOME menu | Back to the HOME menu | Resume the game, or close the menu when no game is in the foreground |
| Launching, before the spinner | Nothing | Remembered: the HOME menu opens when the game maps |
| Launching, spinner shown (hint: B Cancel) | Cancel the launch | Cancel the launch |
| Playing | Received by the game | HOME menu |
| HOME menu | Close (resume the game when one is playing) | Close (same) |
| Settings, content column | Navigation column | HOME menu |
| Settings, navigation column | Recent row | HOME menu |
| First boot | Previous step; nothing on the first | HOME menu |

During first boot and the installer, the power menu has no Sleep, and while the installer writes the menu has no Power entry ([lifecycle.md](lifecycle.md#first-boot), [lifecycle.md](lifecycle.md#installation)). The long press of HOME no longer exists: `guide` acts on release. The power key is described in [experience.md](experience.md#power-key).
