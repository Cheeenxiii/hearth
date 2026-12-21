# Navigation

The model that decides where a button goes, where focus lands and how the player gets back. It is normative: every screen, panel and dialog of the design follows it, and a document that disagrees with it is corrected, not the model. [interaction.md](interaction.md) defines the actions the shell receives; this document defines what they do. The model is also written as a graph in [navigation.toml](navigation.toml), which the shell's tests walk ([Navigation graph](#navigation-graph)).

The bar is the system software of a PlayStation 5 or a Nintendo Switch: everything works with a controller, a button means one thing, and the player is never lost.

## Principles

Each rule below answers a defect of an earlier Hearth prototype, named N1 to N12.

1. **One button, one meaning (N1, N9).** A button that means different things on different screens cannot be learned: the prototype gave one button five meanings and let Back power the console off. Every button has one meaning everywhere, and the shoulders are local to a screen.
2. **Hints tell the truth (N2).** A hint that names an action nothing accepts, or a missing hint for an action that matters, teaches the player to distrust the bar. Hints are derived from what the focused element accepts, never written per screen.
3. **No dead end, no trap (N3).** A focusable element that does nothing, or a screen with no way out, stops the player. Every focusable element acts, and every screen has a way back or a documented reason not to.
4. **Back goes where the player came from (N4).** A declared target sends the player somewhere they have not been. Back pops the real previous place.
5. **Focus is restored, and stays in step with the scroll (N5, N6).** Coming back to a place and finding focus elsewhere forces the player to find their position again. Focus is stored by stable id, and the viewport follows focus.
6. **Edges behave the same everywhere (N7).** Wrapping in some lists and stopping in others makes the player guess. Nothing wraps.
7. **A layer owns the input (N8).** A dialog that lets a button through to the screen under it, two focus rings, or a direction still held across a change of layer cause actions the player did not choose. A layer takes every input while open.
8. **Each action lives where it belongs (N10).** Per-game actions forced onto one surface, and a close without confirmation, lose progress silently. Game actions are in the game options panel; closing a game asks first.
9. **Press, not release (N11).** Acting on release or repeating a confirm makes a double action. Input acts on press and only directions and jumps repeat, with the one exception of HOME.
10. **The spec is the build (N12).** A model that drifts from the code is worse than none. The model is a graph that the tests walk.

