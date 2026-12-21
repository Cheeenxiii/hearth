# Interaction

## Actions

The shell receives semantic actions from the compositor ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml)); which physical button produces which action belongs to InputPlumber profiles ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)). Meaning in the shell:

| Action | Hint label | Meaning |
|---|---|---|
| `accept` | A | Activate the focused element |
| `back` | B | Go back one level ([Back](#back-and-home)) |
| `option` | ≡ | Options of the focused element (game options sheet) |
| `action` | Y | The screen's own action: sort and filter in the library |
| `context`, `select` | | Reserved; no effect |
| `up`, `down`, `left`, `right` | | Move focus; adjust a focused value with left and right |
| `l1`, `r1` | L, R | Previous, next tab |
| `l2`, `r2` | L2, R2 | Previous, next letter or page in the library |
| `guide` | ⌂ | HOME: short press (released before 600 ms) or long press ([experience](experience.md#states-and-transitions)) |
| `quick` | ··· | Quick settings, outside games (see [experience](experience.md#quick-settings)) |

A press acts on press, except `guide`, which acts on release (short) or after 600 ms held (long). Keyboard keys from keyboards InputPlumber does not manage map to the same actions: arrows, Enter (accept), Escape (back), Super (guide). While a game has keyboard focus, these keys go to the game, so Super opens the overlay only if the compositor forwards it ([open question 6](README.md#open-questions)).

## Button glyphs

Hint glyphs show the label of the button that produces the action on the active controller. Until the shell knows the controller family ([open question 1](README.md#open-questions)), face-button actions use a position glyph: four dots in a diamond with the button's position filled, which is right on every controller. ≡, L, R, L2, R2 and ⌂ are the same on all of them. First boot names the confirm button by its glyph, never by a letter in text.

## Focus

- Focus lives in the Rust state; QML only draws it. Exactly one element is focused on the primary output; secondary outputs show no focus.
- **Containers** (the recent row, the system row, a grid, a list, a dialog's buttons) remember their last focused child. Entering a container restores it; entering for the first time picks the child nearest to the element focus came from, along the axis of movement.
- **No wrap-around.** At an edge the focused element nudges by `boundaryNudge` in the direction pressed and back (`durationFast`), and the boundary sound plays. A held direction stops at the edge without repeating the nudge.
- **Grids** keep the column on up and down. Down from a column with no item in the last row goes to the last item.
- **Lists** in panels move one row at a time; the list scrolls so the focused row keeps one row of context above and below it.
- **Stable focus.** When the focused element disappears (a game removed, a tab emptied), focus goes to the next element, otherwise to the previous one, otherwise to the container's parent.
- **Modal layers** (sheet, dialog, overlay, quick settings) take focus on open and give it back, unchanged, on close.
- **Destructive choices** default to the safe button (Cancel).

## Navigation repeat

A held direction moves once on press, again after 400 ms, then every 80 ms; after 1 s held, every 40 ms. These values and the 600 ms HOME long press are constants of the Rust shell, which owns repeat and long-press detection. The repeat stops on release or when another direction is pressed, which starts its own sequence. Tabs and jumps (L1, R1, L2, R2) repeat with the same curve. Scrolling during repeat follows a spring (`Tokens.scrollSpring`, `Tokens.scrollDamping`) so retargeting keeps velocity; moves are never queued beyond the current target.

## Back and HOME

| Where | B | HOME (short) |
|---|---|---|
| Home, recent row | Boundary feedback | First tile focused, row scrolled to start |
| Home, system row | Focus back to the recent row | as above |
| Library | Recent row, Library tile focused | Recent row, first tile |
| Game options sheet | Close the sheet | Close, then recent row, first tile |
| Confirm dialog over home | Cancel | Cancel, then recent row, first tile |
| Confirm dialog over the overlay | Back to the overlay | Resume the game |
| Launching, first 1.5 s | Nothing | Held: the overlay opens when the game maps |
| Launching, spinner shown | Cancel the launch | Cancel the launch |
| Playing | Received by the game | Overlay |
| Overlay | Resume | Resume |
| Quick settings | Close | Close |
| Settings, content column | Navigation column | Recent row |
| Settings, navigation column | Recent row | Recent row |
| First boot | Previous step; nothing on the first | Quick settings |

HOME held 600 ms opens quick settings from every row above except Launching. In the overlay, `quick` also replaces the overlay with quick settings, and closing them returns to the overlay. The long press relies on InputPlumber delivering the `guide` release while a game has focus, which is unverified. The power key is described in [experience.md](experience.md#power-key).
