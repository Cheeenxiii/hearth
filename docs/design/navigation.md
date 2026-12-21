# Navigation

The model that decides where a button goes, where focus lands and how the player gets back. It is normative: every screen, panel and dialog of the design follows it, and a document that disagrees with it is corrected, not the model. [interaction.md](interaction.md) defines the actions the shell receives; this document defines what they do. The model is also written as a graph in [navigation.toml](navigation.toml), which the shell's tests walk ([Navigation graph](#navigation-graph)).

The bar is the system software of a PlayStation 5 or a Nintendo Switch: everything works with a controller, a button means one thing, and the player is never lost.

## Principles

Each rule below answers a defect of an earlier Hearth prototype, named N1 to N12.

1. **One button, one meaning (N1, N9).** A button that means different things on different screens cannot be learned: the prototype gave one button five meanings and let Back power the console off. Every button has one meaning everywhere, and the shoulders are local to a screen.
2. **Hints tell the truth (N2).** A hint that names an action nothing accepts, or a missing hint for an action that matters, teaches the player to distrust the bar. Hints are derived from what the focused element accepts, never written per screen.
3. **No dead end, no trap (N3).** A focusable element that does nothing, or a screen with no way out, stops the player. Every focusable element acts, and every screen has a way back or a documented reason not to.
4. **Back goes where the player came from (N4).** A declared target sends the player somewhere they have not been. Back pops the real previous place; the graph has no node id as a target of B.
5. **Focus is restored, and stays in step with the scroll (N5, N6).** Coming back to a place and finding focus elsewhere forces the player to find their position again. Focus is stored by stable id, and the viewport follows focus.
6. **Edges behave the same everywhere (N7).** Wrapping in some lists and stopping in others makes the player guess. Nothing wraps.
7. **A layer owns the input (N8).** A dialog that lets a button through to the screen under it, two focus rings, or a direction still held across a change of layer cause actions the player did not choose. A layer takes every input while open.
8. **Each action lives where it belongs (N10).** Per-game actions forced onto one surface, and a close without confirmation, lose progress silently. Game actions are in the game options panel; closing a game asks first.
9. **Press, not release (N11).** Acting on release or repeating a confirm makes a double action. HOME acts on release; every other button acts on press. Only directions and jumps repeat.
10. **The spec is the build (N12).** A model that drifts from the code is worse than none. The model is a graph that the tests walk.