Focus memory is not a general rule: each type of screen follows what the Switch and the PS5 do ([Focus on entry](#focus-on-entry)).

## Button grammar

One grammar, on every screen, in every state where the shell has input.

| Button | Action | Does | Never |
|---|---|---|---|
| A | `accept` | Activates the focused element | Anything else |
| B | `back` | Goes back exactly one level: closes the top layer, returns to the screen that opened this one, or returns to the previous step of a flow. During play the game receives it | Confirms, destroys, powers off or opens anything. On Home's recent row it does nothing, with boundary feedback |
| HOME, `quick` | `guide`, `quick` | Opens the HOME menu; in the HOME menu it closes it | Anything else |
| ≡ | `option` | Opens the game options panel of the focused game, and closes it while it is open | Does anything where focus is not on a game, and shows no hint there |
| Y | `action` | The screen's single action (the library: sort and filter), which closes the panel it opened | Does anything on a screen without one, and shows no hint there |
| L1, R1 | `l1`, `r1` | Previous, next tab of the current screen; they stop at the first and last tab | Change screen |
| L2, R2 | `l2`, `r2` | Page or letter jump in a long grid or list; page on a text page | Anything else |
| D-pad, stick | `up`, `down`, `left`, `right` | Move focus. On a focused value row, left and right change the value | |

- **Timing.** Input acts on press. `guide` acts on release. Only directions and jumps repeat ([Navigation repeat](interaction.md#navigation-repeat)).
- **Hints.** At most three, in priority order with the primary action rightmost, derived from the actions the focused element and the screen accept ([Button glyphs](interaction.md#button-glyphs)). A on a menu or list row reads "Choose"; A on a button reads the button's label ("Update", "Go to home", "Erase"), or "Open" when the label is not a verb. When A and B would read the same (Cancel focused), the bar shows it once, on B. A panel's opener button (≡, Y) closes the panel without a hint of its own, because B's "Close" says it. HOME has a hint on one screen only: the controller test, where B may be the button under test, shows "HOME Menu". A hint without an action, or an action that matters without a hint, is a defect ([review-checklist.md](review-checklist.md)). Where a screen draws an action in its own control (the library's tab bar shows the glyph of Y and L1, R1), the bar does not repeat it.
- **Keyboard.** Keys map to the same actions ([Actions](interaction.md#actions)); nothing in the model depends on a keyboard.

## Navigation stack

- **Root.** Home is the root of the stack. Opening a screen pushes it. Opening a layer (a panel, a dialog, the HOME menu, the power menu, the no-controller layer) pushes it above the screen. B pops the top entry, so the previous place is the real one on the stack and never a declared target.
- **Entries store focus.** Each entry stores its focused element by stable id (a game id, a setting key, a section), not by index. Popping restores it. When that element no longer exists, stable focus applies: focus goes to the next element, otherwise to the previous one, otherwise to the container's parent.
- **Clearing.** HOME menu > Home clears the stack to Home. A game that maps does too (Playing), so that Home shows it first when the player returns ([Start a game](experience.md#start-a-game)); until then a launch stays on the screen where its tile is.
- **Fresh entry.** Leaving a screen by B discards its saved focus: the next entry to it is a fresh entry ([Focus on entry](#focus-on-entry)). A pop back to a screen that is still on the stack is a return.
- **Flows.** The steps and states of a flow (first boot, import, update, installer) replace one another on the stack: one entry per flow, so a pop never re-enters a finished state. B returns to the previous step where the flow has one (`previous-step`: first boot, installer). A state that cannot return to the one before it (an import that is reading or copying, an update that is applying) leaves the flow to the screen that opened it (`flow-opener`). A first-boot step that is the first one shown has nothing to return to ([Exceptions to B](#exceptions-to-b)).

## Focus on entry

Focus lives in the Rust state; QML only draws it. Exactly one element is focused on the primary output; secondary outputs show no focus.

A **fresh entry** is the first time a screen shows after it was opened from another place, or after it was left by B. A **return** is a pop back to a screen that is still on the stack.

| Screen type | Fresh entry | Return (pop back to it) | Source |
|---|---|---|---|
| Home | Recent row, first tile: the suspended game when one exists, otherwise the most recent. This holds on boot, after first boot, after closing a game, when a game maps, and after "Home" in the HOME menu (where the first tile is the suspended game). A wake restores the place that was there ([Sleep and wake](lifecycle.md#sleep-and-wake)) | The element that opened the screen that was popped: Library tile or button, Settings button, Import button | Switch and PS5 put the launched or suspended game first: unconfirmed: to verify on hardware. Return to the opener: unconfirmed: to verify on hardware |
| Library | Tab "All", first tile in the current sort | The tile that opened the panel or the details. After a sort or filter change, the same game if it is still shown, otherwise the first tile | The Switch's All Software opens on its first item: unconfirmed: to verify on hardware |
| Settings | First section (Display) in the navigation column | The row that opened the page | Return to the parent row: unconfirmed: to verify on hardware |
| Settings content column | First row of the section, when entering from the navigation column; the row last focused, when coming back to the same section within this visit | — | — |
| A page opened from a row, at any depth | First row | — | — |
| A single-choice page (language, time zone, any choice list) | The current value | — | — |
| HOME menu | Fixed every time: Resume when a game is open, otherwise Volume | The entry that opened the layer over it | PS5 control center and Switch quick settings open fixed: unconfirmed: to verify on hardware |
| Game options, sort and filter (temporary panels) | Fixed: the first entry | — | PS5 options menu opens on its first item: unconfirmed: to verify on hardware |
| Confirmation dialog | The safe choice (Cancel, Keep) when the action loses something; otherwise the action the player asked for | — | General practice; the consoles do not document it: unconfirmed: to verify on hardware |
| Power menu | First entry: Sleep, or Restart where Sleep is absent | — | The Switch lists Sleep, Restart, Turn off in that order (Nintendo Support) |
| Step flows (first boot, import, update, installer) | The step's current value or its primary action, as each step states | The previous step restores its value | — |
| No-controller layer | Nothing is focusable; it closes by itself | — | — |
| Notices, level indicator | Never take focus | — | Switch and PS5 banners take no input (public descriptions) |

The console documentation says little about focus on entry. Every row marked "unconfirmed: to verify on hardware" is a common description of the Switch or the PS5, not a published rule, and is checked on the real consoles before it is relied on.

## Within a screen

- **Containers.** The recent row and the system row, the navigation column and the content column, a grid, a list and a dialog's buttons are containers. A container remembers its last focused child only while its screen is on the stack. Moving between containers restores that child; the first time, focus goes to the child nearest to the element it came from, along the axis of movement.
- **No wrap.** Nothing wraps: lists, grids, rows and tabs stop at their edges. At an edge the focused element nudges by `boundaryNudge` in the direction pressed and back (`durationFast`), and the boundary sound plays. A held direction stops at the edge without repeating the nudge.
- **Grids** keep the column on up and down. Down from a column that has no item in the last row goes to the last item.
- **Lists** move one row at a time. The list scrolls by whole rows so the focused row keeps one row of context above and below it, and a panel header's opaque edge never cuts a row: the row above is fully inside the fade band or out of view. The viewport follows focus, and focus never moves off screen.
- **Leaving a secondary container.** B in a secondary container moves focus to its primary container before B leaves the screen: from the Home system row to the recent row, from the Settings content column to the navigation column. Left does the same in the Settings content column of a section, except on a row whose value left adjusts. On a Settings page opened from a row (depth 2 or more) left does nothing, with boundary feedback: only B goes up.
- **Editing.** While a value is being edited (the date and time fields), B restores the previous value and ends editing; A keeps the new one.

## Layers

- **A layer owns all input** while it is open: every button, not only A and B. Nothing reaches the screen under it. Held directions are cleared when a layer opens or closes.
- **Only the top layer shows focus.** A layer under a dialog draws its focused element in the unfocused style.
- **Closing returns focus.** Closing a layer returns focus, unchanged, to the element that opened it.
- **Layers without focus.** Notices and the level indicator never take focus, never dim the screen and never pause a game ([feedback.md](feedback.md#what-never-interrupts)).
- **HOME menu over a layer.** HOME opens the HOME menu above any panel or dialog, and closing the menu returns to them. The one exception is a dialog over the HOME menu itself, where HOME closes both and resumes the game when it was in the foreground, or returns to the screen under the menu otherwise (`close-all`).

## Ways back and exceptions

Every screen and every layer has a B way back, and HOME opens the HOME menu. The ordinary cases, where B and HOME do what the grammar says, are the pages and panels of [navigation.toml](navigation.toml). The table lists the places where the effect is worth stating; the exceptions follow.

| Where | B | HOME |
|---|---|---|
| Home, system row | Focus back to the recent row | HOME menu |
| Library | Home, with the Library tile or button that opened it focused | HOME menu |
| Settings, content column | Navigation column | HOME menu |
| Settings, navigation column | Home, with the Settings button focused | HOME menu |
| Game options panel | Close the panel | HOME menu over the panel |
| Confirm dialog over home | Cancel | HOME menu over the dialog |
| Dialog over the HOME menu (close game, power menu, controller lost, critical battery) | Back to the HOME menu (critical battery: its non-power choice) | Close the dialog and the menu together, resuming the game when it is in the foreground |
| Launching, spinner shown (hint: B Cancel) | Cancel the launch; the screen that launched it returns, the tile focused | HOME menu over that screen; the launch continues |
| HOME menu | Close it (resume the game when one is playing) | Close it (same) |
| First boot, installer | Previous step; nothing on the first step shown | HOME menu |
| Import, every state | The screen that opened Import (Home, after first boot); a copy continues | HOME menu |
| Update, applying | The screen that opened the update; the job continues | HOME menu |

HOME never goes to a screen by itself: leaving a screen is B, or the HOME menu's Home entry, which shows on every screen but Home's recent row. During first boot and the installer the power menu has no Sleep, and while the installer writes the menu has no Power entry ([lifecycle.md](lifecycle.md#first-boot), [lifecycle.md](lifecycle.md#installation)). The power key is described in [experience.md](experience.md#power-key).

### Exceptions to B

B does nothing in these places, and no hint shows for it. Each is listed here once.

| Where | Reason |
|---|---|
| Home, recent row | The root of the stack: there is nothing to go back to. Boundary feedback plays |
| First boot, the first step shown; installer, language step | The root of their flow: no previous step exists. The first boot's first step shown is Language, or Controller when a USB install already chose the language |
| Launching, before the spinner | A stray press must not cancel a quick launch, which takes under a second. After the spinner shows, B cancels |
| Playing | The game receives B |
| Boot, shutdown | No shell is on screen; presses are not queued |
| Installer, installing | Writing is never interrupted by a press |
| Installer, done | The installation is complete and the only forward action is Power off, which B must never trigger |
| Failure screen, no session | The recovery client has no previous place. Its confirmation dialog is closed with B |
| No-controller layer | It closes by itself when a controller or a keyboard connects |
| Notices, level indicator, secondary outputs, idle and sleep | They take no input, or any input wakes the screen and is swallowed |

### Exceptions to HOME

HOME opens the HOME menu everywhere except in these places. Each is listed here once.

| Where | Reason |
|---|---|
| Boot, shutdown, failure screen, no session | No shell is on screen to draw a menu |
| Launching, before the spinner | HOME is remembered and the menu opens when the game maps, so a quick launch is never disturbed |
| Idle and sleep | Any input wakes the screen and is swallowed |
| Notices, level indicator, secondary outputs, no-controller layer | They take no input, or no input device exists to press HOME |

## Navigation graph

[navigation.toml](navigation.toml) is the machine-readable form of this model: every screen, step of a flow and layer of [inventory.md](inventory.md) is a node, with its entry focus rules, its way back, its HOME rule and its actions. The shell's tests walk the graph. When the table of [States and transitions](experience.md#states-and-transitions) and the graph differ, the difference is a defect.

### Schema

A file has one `[meta]` table and any number of `[[node]]` tables, each with any number of `[[node.action]]` tables.

`[meta]`

| Key | Content |
|---|---|
| `root` | Id of the root node (Home) |
| `start` | Id of the node the system starts in (Boot) |
| `back_exceptions` | Ids of the nodes whose B does nothing; the table above, one id each |
| `home_exceptions` | Ids of the nodes where HOME does not open the HOME menu |

`[[node]]`

| Key | Content |
|---|---|
| `id` | The state name of [experience.md](experience.md#states-and-transitions) (`Home Recent`, `Confirm (close)`), or a new name in the same style: `Flow: step` for the steps of a flow |
| `kind` | `screen`, `layer` (panel, dialog, overlay, notice) or `step` (a step of a flow) |
| `template` | `T1` to `T7` ([templates.md](templates.md)), or `boot`, `recovery`, `plymouth`, `black`, `layer` for what no template covers |
| `phase` | `shell` (default), `first-boot`, `installer`, `boot` or `failure`: the part of the system the node belongs to |
| `trigger` | `action` (default: opened by an action of another node) or `event` (opened by a system event named in `event`) |
| `entry.fresh`, `entry.return` | Focus rules, see below |
| `back` | The target of B: a node id, `pop` (the opener on the stack), `previous-step` (the step before this one in its flow), `flow-opener` (the screen that opened the flow: the state cannot return to the one before it) or `none` |
| `back_reason` | Required when `back` is `none` |
| `back_exception_if`, `back_exception_reason` | A conditional exception: B does nothing when the condition holds (`first shown step`: the first step the player sees in the flow), and the reason. The node keeps a `back` and is not in `back_exceptions` |
| `back_hint` | Label of the B hint; `Back` when absent |
| `back_inner` | Where B moves focus inside the screen before it leaves, when it does |
| `home` | `menu` (opens the HOME menu over this node), `close` (the HOME menu itself: closes it, resuming the game when it is in the foreground), `close-all` (a dialog over the HOME menu: closes the dialog and the menu together, resuming the game when it is in the foreground) or `none` |
| `home_else` | `menu`, on a `close-all` node that is also opened without the HOME menu under it (the power menu opened by the power key, the close dialog from the game options panel, critical battery on home): there HOME opens the HOME menu |
| `home_reason` | Required when `home` is `none` |
| `home_hint` | Label of a HOME hint; absent on every node but the controller test |
| `flow`, `step` | The flow a step belongs to and its position in it, from 1 |
| `spec` | The document and section that specify the node |

`[[node.action]]`

| Key | Content |
|---|---|
| `button` | `A`, `Y`, `option`, `L1`, `R1`, `L2`, `R2`, `left-right`, `up-down` or `event:<name>` for a transition the system causes. B and HOME are the node's `back` and `home` |
| `on` | The focused element the action needs, as `kind:name` (`game`, `row:Library`, `button:Cancel`); absent when any focus accepts it |
| `target` | The node the action leads to: an id, `pop`, or `menu-underlay-or-home` (a layer that ends a game: Home's recent row when the layer is over the HOME menu and the game is in the foreground, otherwise the screen under the layer, or under the HOME menu that holds it) |
| `clears_stack` | `true` when the action clears the stack to Home before it opens its target (HOME menu > Home, Go to library, Go to home, Import games after first boot, a game that maps), so Home, not the node it leaves, is the opener of the target |
| `effect` | What the action does when it leads nowhere, or in addition to the target. At least one of `target` and `effect` is present |
| `hint` | The label shown for the action, or an empty string when the action has no hint. L2 and R2 may share a label ("Page") and count once |
| `hint_in` | `header` when the screen draws the hint in its own control instead of the hint bar |

Focus rules, the values of `entry.fresh` and `entry.return`:

| Value | Meaning |
|---|---|
| `first` | The first focusable element, or the first tile of the container the screen starts in |
| `fixed:<element>` | Always that element, whatever the history |
| `opener` | The element that opened the node, or that was focused when the node was left for a deeper one |
| `same-game` | The game that was focused, if it is still shown; otherwise `first` after a sort or filter change, otherwise stable focus |
| `current-value` | The row or option that holds the current value |
| `safe-choice` | The button that loses nothing |
| `primary-action` | The step's primary button |
| `none` | Nothing is focusable |
| `n/a` | The node cannot be returned to (no deeper node, or it is a layer) |

### Invariants

The tests check these on the file and on the shell, which exposes its state through the same node ids.

1. **Reachability.** Every node of the `shell` phase is reachable from the root by actions, with a layer reached through the action that opens it; the HOME menu is reached by HOME from every node whose `home` is `menu` (or whose `home_else` is), and a node with `trigger = "event"` names its event and is reached by it. Every other node is reachable from `start`.
2. **Targets exist.** Every `target` and every `back` that is a node id names a node.
3. **Back.** Every node has a `back`. `back = "none"` carries a `back_reason` and is listed in `back_exceptions`, and every node listed there has `back = "none"`. A conditional exception (`back_exception_if`) has a reason and a B way back. A node with a B way back has a B hint (`back_hint`, or `Back`). `flow-opener` is used only inside a flow.
4. **Back chain.** Following `back` from a node, with `pop` resolved to each node that can open it (the nodes with an action targeting it, other than event actions; Home for a `clears_stack` action; for a state reached only by events, the openers of its flow; for a layer opened by an event, any screen) and `flow-opener` resolved to the openers of the flow, ends in the root or in a node of `back_exceptions`; it never loops. A node of another phase ends in a node of `back_exceptions`.
5. **Return to Home.** Every node of the `shell` phase with `home = "menu"` either reaches Home by B, or its chain ends in a node of `back_exceptions` whose `home` is `menu`, so that HOME menu > Home leaves it. A node of the `shell` phase whose `home` is `none` has an event that leaves it. The HOME menu node has the Home action, which clears the stack.
6. **HOME.** Every node has `home = "menu"`, `close` (the HOME menu only) or `close-all`, or `home = "none"` with a `home_reason` and an entry in `home_exceptions`, and every entry there is `none`. `home_else` appears only on `close-all` nodes and is `menu`.
7. **Actions.** Every action has `button`, a `hint` key and at least one of `target` and `effect`. No action has the button `B`: B is the node's `back`. `A`, `Y` and `option` actions have a non-empty `hint`, except the opener button of a panel closing it (`Y` or `option` with `target = "pop"` on a layer), which B's hint covers; a hint exists only on an action.
8. **Hints.** For each focused element, the distinct labels of the actions that accept it, plus the B hint and the `home_hint`, number at most three, not counting those drawn with `hint_in`.
9. **Entry rules.** Every node has `entry.fresh` and `entry.return` with values from the table above (`fixed:<element>` for any element).
10. **Flows.** The numbered steps of a flow (those with a `step`) are numbered from 1 without a gap, and `previous-step` resolves to the step before. States of a flow that are not in its sequence (the error states of the import, the update states) have no `step`.