Focus memory is not a general rule: each type of screen follows what the Switch and the PS5 do ([Focus on entry](#focus-on-entry)).

## Button grammar

One grammar, on every screen, in every state where the shell has input.

| Button | Action | Does | Never |
|---|---|---|---|
| A | `accept` | Activates the focused element | Anything else |
| B | `back` | Goes back exactly one level: closes the top layer, returns to the screen that opened this one, or returns to the previous step of a flow. During play the game receives it | Confirms, destroys, powers off or opens anything. Where it does nothing: [Exceptions to B](#exceptions-to-b) |
| HOME, `quick` | `guide`, `quick` | Opens the HOME menu; in the HOME menu it closes it. Where it does otherwise: [Exceptions to HOME](#exceptions-to-home) | Anything else |
| ≡ | `option` | Opens the game options panel of the focused game, and closes it while it is open | Does anything where focus is not on a game, and shows no hint there |
| Y | `action` | The screen's single action (the library: sort and filter), which closes the panel it opened | Does anything on a screen without one, and shows no hint there |
| L1, R1 | `l1`, `r1` | Previous, next tab of the current screen; they stop at the first and last tab | Change screen |
| L2, R2 | `l2`, `r2` | Jump: by letter in a long grid or list sorted by name (by page in the library under another sort); by page on a text page | Anything else |
| D-pad, stick | `up`, `down`, `left`, `right` | Move focus. On a focused value row, left and right change the value | |

- **Timing.** HOME (`guide`) acts on release; every other button acts on press. Only directions and jumps repeat ([Navigation repeat](interaction.md#navigation-repeat)).
- **Hints.** At most three, in priority order with the primary action rightmost, derived from the actions the focused element and the screen accept ([Button glyphs](interaction.md#button-glyphs)). A on a menu or list row reads "Choose"; A on a button reads the button's full label ("Update", "Go to home", "Stop importing", "Import 12 games"), or "Open" when the label is not a verb. When A and B would read the same (Cancel focused), the bar shows it once, on B. A panel's opener button (≡, Y) closes the panel without a hint of its own, because B's "Close" says it. HOME has a hint on one screen only: the controller test, where B may be the button under test, shows "HOME Menu". A hint without an action, or an action that matters without a hint, is a defect ([review-checklist.md](review-checklist.md)). Where a screen draws an action in its own control (the library's tab bar shows the glyph of Y and L1, R1), the bar does not repeat it.
- **Hints by role.** A on a toggle row reads its effect ("Turn on", "Turn off", "Include", "Exclude"); A on an editable value field reads "Edit". While a field is edited, up and down read "Adjust", A "Keep" and B "Cancel". The checker enforces these labels by the role of the focused element ([Schema](#schema)).
- **Keyboard.** Keys map to the same actions ([Actions](interaction.md#actions)); nothing in the model depends on a keyboard.

## Navigation stack

- **Root.** Home is the root of the stack. Opening a screen pushes it. Opening a layer (a panel, a dialog, the HOME menu, the power menu, the no-controller layer) pushes it above the screen. B pops the top entry, so the previous place is the real one on the stack and never a declared target.
- **Entries store focus.** Each entry stores its focused element by stable id (a game id, a setting key, a section), not by index. Popping restores it. When that element no longer exists, stable focus applies: focus goes to the next element, otherwise to the previous one, otherwise to the container's parent.
- **Clearing.** HOME menu > Home clears the stack to Home. A game that maps does too (Playing), so that Home shows it first when the player returns ([Start a game](experience.md#start-a-game)); until then a launch stays on the screen where its tile is.
- **Closing layers.** An action that leaves the layers for the screen under them closes them first (`closes_layers`): Resume and Play in the game options panel and "Close and play" in the switch dialog (the spinner then shows on the tile underneath, and a cancel or a failed start returns to that screen with the tile focused); Sleep in the power menu and in the critical battery dialog, and the end of that dialog's countdown (waking restores the screen under them, or, over a paused game, the HOME menu with Resume focused); "Continue without it" and "Keep playing" over a game.
- **Closing several levels.** An action that ends what several levels were opened for pops until a named node is on top (`pop-to`), and that node takes focus by its return rule: a city in the time zone list (Settings, the Time zone row focused), Remove in the remove dialog (the grid, row or list under the game options panel, by stable focus), Forget (the page under the device page), and the controller test when its controller disconnects (Settings, Controllers section).
- **Fresh entry.** Leaving a screen by B discards its saved focus: the next entry to it is a fresh entry ([Focus on entry](#focus-on-entry)). A pop back to a screen that is still on the stack is a return.
- **Flows.** The states of a flow (first boot, import, update, installer; `kind = "step"`) replace one another on the stack: one entry per flow, so a pop never re-enters a finished state. In first boot and the installer, B returns to the flow state that led to this one (`previous-step`), past the states that were in progress (installing): the installer's No drive returns to Language, Failed to Choose, the first boot's Time zone to Date and time. Every import and update state leaves the flow to the screen that opened it (`flow-opener`); no state of the shell uses `previous-step`.

## Focus on entry

Focus lives in the Rust state; QML only draws it. At most one element is focused, on the primary output; screens with nothing focusable name their only actions in the hint bar. Secondary outputs show no focus.

A **fresh entry** is the first time a screen shows after it was opened from another place, or after it was left by B. A **return** is a pop back to a screen that is still on the stack.

| Screen type | Fresh entry | Return (pop back to it) | Source |
|---|---|---|---|
| Home | Recent row, first tile: the suspended game when one exists, otherwise the most recent. This holds on boot, after first boot, after closing a game, when a game maps, and after "Home" in the HOME menu (where the first tile is the suspended game). A wake restores the place that was there ([Sleep and wake](lifecycle.md#sleep-and-wake)) | The element that opened the screen that was popped: Library tile or button, Settings button, Import button | Switch and PS5 put the launched or suspended game first: unconfirmed: to verify on hardware. Return to the opener: unconfirmed: to verify on hardware |
| Library | Tab "All", first tile in the current sort. A tab change (L1, R1) focuses the first tile of the new tab | The tile that opened the panel or the details. After a sort or filter change, the same game if it is still shown, otherwise the first tile | The Switch's All Software opens on its first item: unconfirmed: to verify on hardware |
| Settings | First section (Display) in the navigation column | The row that opened the page; after a pairing, the new device's row | Return to the parent row: unconfirmed: to verify on hardware |
| Settings content column | First row of the section, when entering from the navigation column; the row last focused, when coming back to the same section within this visit | — | — |
| A page opened from a row, at any depth | First row | The row that opened the deeper page | — |
| A single-choice page (language, screen arrangement, time zone regions and cities, any choice list) | The current value | The current value; the region list: the region that opened the cities | — |
| HOME menu | Fixed every time: Resume when a game is open, otherwise Volume | The entry that opened the layer over it | PS5 control center and Switch quick settings open fixed: unconfirmed: to verify on hardware |
| Game options, sort and filter (temporary panels) | Fixed: the first entry | Game options: the entry that opened the layer over it | PS5 options menu opens on its first item: unconfirmed: to verify on hardware |
| Confirmation dialog | The safe choice (Cancel, Keep) when the action loses something; otherwise the action the player asked for | The element that had focus | General practice; the consoles do not document it: unconfirmed: to verify on hardware |
| Power menu | First entry: Sleep, or Restart where Sleep is absent | — | The Switch lists Sleep, Restart, Turn off in that order: unconfirmed: to verify on hardware |
| Step flows (first boot, import, update, installer) | The step's current value or its primary action, as each step states | A single-choice step: its current value. A step left by a button or a row: that element (the first boot's Date and time: the Time zone row, or Next) | — |
| No-controller layer | Nothing is focusable; it closes by itself | — | — |
| Notices, level indicator | Never take focus | — | Switch and PS5 banners take no input: unconfirmed: to verify on hardware |

The console documentation says little about focus on entry. Every row marked "unconfirmed: to verify on hardware" is a common description of the Switch or the PS5, not a published rule, and is checked on the real consoles before it is relied on.

## Within a screen

- **Containers.** The recent row and the system row, the navigation column and the content column, a grid, a list and a dialog's buttons are containers. A container remembers its last focused child only while its screen is on the stack. Moving between containers restores that child; the first time, focus goes to the child nearest to the element it came from, along the axis of movement.
- **No wrap.** Nothing wraps: lists, grids, rows and tabs stop at their edges. At an edge the focused element nudges by `boundaryNudge` in the direction pressed and back (`durationFast`), and the boundary sound plays. A held direction stops at the edge without repeating the nudge.
- **Grids** keep the column on up and down. Down from a column that has no item in the last row goes to the last item.
- **Lists** move one row at a time. The list scrolls by whole rows so the focused row keeps one row of context above and below it, and a panel header's opaque edge never cuts a row: the row above is fully inside the fade band or out of view. The viewport follows focus, and focus never moves off screen.
- **Leaving a secondary container.** B in a secondary container moves focus to its primary container before B leaves the screen: from the Home system row to the recent row, from the Settings content column to the navigation column. Left does the same in the Settings content column of a section, except on a row whose value left adjusts. On a Settings page opened from a row (depth 2 or more) left does nothing, with boundary feedback: only B goes up. In the Settings navigation column, A does what right does: it enters the content column.
- **Single-choice pages.** A applies the choice and closes the page; the row that opened it shows the new value. The first boot's list steps advance instead ([lifecycle.md](lifecycle.md#first-boot)).
- **Editing.** Editing a field (the date and time fields) is a state of its own: up and down change the field, left and right move between fields, A keeps the new value and B restores the previous one; both end editing.
- **Greyed buttons.** A button that cannot act yet (Update or Install on a low battery, Import while the selection does not fit) is drawn in `textDisabled` and stays focusable; A on it shows a notice that says why. The PS5 shows disabled items with their reason the same way: unconfirmed: to verify on hardware.

## Layers

- **A layer owns all input** while it is open: every button, not only A and B. Nothing reaches the screen under it. Held directions are cleared when a layer opens or closes.
- **Only the top layer shows focus.** A layer under a dialog draws its focused element in the unfocused style.
- **Closing returns focus.** Closing a layer returns focus, unchanged, to the element that opened it, or that had focus when a layer opened over it by HOME or an event (`stable-id`).
- **Layers without focus.** Notices and the level indicator never take focus, never dim the screen and never pause a game ([feedback.md](feedback.md#what-never-interrupts)).
- **HOME menu over a layer.** HOME opens the HOME menu above any panel or dialog, and closing the menu returns to them. A dialog that can open over the HOME menu itself is the exception ([Exceptions to HOME](#exceptions-to-home)).

## System events

A system event applies to every node of its phases under one rule; no screen lists it. The graph declares each once in a `[[global_event]]` table. Over Playing, an event that opens a layer first maps the HOME menu and pauses the game as HOME does, and opens over the menu; elsewhere it opens over the current screen or layer. Each overlay names the event that closes it.

- **Phases.** The system is in one phase at a time: boot, first boot, the installer, the shell, shutdown (Shutting down) or failure. A node names the phases in which it can appear; a node shared by several (the HOME menu, Import help, a notice) takes the current one. System events apply in the shell, first boot and the installer; none applies during boot, shutdown or failure.
- **Sleep** is unavailable in first boot and the installer, and wherever logind's `CanSuspend` does not answer `yes`: every Sleep entry is hidden and the sleep timer is off.
- **Writes in progress.** While the installer installs, an update is applied, or a factory reset or restart request is carried out, power is blocked: the power key shows the notice "Wait until <operation> finishes" and does nothing else, Sleep and Power off are hidden in every menu and dialog (the HOME menu has no Power entry), and the sleep timer does not fire. The critical battery dialog then has only "OK" ([feedback.md](feedback.md#critical-battery)).

| Event | Phases | Opens | Closes by |
|---|---|---|---|
| Power key, short press, sleep available | Shell | Asleep; the layers over the screen close first, and over a game the HOME menu opens before sleep, so waking shows it with Resume focused ([Sleep and wake](lifecycle.md#sleep-and-wake)) | Wake |
| Power key, short press, sleep unavailable | Shell, first boot, installer | Power menu, without Sleep | B, a choice |
| Power key, short press, a write in progress | Shell, installer | Notice "Wait until <operation> finishes" | Its duration |
| Idle timer (not during play) | Shell, first boot, installer | Idle ([Idle](lifecycle.md#idle)) | Any input |
| No controller | Shell, first boot, installer | No-controller state ([feedback.md](feedback.md#no-controller)) | A controller or a keyboard connects |
| Controller lost (during play only; elsewhere a notice) | Shell | Controller lost ([feedback.md](feedback.md#controller-lost-during-a-game)) | B, "Continue without it", the controller returning |
| Battery critical | Shell, first boot, installer | Battery critical ([feedback.md](feedback.md#critical-battery)) | B, a choice, the charger, the end of the countdown |
| Display disconnected (during play, a display the game uses) | Shell | HOME menu, the game paused ([feedback.md](feedback.md#displays)) | As the HOME menu |
| Drive removed | Shell | Notice; an import or update state that shows the drive also leaves the flow ([content.md](content.md#import), [lifecycle.md](lifecycle.md#update)) | Its duration |
| Update ready or stopped while its stage is not shown | Shell | Notice, and the status on Settings > System > System update ([lifecycle.md](lifecycle.md#update)) | Its duration |
| Any other event with a notice | Shell, first boot, installer | Notice ([feedback.md](feedback.md#notice-rules)) | Its duration |
| Volume or brightness key (not while the HOME menu is open) | Shell, first boot, installer | Level indicator ([feedback.md](feedback.md#level-indicator)) | 1.5 s after the last change |
| Secondary output connected | Shell | Companion, on that output ([multi-screen.md](multi-screen.md)) | The output disconnects |
| New display that could be primary (deferred during play) | Shell | New display ([feedback.md](feedback.md#new-display-dialog)) | B, a choice |

The long press of the power key is logind's and powers off from any state ([lifecycle.md](lifecycle.md#power-off-and-restart)).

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
| Dialog over the HOME menu (close game, power menu, controller lost, critical battery, new display) | Back to the HOME menu: one level | [Exceptions to HOME](#exceptions-to-home) |
| Launching, spinner shown (hint: B Cancel) | Cancel the launch; the screen that launched it returns, the tile focused | HOME menu over that screen; the launch continues. If the menu is open when the game maps, it stays open over Playing and gains the game's entries, focus unchanged |
| HOME menu | Close it (resume the game when one is playing) | Close it (same) |
| First boot, installer | The previous step ([Navigation stack](#navigation-stack)) | HOME menu with Volume, Brightness and Power only |
| Import | The screen that opened Import (Home, after first boot); a copy continues | HOME menu |
| Update, every state | The screen that opened the update; a job in progress continues | HOME menu |

HOME never goes to a screen by itself: leaving a screen is B, or the HOME menu's Home entry. That entry shows everywhere except over Home's recent row, during first boot and in the installer, where the menu holds only Volume, Brightness and Power; there its power menu has no Sleep ([lifecycle.md](lifecycle.md#first-boot), [lifecycle.md](lifecycle.md#installation)). While a write is in progress the menu has no Power entry ([System events](#system-events)).

### Exceptions to B

B does nothing in these places, and no hint shows for it. Each is listed here once, by its node in [navigation.toml](navigation.toml).

| Where | Reason |
|---|---|
| `Home Recent` | On the recent row, the root of the stack: there is nothing to go back to, and boundary feedback plays. On the system row, B moves focus to the recent row ([Within a screen](#within-a-screen)) |
| `First boot: Language`, `Installer: Language` | The root of their flow: no previous step exists |
| `First boot: Controller`, when it is the first step shown | A USB install already chose the language, so Language is skipped and no previous step exists (`back_exception_if`) |
| `Launching` (before the spinner) | A stray press must not cancel a quick launch, which takes under a second. After the spinner shows, B cancels |
| `Playing` | The game receives B |
| `Boot`, `Shutting down` | No shell is on screen; presses are not queued |
| `Installer: Installing` | Writing is never interrupted by a press |
| `Installer: Done` | The installation is complete and the only forward action is Power off, which B must never trigger |
| `Failure`, `No session` | The recovery client has no previous place (its confirmation dialog is closed with B); with no session, only the power key is read |
| `No-controller state` | It closes by itself when a controller or a keyboard connects |
| `Notice`, `Level indicator`, `Companion`, `Idle`, `Asleep` | They take no input, or any input wakes the screen and is swallowed |

### Exceptions to HOME

HOME opens the HOME menu everywhere except in these places. Each is listed here once, by its node in [navigation.toml](navigation.toml).

| Where | HOME |
|---|---|
| `Boot`, `Shutting down`, `Failure`, `Failure (confirm)`, `No session` | Nothing: no shell is on screen to draw a menu, or the recovery client has none |
| `Launching` (before the spinner) | Deferred (`home = "deferred"`): HOME acts once the game maps (the menu opens over Playing) or the launch ends (over the screen that launched it), so a quick launch is never disturbed |
| `Idle`, `Asleep` | Nothing: any input wakes the screen and is swallowed |
| `Notice`, `Level indicator`, `Companion`, `No-controller state` | Nothing: they take no input, or no input device exists to press HOME |
| `Confirm (close)`, `Power menu`, `Controller lost`, `Battery critical`, `New display` | Over the HOME menu: closes the dialog and the menu together (`close-all`); the game resumes when it is in the foreground, otherwise the screen under the menu returns. Opened without the HOME menu under it (the power key, the game options panel, critical battery outside play), HOME closes the dialog and opens the HOME menu in its place (`home_else`), so no dialog, and no second power menu, stays under the menu |

## Navigation graph

[navigation.toml](navigation.toml) is the machine-readable form of this model: every screen, step of a flow and layer of [inventory.md](inventory.md) is a node, with its entry focus rules, its way back, its HOME rule and its actions, and every system event is a global event. The shell's tests walk the graph. When the table of [States and transitions](experience.md#states-and-transitions) and the graph differ, the difference is a defect.

The file is generated by [tools/navigation/gen.py](../../tools/navigation/gen.py), which declares the graph; [tools/navigation/check.py](../../tools/navigation/check.py) checks it against this schema and the invariants below, and rejects any key or value that the schema does not document. CI runs both:

```sh
python3 tools/navigation/gen.py docs/design/navigation.toml
python3 tools/navigation/check.py docs/design/navigation.toml
```

### Schema

A file has one `[meta]` table, any number of `[[global_event]]` tables and any number of `[[node]]` tables, each with any number of `[[node.action]]` tables. Every key of the tables below is optional unless marked required.

`[meta]`, every key required:

| Key | Content |
|---|---|
| `version` | The schema version: `3` |
| `root` | Id of the root node (Home) |
| `start` | Id of the node the system starts in (Boot) |
| `home_menu` | Id of the HOME menu node |
| `playing` | Id of the node where a game is in the foreground (Playing) |
| `writes` | Ids of the nodes shown while a write is in progress (installing, applying an update) |
| `back_exceptions` | Ids of the nodes whose B does nothing ([Exceptions to B](#exceptions-to-b)) |
| `home_exceptions` | Ids of the nodes where HOME does nothing or acts later (`home` is `none` or `deferred`, [Exceptions to HOME](#exceptions-to-home)) |

`[[global_event]]`: a [system event](#system-events).

| Key | Content |
|---|---|
| `event` | Required. The event's name, lowercase words joined by hyphens (`power-key-short`); one event may have several tables, told apart by `phases` and `when` |
| `phases` | Required. The phases where it applies: `shell`, `first-boot`, `installer`. It applies to every node that can appear in one of them, where its `when` can hold, except nodes opened by an event (`trigger = "event"`) and its own target |
| `when` | A condition, see below; absent when the event always applies |
| `target` | Required. The node it opens |
| `over` | Required. `current` (over the current screen or layer) or `home-menu-if-playing` (over the HOME menu, mapped first and pausing the game, when the node is Playing; otherwise over the current screen or layer) |
| `effect` | What else it does |

`[[node]]`

| Key | Content |
|---|---|
| `id` | Required. The state name of [experience.md](experience.md#states-and-transitions) (`Home Recent`, `Confirm (close)`), or a new name in the same style: `Flow: step` for the states of a flow |
| `kind` | Required. `screen`, `layer` (panel, dialog, overlay, notice, a field being edited) or `step` (a state of a flow) |
| `template` | `T1` to `T7` ([templates.md](templates.md)), or `boot` (boot scene), `recovery` (the recovery client), `plymouth` (the last-resort sentence), `layer` (a layer of [templates.md](templates.md#layers)), `none` (a full-screen game, idle or sleep: no shell template). Absent when the node is drawn in the screen it belongs to (a launch, a field being edited) |
| `phase` | A phase or a list of phases in which the node can appear: `shell` (default), `first-boot`, `installer`, `boot`, `shutdown` or `failure` ([Phases](#system-events)). A node of several phases takes the current one |
| `trigger` | `action` (default: opened by an action of another node) or `event` (opened by a system event) |
| `event` | Present with `trigger = "event"`: the event that opens the node, a global event's name or a description |
| `entry.fresh`, `entry.return` | Required. Focus rules, see below |
| `back` | Required. The effect of B, never a node id: `pop`, `previous-step`, `flow-opener` or `none`, see below |
| `back_reason` | Required when `back` is `none` |
| `back_exception_if`, `back_exception_reason` | A conditional exception: B does nothing when the condition holds, and the reason. The one condition is `first shown step` (the first step the player sees in the flow). The node keeps a `back` and is not in `back_exceptions` |
| `back_hint` | Label of the B hint; `Back` when absent |
| `back_inner` | Where B moves focus inside the screen before it leaves, or what it does before it closes |
| `home` | Required. `menu` (opens the HOME menu over this node), `close` (the HOME menu itself: closes it, resuming the game when it is in the foreground), `close-all` (a dialog over the HOME menu: closes the dialog and the menu together, [Exceptions to HOME](#exceptions-to-home)), `deferred` (HOME acts once the node is left by its own events) or `none` |
| `home_else` | `menu`, on a `close-all` node that is also opened without the HOME menu under it: there HOME closes the dialog and opens the HOME menu in its place |
| `home_reason` | Required when `home` is `none` or `deferred` |
| `home_hint` | Label of a HOME hint; only on the controller test |
| `flow`, `step` | The flow a state belongs to, and the step it shows (the step indicator's position, from 1); several states may show the same step (the installer's Choose and No drive). States outside the sequence (import errors, update states) have no `step` |
| `spec` | Required. The document and section that specify the node |

Values of `back`:

| Value | B |
|---|---|
| `pop` | Pops this node: the opener on the stack |
| `previous-step` | Returns to the flow state that led to this one, past layers and states with nothing focusable (a state in progress). First boot and the installer only |
| `flow-opener` | Leaves the flow to the screen that opened it: the state cannot return to the one before it |
| `none` | Nothing ([Exceptions to B](#exceptions-to-b)) |

`[[node.action]]`

| Key | Content |
|---|---|
| `button` | Required. `A`, `Y`, `option`, `L1`, `R1`, `L2`, `R2`, `left-right`, `up-down` or `event:<name>` for a transition the system causes (lowercase words joined by hyphens). B and HOME are the node's `back` and `home` |
| `on` | The focused element the action needs, as `kind` or `kind:name`, `kind` one of `game`, `tile`, `button`, `entry`, `row`; absent when any focus accepts it. A `kind` alone accepts every element of that kind. `name` is the element's label (`button:Go to home`, `row:Volume`) or one of these roles: `row:value` (a value that left and right change), `row:toggle` (a row that A switches), `row:section` (a section of the Settings navigation column), `row:field` (an editable value field), `game:<state>` with `<state>` one of `not-suspended`, `suspended`, `other-while-suspended` |
| `when` | A condition, see below; absent when the action is always available |
| `target` | The node the action leads to: an id; `pop`, `previous-step`, `flow-opener` (as for `back`); `pop-to:<id>`, or several ids joined by `\|` (pops until one of these nodes is on top; it takes focus by its return rule); or `menu-underlay-or-home` (a layer that ends a game: Home's recent row when the layer is over the HOME menu and the game is in the foreground, otherwise the screen under the layer, or under the HOME menu that holds it) |
| `clears_stack` | `true` when the action clears the stack to Home before it opens its target (HOME menu > Home, Go to library, Go to home, Import games after first boot, a game that maps), so Home, not the node it leaves, is the opener of the target |
| `closes_layers` | `true` when the action closes this layer and the layers under it before it opens its target, so the screen under them is the opener of the target ([Navigation stack](#navigation-stack)) |
| `effect` | What the action does when it leads nowhere, or in addition to the target. At least one of `target` and `effect` is present |
| `hint` | Required. The label shown for the action, or an empty string when the action has no hint. L2 and R2 may share a label ("Page") and count once |
| `hint_in` | `header` when the screen draws the hint in its own control instead of the hint bar |

Conditions, the values of `when`: one condition or several joined by ", " (all hold), each possibly preceded by `not `.

| Condition | Holds when |
|---|---|
| `first-boot`, `installer`, `shutting-down` | The system is in that phase |
| `write-in-progress` | A write is in progress ([System events](#system-events)) |
| `sleep-available` | logind's `CanSuspend` answers `yes` and the system is in the shell phase |
| `home-recent` | The screen under the HOME menu is Home's recent row |
| `home-menu-open` | The HOME menu is open |
| `game-open` | A game is open, playing or suspended |
| `game-paused` | A game is running and the HOME menu was mapped by this event or was already open over it |
| `playing` | The node is Playing: a game is in the foreground |
| `launching` | A launch is in progress under the HOME menu |
| `two-screen-game` | The open game is a two-screen game |
| `backlight` | The primary output has a backlight |
| `battery-low` | The battery is under the action's threshold and not charging |
| `several-drives` | More than one drive is offered |
| `no-internal-drive` | No internal drive is large enough to install on |
| `drive-with-games` | A connected USB drive holds games to import |
| `copy-running` | An import is copying |
| `selection-fits` | The games selected for import fit in the free space |
| `update-stage-shown` | The update stage is on screen |
| `toggled-on` | The focused toggle row is on |
| `controller-confirmed` | The controller that pressed A already shows "Responds" |

Focus rules. Values of `entry.fresh`:

| Value | Meaning |
|---|---|
| `first` | The first focusable element, or the first tile of the container the screen starts in |
| `fixed:<element>` | Always that element, whatever the history |
| `current-value` | The row or option that holds the current value |
| `safe-choice` | The button that loses nothing (Cancel, Keep; Sleep in the critical battery dialog, or Close and Keep playing where Power off replaces Sleep) |
| `primary-action` | The step's primary button |
| `none` | Nothing is focusable |

Values of `entry.return`, the focus when the node shows again after a node above it closes:

| Value | Meaning |
|---|---|
| `opener` | The element that opened the node above, or that led on from this step. When that element is gone or is not on this screen (the node above was opened by an event, or after `clears_stack`), the fresh rule applies |
| `current-value` | The row that holds the current value (a single-choice page or step) |
| `stable-id` | The element that had focus, by id: a node that HOME or an event opens over, or whose stored focus an action sets (a pairing sets the new device's row). If that element is gone, stable focus applies |
| `fresh` | The fresh rule again: a node with nothing focusable or a fixed focus |
| `none` | The node is never returned to: nothing opens over it (a notice, sleep, the recovery dialog, a launch before its spinner, a field being edited) |

### Invariants

The tests check these on the file and on the shell, which exposes its state through the same node ids.

1. **Reachability.** Every node that can appear in the `shell` phase is reachable from the root by actions, HOME (from every node whose `home` is `menu`, or whose `home_else` is) and global events (from every node they apply to). Every other node is reachable from `start`. A node with `trigger = "event"` names its event and is the target of a global event or of an event action.
2. **Targets exist.** Every `target` that is not a keyword names a node, and every id of a `pop-to` names a node under this one on the stack.
3. **Back.** Every node has a `back` from the values above, never a node id. `back = "none"` carries a `back_reason` and is listed in `back_exceptions`, and every node listed there has `back = "none"`. A conditional exception (`back_exception_if`) has a reason and a B way back. A node with a B way back has a B hint (`back_hint`, or `Back`). `previous-step` and `flow-opener` are used only inside a flow, and `previous-step` never in the shell.
4. **Back chain.** Following `back` from a node ends in the root or in a node of `back_exceptions`. `pop` resolves to each node that can open it: the nodes with an action targeting it, other than event actions; Home for a `clears_stack` action; the screens under the layers for a `closes_layers` action; for a global event's target, every node the event applies to (the HOME menu for Playing when `over` is `home-menu-if-playing`); for the HOME menu, every node whose `home` is `menu` and the openers of every node whose `home_else` is `menu`; for a state reached only by events, the openers of the state it came from or of its flow. `previous-step` resolves as defined above, `flow-opener` to the openers of the flow. A node of another phase ends in a node of `back_exceptions`.
5. **Return to Home.** Every node that can appear in the `shell` phase, global events included, either reaches Home by B, or its chain ends in a node of `back_exceptions` that HOME menu > Home leaves (`home` is `menu`), in a node with `home = "deferred"` that its own events leave (Launching), or in the root of a flow of another phase, which follows its own rule (the HOME menu has no Home entry there). A node of the `shell` phase whose `home` is `none` or `deferred` has an event action with a target that leaves it. The HOME menu node has the Home action, which clears the stack.
6. **HOME.** Every node has `home = "menu"`, `close` (the HOME menu only) or `close-all`, or `home = "none"` or `deferred` with a `home_reason` and an entry in `home_exceptions`, and every entry there is `none` or `deferred`. `home_else` appears only on `close-all` nodes and is `menu`. `home_hint` appears only on the controller test.
7. **Actions.** Every action has `button`, a `hint` key and at least one of `target` and `effect`. No action has the button `B`: B is the node's `back`. `A`, `Y` and `option` actions have a non-empty `hint`, except the opener button of a panel closing it (`Y` or `option` with `target = "pop"` on a layer), which B's hint covers; a hint exists only on an action that is not an event. `clears_stack` and `closes_layers` go with a node target.
8. **Hints.** For each focused element and each combination of the conditions of its actions, the distinct labels of the actions that accept it, the B hint and the `home_hint` number at most three, not counting those drawn with `hint_in`. A's label follows the role of the focused element ([Button grammar](#button-grammar)): "Choose" on an `entry`, a `row:section` and a row that leads to a target; "Edit" on a `row:field`; an effect, never "Choose" or "Edit", on a `row:toggle`; the label or "Open" on a `button`; "Open" on a `tile`. `left-right` and `up-down` read "Adjust" or nothing.
9. **Entry rules.** Every node has `entry.fresh` and `entry.return` with values from the tables above.
10. **Flows.** A node has a `flow` exactly when its `kind` is `step`. The step numbers of a flow run from 1 without a gap, and `previous-step` resolves to at least one state.
11. **Global events.** Every global event names a node and phases; every node it opens either has a B way back or declares the event that closes it (an `event:` action).
12. **Exceptions are listed once.** The tables [Exceptions to B](#exceptions-to-b) and [Exceptions to HOME](#exceptions-to-home) name, in backticks, exactly the nodes of `back_exceptions` with the conditional exceptions, and of `home_exceptions` with the `close-all` nodes.
13. **Schema.** Every key and every value of the file is documented in this schema, and every required key is present; anything else is a defect.
