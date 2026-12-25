# Navigation

The model that decides where a button goes, where focus lands and how the player gets back. It is normative: every screen, panel and dialog of the design follows it, and a document that disagrees with it is corrected, not the model. [interaction.md](interaction.md) defines the actions the shell receives; this document defines what they do. The model is also written as a graph in [navigation.toml](navigation.toml), which the checker verifies in CI and which the shell's tests check against the shell ([Navigation graph](#navigation-graph)).

The bar is the system software of a PlayStation 5 or a Nintendo Switch: everything works with a controller, a button means one thing, and the player is never lost.

## Principles

Each rule below answers a defect of an earlier Hearth prototype, named N1 to N12.

1. **One button, one meaning (N1, N9).** A button that means different things on different screens cannot be learned: the prototype gave one button five meanings and let Back power the console off. Every button has one meaning everywhere, and the shoulders are local to a screen.
2. **Hints tell the truth (N2).** A hint that names an action nothing accepts, or a missing hint for an action that matters, teaches the player to distrust the bar. Hints are derived from what the focused element accepts, never written per screen.
3. **No dead end, no trap (N3).** A focusable element that does nothing, or a screen with no way out, stops the player. Every focusable element acts, or is [greyed](#within-a-screen) and says why. The exceptions are an [empty slot](experience.md#home) of Home's row, which keeps the row's flow, a Settings section with no focusable row (A plays the boundary sound and shows no hint, [Within a screen](#within-a-screen)), and the choices held by a pending power request ([Power requests](#system-events)). Every screen has a way back or a documented reason not to.
4. **Back goes where the player came from (N4).** A declared target sends the player somewhere they have not been. Back pops the real previous place; the graph has no node id as a target of B.
5. **Focus is restored, and stays in step with the scroll (N5, N6).** Coming back to a place and finding focus elsewhere forces the player to find their position again. Focus is stored by stable id, and the viewport follows focus.
6. **Edges behave the same everywhere (N7).** Wrapping in some lists and stopping in others makes the player guess. Nothing wraps.
7. **A layer owns the input (N8).** A dialog that lets a button through to the screen under it, two focus rings, or a direction still held across a change of layer cause actions the player did not choose. A layer takes every input while open.
8. **Each action lives where it belongs (N10).** Per-game actions forced onto one surface, and a close without confirmation, lose progress silently. Game actions are in the game options panel; closing a game asks first.
9. **Press, not release (N11).** Acting on release or repeating a confirm makes a double action. HOME acts on release, because its hold is another action; every other button acts on press. A finger that taps home acts on its lift, because until then it may scroll ([Touch](interaction.md#touch)). Only directions, jumps and level keys repeat, and the buttons of [text entry](#button-grammar) that delete or move the caret.
10. **The spec is the build (N12).** A model that drifts from the code is worse than none. The model is a graph: the checker verifies it on the file in CI; the shell's tests check that the shell's states and transitions match the graph, so the invariants hold for the shell ([ADR 0025](../adr/0025-navigation-graph-tooling.md)).

Focus memory is not a general rule: each type of screen follows what the Switch and the PS5 do ([Focus on entry](#focus-on-entry)).

## Button grammar

One grammar, on every screen, in every state where the shell has input.

| Button | Action | Does | Never |
|---|---|---|---|
| A | `accept` | Activates the focused element | Anything else |
| B | `back` | Goes back exactly one level: closes the top layer, returns to the screen that opened this one, or returns to the previous step of a flow. During play the game receives it | Confirms, destroys, powers off or opens anything. Where it does nothing: [Exceptions to B](#exceptions-to-b) |
| HOME, pressed | `guide`, released before 500 ms | Goes to Home from every place of the shell and from a game, which stays suspended ([HOME](#home)). Where it does otherwise: [Exceptions to HOME](#exceptions-to-home) | Confirms, destroys or opens a menu |
| HOME, held; `quick` | `guide`, still held at 500 ms; `quick` | Opens [quick access](experience.md#quick-access) over the place; in quick access it closes it. Where it does otherwise: [Exceptions to quick access](#exceptions-to-quick-access) | Anything else |
| ≡ | `option` | Opens the game options panel of the focused game, and closes it while it is open. On a game found on a USB drive, opens the list of [the games it may go into](content.md#which-game-it-is-for) | Does anything where focus is not on a game, and shows no hint there |
| Y | `action` | The screen's single action (the library: sort and filter; Profiles: edit the focused profile), which closes the panel it opened | Does anything on a screen without one, and shows no hint there |
| L1, R1 | `l1`, `r1` | Previous, next tab of the current screen; they stop at the first and last tab | Change screen |
| L2, R2 | `l2`, `r2` | Jump: by letter in a long grid or list sorted by name, such as the library, the city lists and the licences (by page in the library under another sort; the language list only when it is longer than one screen); by page on a text page and on a [read-only list](#within-a-screen) | Anything else |
| D-pad, stick | `up`, `down`, `left`, `right` | Move focus. On a focused value row, left and right change the value | |

- **Text entry.** One screen gives more to its buttons, so that a controller types without crossing the keyboard for each space: X, Y, L1, R1, L2, R2 and ≡ press the keys that show their glyph ([keyboard.md](keyboard.md#controller)). A, B, HOME and the directions keep their meaning there; A held on a letter also opens its accented forms.
- **Timing.** HOME (`guide`) released before 500 ms goes home, on that release; still held at 500 ms, it opens or closes quick access at that instant, and its release then does nothing. Every other button, `quick` included, acts on press. Only directions, jumps (L2, R2) and level keys (volume and brightness) repeat, and in text entry the directions and the buttons that delete or move the caret ([Navigation repeat](interaction.md#navigation-repeat)).
- **Hints.** At most three, in priority order with the primary action rightmost (in text entry B is, so that it keeps its place as A's hint comes and goes), derived from the actions the focused element and the screen accept ([Button glyphs](interaction.md#button-glyphs)). A's label follows the role of the focused element ([Hints by role](#hints-by-role)). When A and B would read the same (Cancel focused), the bar shows it once, on B. A panel's opener button (≡, Y) closes the panel without a hint of its own, because B's "Back" says it. HOME has a hint on one screen only: the controller test, where B may be the button under test, shows "HOME Hold for menu". A hint without an action, or an action that matters without a hint, is a defect ([review-checklist.md](review-checklist.md)). Where a screen draws an action in its own control (the library's tab bar shows the glyph of Y and L1, R1), the bar does not repeat it.
- **One element, one meaning.** On a focused element, a button has at most one action at a time: where an element accepts A in several ways (Play or Resume on a game), the conditions of the ways exclude one another ([invariant 7](#invariants)).
- **Keyboard.** Keys map to the same actions ([Actions](interaction.md#actions)); nothing in the model depends on a keyboard.

### Hints by role

An A action with an `on` value ([Schema](#schema)) reads one of these labels, by the focused element; the checker enforces them ([invariant 8](#invariants)). An A action without `on`, where the screen accepts A itself, has a non-empty hint ([invariant 7](#invariants)); the checker does not check its wording.

| Focused element | A reads |
|---|---|
| A game (`game`) | "Play" or "Resume", by the game's state |
| A tile (`tile`), "Add a profile" included | "Open" |
| A key of the on-screen keyboard (`key`) | "Hold for accents" on a letter that has variants, else nothing: the key shows what it types |
| An empty slot of Home's row (`slot`) | Nothing: A has no action there ([Home](experience.md#home)) |
| An entry of a menu or panel (`entry`) | "Choose" |
| A row (`row`): by label, a section, a choice (a profile or a picture in its row or grid included), a value row or a row of a list | "Choose" |
| A toggle row (`row:toggle`) | Its effect, from one pair (off, then on): "Turn on" and "Turn off", "Include" and "Exclude", "Add to favourites" and "Remove from favourites" |
| An editable value field (`row:field`) | "Edit" |
| A controller (`row:controller`) | "Choose"; on the first boot's controller step, "Check" until the focused row shows "Responds", then "Next", whichever controller presses A ([lifecycle.md](lifecycle.md#first-boot)) |
| A button (`button`) | Its full label ("Update", "Go to home", "Stop importing", "Import 12 games"), or "Open" when the label is not a verb; the checker accepts either |
| A field being edited (`editing = true`) | "Keep"; up and down read "Adjust", B "Cancel" |
| No focused element, on a screen that accepts A itself (Change player order) | The screen's verb ("Assign") |

## Navigation stack

- **Root.** Home is the root of the stack. Opening a screen pushes it. Opening a layer (a panel, a dialog, quick access, the power menu, the no-controller layer) pushes it above the screen. B pops the top entry, so the previous place is the real one on the stack and never a declared target. Overlays are never on the stack ([Layers](#layers)).
- **Events of a node.** A node's own `event:` action applies while the node is anywhere on the stack, not only on top, and takes the place of a global event of the same name only where its `when` holds (always, without one), and the global event applies elsewhere; when several nodes on the stack have one, the topmost whose `when` holds acts. The pages and layers that the node opened close first. The layers it did not open stay on top, focus unchanged: quick access, and the layers and screens of [system events](#system-events) (the power menu of the power key, critical battery, the no-controller state, controller lost, idle) with quick access under them; a dialog about a game that ends closes first ([End of a game](#end-of-a-game)). A node target then replaces the node beneath them (a launch's spinner replaces the launch, the next state of a flow the one before it, the no-controller state the controller lost dialog), and B from it pops to the place under the node it replaced; a game that maps under layers that stay shows under quick access, which maps first when it is not open and gains the game's entries, or stays suspended behind Home when HOME was pressed during the launch ([HOME](#home)); a game that ends under them takes its entries from the menu ([End of a game](#end-of-a-game)). `pop`, `pop-to` and `clears_stack` act as for any action under the layers that stay. An event with `closes_layers` closes every layer instead, as [sleep](#navigation-stack) does (a launch or the idle state that sleep replaces). A **return-time event** (`on_return = true`) is the exception to all of this: it fires only when the node is on top again, after the node above it closes (Import's Storage full becomes Choose when Manage storage closes and the selection fits).
- **Entries store focus.** Each entry stores its focused element by stable id (a game id, a setting key, a section), not by index. Popping restores it. When that element no longer exists, stable focus applies: focus goes to the next element, otherwise to the previous one, otherwise to the element the screen's fresh rule names. An empty slot of Home's row has no id: focus on one is restored as the same slot index if it is still empty, otherwise the last game.
- **End of a game** ([below](#end-of-a-game)): a game that ends in the foreground clears the stack to Home; one that ends while suspended leaves the place on screen.
- **Opener gone.** A page whose opener becomes unavailable closes (`opener-gone`) with the layers it opened, and the screen under it follows stable focus ([Unavailable elements](#within-a-screen)). Instances: a list that empties (Storage's Games on the console when its last game is removed, Saves without a game when its last save is deleted); the Library tile gone when 12 games or fewer remain; a controller or audio device gone while its page or test is open; fewer than two controllers left while Change player order is open; the network adapter gone while a network's page, its password or its join is open; fewer than two outputs left while Screen arrangement is open; a Bluetooth adapter gone while Pairing is open; the last transfer ended while Transfers is open. An Import opened from Transfers is the exception: it is what shows the end of the copy, so only the list leaves the stack, under it.
- **Clearing.** HOME clears the stack to Home: every layer closes without acting, a dialog as if it was cancelled. A game that comes to the foreground, by mapping or by Resume, does too (Playing), so that Home shows it first when the player returns ([Start a game](experience.md#start-a-game)) and Import is never on the stack while a game plays; until then a launch stays on the screen where its tile is. A change of profile that takes effect while Profiles is on the stack clears it too, so that Home shows that player's games from its first slot; with Profiles off the stack, the place stays and Home takes its fresh focus, except under what is about one of its games ("Who's playing?", game options and what opens from them), where the focus stays on that game ([Profiles](content.md#profiles)). A game that ends while in the foreground, or there under quick access, clears it as well, and Home shows with no game suspended ([End of a game](#end-of-a-game)).
- **Closing layers.** An action that leaves the layers for the screen under them closes them first (`closes_layers`): Play in the game options panel, a profile in "Who's playing?" and "Close and play" in the switch dialog (the spinner then shows on the tile underneath, and a cancel or a failed start returns to that screen with the tile focused); Stop in the stop importing dialog and "Erase and install" in the installer, where the next state of the flow replaces the one under the dialog. Sleep follows this rule, whatever asked for it (a Sleep choice, the end of the critical battery countdown, the power key, the sleep timer, the lid): when it starts, every layer closes, quick access included, and waking shows what is left, focus as it was: a game that was in the foreground resumes ([Sleep and wake](lifecycle.md#sleep-and-wake)). A launch in progress is cancelled instead, so waking shows the screen that launched it, the tile focused ([Events of a node](#navigation-stack)). A dialog that ends a game without resuming it (Close in the close dialog) closes every layer (`pop-layers`), or clears the stack to Home when the game was in the foreground.
- **Closing several levels.** An action that ends what several levels were opened for pops until a named node is on top (`pop-to`), and that node takes focus by its return rule: a city in the time zone list (Settings or the first boot's Date and time, the Time zone row focused), Remove in the remove dialog (the grid, row or list under the game options panel, by stable focus), Delete in the delete profile dialog (Profiles, by stable focus among the profiles: the next one, otherwise the previous one, never "Add a profile"), Forget (the page under the device page; for a network, Settings). The success of a join closes its dialog and the network's page, and Settings shows with the network's row focused. The success of a pairing is the pairing page's own event: the dialog above it closes, and the page that opened pairing shows with the new device's row focused.
- **Fresh entry.** Leaving a screen by B discards its saved focus: the next entry to it is a fresh entry ([Focus on entry](#focus-on-entry)). A pop back to a screen that is still on the stack is a return.
- **Flows.** The states of a flow (first boot, import, update, installer; `kind = "step"`) replace one another on the stack: one entry per flow, so a pop never re-enters a finished state. A page that a flow state opens by an action (Storage games from Import, the time zone lists from the first boot's Date and time, the pictures from its Your profile) is pushed above it, and B pops it. In first boot and the installer, B returns to the previous step (`previous-step`), past the states that were in progress (installing): the installer's No drive returns to Language, Failed to Choose. Only the first step of each, Language, has no B ([Exceptions to B](#exceptions-to-b)); a first boot that boot starts later in the sequence (after a USB install, or resumed at the first step not completed) has the same B, which shows the previous step on its current value, or, where that step was not shown in this boot and so stored no focus, by its fresh rule. Every import and update state leaves the flow to the screen that opened it (`flow-opener`); no state of the shell uses `previous-step`.

### End of a game

A game can end without the player asking. Before it maps, every end is `game-failed`, an event of the launch. After that:

| The game | Where it was | Event | The stack |
|---|---|---|---|
| Exits by itself, normally or not | In the foreground, under quick access or not | `game-exited` (Playing) | Cleared to Home |
| Fails while its unit may still run: a pause or resume failed, its picture is gone, the supervisor lost it, or home came to the front unasked | As above | `game-failed` (Playing) | Cleared to Home |
| Exits or fails | Suspended behind another place | `suspended-game-ended` | Unchanged, by stable focus |

- **A failed game is closed.** From the failure on, the game is closing (below), so nothing runs hidden. The shell stops its unit at once, with one exception: a picture that goes (`game_gone`) is usually the first sign of an ordinary exit, so Home shows at once and the shell stops the unit only if it has not exited by itself within 5 s. Home in front while the game's picture is still there is not that case. The end has one notice, for the exit status when the unit exited by itself, otherwise for the failure ([Notices](experience.md#notices)).
- **A closing game** (`game-closing`), from the moment the shell decides to end its unit (Close, "Close and play", "Close and switch", a launch cancelled by B or by sleep, a failure) until that unit has ended, is neither open nor suspended: its tile has no badge, quick access has no entry for it, and A on it, or on another game, is Play with no switch dialog. A launch always waits, behind its spinner, for any game unit that has not ended, and fails ("couldn't start") when it has not after 15 s. Until it has ended, Remove game is unavailable for that game, and so are Test buttons and Delete profile for the current profile, which is the one that played it: a change of profile takes effect only then ([Profiles](content.md#profiles)).
- **Dialogs about the game** (`ends_with_game`: close, switch, switch profile, controller lost) close first, without acting.
- **An open quick access** stays, without the game's entries. When its focused entry goes (one of the game's, or Home, which the menu does not show over Home), it takes its fresh-entry focus.
- **The game options panel** of that game stays: Play takes the place and the focus of Resume. Focus on Close game moves to Game details, not to Remove game, which appears there once the unit has ended.
- **Game details** of that game gains its Remove game row, and takes its fresh focus, once the unit has ended (at once when the game exited by itself). **The critical battery dialog** stays: its text no longer mentions a paused game, and Close takes the place and the focus of Keep playing.
- **A press meant for what was there does nothing.** When an event the player did not cause takes them out of a game, closes a dialog, moves the focus or changes what A does on the focused element (Resume becomes Play), the first A within 500 ms is swallowed. So an A pressed in a game that ends does not start it again.
- **A stop that fails** (`stop-failed`) concerns only a suspended game that the player closed: nothing moves, and the game is suspended again (the shell pauses and freezes it, since the stop thawed it). A change of profile that waited for the game to end is dropped, so the game still belongs to the current profile ([ADR 0029](../adr/0029-player-profiles.md)). "Who's playing?" about that very game closes: there is nothing left to ask. When a launch waited for that stop ("Close and play", or Play while the game was closing), the launch ends as a failed one does, and quick access open over it gains the entries of the game still open, focus unchanged. A failed game or a cancelled launch has nothing to resume: when its stop fails, the shell has systemd kill the unit.
- **During sleep** these events wait, and act on waking.

## Focus on entry

Focus lives in the Rust state; QML only draws it. At most one element is focused, on the primary output; screens with nothing focusable name their only actions in the hint bar. Secondary outputs show no focus.

A **fresh entry** is the first time a screen shows after it was opened from another place, or after it was left by B. A **return** is a pop back to a screen that is still on the stack.

| Screen type | Fresh entry | Return (pop back to it) | Source |
|---|---|---|---|
| Home | Recent row, its first slot: the suspended game when one exists, otherwise the most recent ([Home](experience.md#home)); an empty slot when the console holds no game. This holds on boot, after first boot, after closing a game from quick access while it was in the foreground, once a launched game hides home, and after HOME (where the first tile is the suspended game). A wake restores the place that was there ([Sleep and wake](lifecycle.md#sleep-and-wake)) | The element that opened the screen that was popped: Library tile, profile button, Settings button, Add button | Switch and PS5 put the launched or suspended game first: unverified. Return to the opener: unverified. Focus on an empty slot, and on the first one with no software: observed on a Switch by the project owner |
| Library | First tab, first tile in the current sort. A tab change (L1, R1) focuses the first tile of the new tab | The tile that opened the panel or the details. After a sort or filter change, the same game if it is still shown, otherwise the first tile, or nothing when no game matches ([content.md](content.md#sort-and-filter)) | The Switch's All Software opens on its first item: unverified |
| Settings | First section (Display) in the navigation column | The element that had focus (`stable-id`): the row that opened the page; after a pairing, the new device's row; after a join, the network's row | Return to the parent row: unverified |
| Settings content column | First row of the section, when entering from the navigation column; the row last focused, when coming back to the same section within this visit | — | — |
| A page opened from a row or a button, at any depth | First row | The element that opened the node above it (`opener`) | — |
| A single-choice page (language, screen arrangement, time zone regions and cities, any choice list) | The current value; for the time zone of a new console, the city of its language ([First boot](lifecycle.md#first-boot)) | The value of a fresh entry; the region list: the region that opened the cities | — |
| Profiles, "Who's playing?" | The current profile | The element that had focus (`stable-id`): the profile whose page or dialog was open; after adding one, the new profile; after removing one, stable focus among the profiles | — |
| The pictures of a profile | Changing it: the current picture, in its tab, or the first one of the first tab when the current one is unknown or absent. Adding a profile: the first picture of the first tab. A tab change (L1, R1) focuses the first picture of the new tab | The element that had focus | — |
| Text entry | Fixed every time: the G key, in the middle of the letters ([keyboard.md](keyboard.md#controller)) | As it was: the text, the caret and the key that had focus | — |
| Keyboard over a program | Fixed every time: the G key | As it was: the key that had focus | — |
| Quick access | Fixed every time: Volume, on which A does nothing, so that a stray A neither leaves the game nor sleeps the console | As it was: the entry that opened the layer over it, or the one focused when a system event opened over it (a controller connecting, the charger). When the end of a game removes the focused entry: the fresh-entry focus | PS5 control center and Switch quick settings open fixed: unverified |
| Game options, sort and filter (temporary panels) | Fixed: the first entry | Game options: the entry that opened the layer over it | PS5 options menu opens on its first item: unverified |
| Confirmation dialog | The safe choice (Cancel, Keep) when the action destroys something, powers off, or pairs or forgets a device or a network (the pairing confirmation focuses Cancel, [feedback.md](feedback.md#bluetooth-pairing)), and in a dialog that waits for a result ([Joining a network](content.md#joining-a-network)); otherwise the action the player asked for | The element that had focus | General practice; the consoles do not document it: unverified |
| Change disc | The disc in the drive (`current-value`) | The element that had focus (`stable-id`) | |
| Power menu | First entry: Sleep, or Restart where Sleep is absent | The element that had focus (`stable-id`) | The Switch lists Sleep, Restart, Turn off in that order: unverified |
| Step flows (first boot, import, update, installer) | The step's current value, its primary action or its first row, as each step states | A single-choice step: its current value. Any other: the element that opened the node above it or led on (`opener`; the first boot's Date and time: the Time zone row, or Next; its Your profile: Name, Picture or Next) | — |
| No-controller layer | Nothing is focusable; it closes by itself | The fresh rule: nothing is focusable | — |
| Overlays: notices, level indicator, companion | Never take focus | — | Switch and PS5 banners take no input: unverified |

The console documentation says little about focus on entry. Every row marked "unverified" is a common description of the Switch or the PS5, not a published rule, and is checked on the real consoles before it is relied on.

## Within a screen

- **Containers.** The profile button, the recent row and the system row, the navigation column and the content column, a grid, a list and a dialog's buttons are containers. A container remembers its last focused child only while its screen is on the stack. Moving between containers restores that child; the first time, focus goes to the child nearest to the element it came from, along the axis of movement.
- **No wrap.** Nothing wraps: lists, grids, rows and tabs stop at their edges. At an edge the focused element is pushed by `boundaryNudge` in the direction pressed and springs back ([design-system.md](design-system.md#motion)), and the boundary sound plays. A held direction stops at the edge without repeating the nudge.
- **Grids** keep the column on up and down. Down from a column that has no item in the last row goes to the last item.
- **Lists** move one row at a time. The list scrolls by whole rows so the focused row keeps one row of context above and below it, and a panel header's opaque edge never cuts a row: the row above is fully inside the fade band or out of view. The viewport follows focus, and focus never moves off screen.
- **Leaving a secondary container.** B in a secondary container moves focus to its primary container before B leaves the screen: from the Home system row and from the profile button to the recent row, from the Settings content column to the navigation column. Left does the same in the Settings content column of a section, except on a row whose value left adjusts. On a Settings page opened from a row (depth 2 or more) left does nothing, with boundary feedback: only B goes up. In the Settings navigation column, A does what right does: it enters the content column, only when the section has a focusable row (`section-has-focusable-row`), so the hint shows only when A acts ([Settings](content.md#settings)). When the guard fails, A plays the boundary sound with no nudge.
- **Single-choice pages.** A applies the choice and closes the page; the row that opened it shows the new value. The first boot's list steps advance instead ([lifecycle.md](lifecycle.md#first-boot)).
- **Read-only lists.** A list longer than the screen in which nothing is focusable (the "Not imported" section of Import's Done) scrolls like a text page: up and down by line, L2 and R2 by page.
- **Editing.** Editing a field (the date and time fields) is a state of its own: up and down change the field, left and right move between fields, A keeps the new value and B restores the previous one; both end editing. HOME, quick access and any system event that opens a layer or a screen also end it and keep the previous value: HOME goes to Home, and for the others the field returns to rest, focused, and quick access or the event's node opens over the page (`menu = "replace"`, `ended_by_events`). An event that shows an overlay (a notice, the level indicator) ends nothing: editing goes on.
- **Unavailable elements.** **Greyed with its reason** applies to a content row (a row that opens a page or lists content) or to the screen's main choice (the choice the screen exists to offer), while a temporary condition of the console blocks it: the row in Storage of a game that is suspended or closing, Test buttons while a game is open or closing, a device that is connecting, a network the console cannot use, the Wi-Fi toggle while a switch of the device turns it off, the Date and Time fields while the network sets the clock, Update and Install with a low battery, Restart, Erase and home's Power button during a write (that button has no room for a reason line: its notice says it). **Hidden** is every other unavailable element: one whose action does not exist on this device, in this phase, for this item, or while a write blocks power (Pair rows without an adapter, the Network section and its rows without their hardware, the Screen rows without `screen-choice`, Sleep where the device cannot sleep, Sleep and Power off during a write, so quick access has no Sleep or Power entry then, Remove game on a suspended or closing game and any other per-item action that does not apply in a game's panel or page, Favourite with 12 games or fewer, "Add a profile" with eight profiles or more, Delete profile for the last profile and for the profile of a game that is starting, open or closing). A greyed element is drawn in `textDisabled` ([templates.md](templates.md#rules)), it stays focusable, shows a reason line ([templates.md](templates.md#rules)), and A on it shows a notice that says the same (a choice held by a pending request has neither, and no hint: [Power requests](#system-events)). The PS5 shows disabled items with their reason the same way: unverified. A row that would open an empty list is hidden, or read-only where it carries a value (Settings > Storage > Games on the console shows "0 games").

## Layers

- **A layer owns all input** while it is open: every button, not only A and B. Nothing reaches the screen under it. Held directions are cleared when a layer opens or closes.
- **Only the top layer shows focus.** A layer under a dialog draws its focused element in the unfocused style.
- **Closing returns focus.** Closing a layer returns focus, unchanged, to the element that opened it, or that had focus when a layer opened over it by a hold of HOME, `quick` or an event (`stable-id`).
- **Overlays.** Notices, the level indicator and the companion of a secondary output are overlays (`kind = "overlay"`), not layers: they are never on the stack, take no input and pass every button to the node under them. They never take focus, never dim the screen and never pause a game ([feedback.md](feedback.md#what-never-interrupts)); an event opens each and another withdraws it.
- **Quick access over a layer.** Quick access opens above any panel or dialog, and closing it returns to them. A dialog that can open over quick access itself is the exception ([Exceptions to quick access](#exceptions-to-quick-access)).

## System events

A system event applies to every node of its phases under one rule; no screen lists it. The graph declares each once in a `[[global_event]]` table. It applies to dialogs that another event opened too (the idle timer runs over the power menu, a critical battery opens over the controller lost dialog), and not to an overlay, nor where the node it opens is already on the stack (idle over Idle, no controller over the no-controller state, the power key while its power menu is open under a critical battery dialog), or to a node that handles the event with an action of its own (with no controller left, the no-controller state replaces the controller lost dialog; sleep replaces a launch, which it cancels, and the idle state), and over the no-controller state it opens only what that state admits (below). An event opens its layer over the current screen or layer (the power key's power menu, over Playing, opens over quick access, mapped first), or over the node under the idle state or a field being edited, which it ends. Each node an event opens names the event that closes or withdraws it.

- **Phases.** The system is in one phase at a time: boot, first boot, the installer, the shell, sleep (Asleep), shutdown (Shutting down) or failure. A node names the phases in which it can appear; a node shared by several (quick access, Import help, the time zone lists, a notice) takes the current one. System events apply in the shell, first boot and the installer; none applies during boot, sleep, shutdown or failure. In failure, the recovery client follows logind's power off by an event of its own.
- **Idle and the no-controller state.** An event that opens a layer or a screen ends the idle state: the screen is restored and the event opens over the node under it, as over a field being edited (`ended_by_events`); an overlay leaves it as it is. The power key is not an input that ends it: its own event acts (a sleep request, the power menu, or the notice of a write). The press that ends the idle state is swallowed, so it never reaches a button of the dialog under it. So is the first press of a gamepad just paired. That press ends the idle state, and so does a controller or a keyboard that connects, since a player turned it on: the event then goes on to the no-controller state, which closes where it is open. Those that come back by themselves, after the start, a wake or a restart of InputPlumber, leave the screen as it is. The loss of the last controller does not end the idle state, since controllers turn themselves off when they are left alone: the no-controller state then shows once a gamepad in pairing mode is found, or at the power key where the console cannot sleep. Over the no-controller state, which nobody can answer (but by a tap, [where touch is enough](feedback.md#no-controller)), only critical battery, idle and the changes of phase (sleep, shutdown, failure) open a layer or a screen (`admits`); overlays still show. That state in its turn never covers the critical battery dialog, which is more urgent: with no controller left it opens once the dialog closes, and gamepads are paired meanwhile; what would show that state over a dimmed screen shows the dialog instead.
- **Sleep** is unavailable in first boot and the installer, and wherever logind's `CanSuspend` does not answer `yes`: every Sleep entry is hidden and the sleep timer is off.
- **Power requests.** Sleep, Restart, Power off, Erase and the update's Restart ask logind (`Suspend`, `Reboot`, `PowerOff`; Erase asks systemd for the factory reset, which restarts the console) and lead nowhere by themselves. Whoever asked (a choice, the power key, the long press, the lid, UPower), logind's `PrepareForSleep` and `PrepareForShutdown` show Asleep and Shutting down; so does a factory reset once it is requested. A refused request leaves the node that asked as it is, with a notice ([lifecycle.md](lifecycle.md#power-off-and-restart)); the notice shows too when that node has closed meanwhile, as the critical battery dialog does when the charger is connected. A pending request is not a write: logind has not started it, and may refuse it. Until logind answers (`request-pending`), the node that asked (quick access, the power menu, a confirmation dialog, the critical battery dialog, the update's Restart, a recovery or installer choice) keeps its place with nothing to act on: its choices are [greyed](#within-a-screen) with no reason line and no hint, and A on one shows no notice, since nothing is wrong and the answer is coming, and B, HOME, quick access and the power key do nothing ([Exceptions to B](#exceptions-to-b), [Exceptions to HOME](#exceptions-to-home)). Held are the choices A acts on (Close game, Sleep and Power in quick access) and the Screen row, which changes outputs: the level rows and the layout row that left and right adjust (Volume, Brightness, Layout) change no output and stay live while a request is pending.
- **Writes in progress.** While the installer installs, an update is applied or an import copies games ([content.md](content.md#import)), power is blocked: the power key shows the notice "Wait until <operation> finishes" and does nothing else, Sleep and Power off are hidden in every menu and dialog, as the [criterion](#within-a-screen) has it (quick access has no Sleep or Power entry, the power menu never opens, and the critical battery dialog offers nothing to choose); Restart and Erase, the choice that their screen exists to offer, and home's Power button are [greyed](#within-a-screen) with the same notice, and the sleep timer does not fire. The critical battery dialog then has only "OK" ([feedback.md](feedback.md#critical-battery)).
- **Drive removal.** A running copy whose drive is removed always ends, whatever the nodes on the stack do with the removal; while Import is off the stack, its end notice shows. The import job fires its own event for it (`copy-drive-removed`), so a node's `drive-removed` event never replaces it. When an Update state reads the same drive, the copy's notice wins and the notice that Update's flow-opener event would show is omitted.

| Event | Phases | Opens | Closes by |
|---|---|---|---|
| Power key, short press, sleep available | Shell | Nothing: it requests sleep ([Power requests](#system-events)) | — |
| Sleep starts (`PrepareForSleep`), not during a write | Shell | Asleep, after the layers close as [Closing layers](#navigation-stack) states; a game in the foreground pauses first ([Sleep and wake](lifecycle.md#sleep-and-wake)) | Wake |
| Power off or restart starts (`PrepareForShutdown`) | Shell, first boot, installer | Shutting down ([Power off and restart](lifecycle.md#power-off-and-restart)) | Restart: boot. Given up by logind: Home, or the step of a first boot that is not done |
| The shell reaches its start limit (during play, deferred until HOME or the game's end) | Shell, first boot, installer | Failure ([lifecycle.md](lifecycle.md#unrecoverable-failure)) | Restart, Erase |
| Power key, short press, sleep unavailable, something to drive the interface | Shell, first boot, installer | Power menu, without Sleep | B, a choice |
| Power key held for 3 s, something to drive the interface | Shell, first boot, installer | Power menu | B, a choice |
| Power key, a write in progress | Shell, installer | Notice "Wait until <operation> finishes" | Its duration |
| Idle timer (not with a game in the foreground, unless nothing drives the interface, nor with an app there that plays something, nor during a launch, nor while a change of profile waits) | Shell, first boot, installer | Idle ([Idle](lifecycle.md#idle)) | Any input but the power key, swallowed; an event that opens a layer or a screen; a controller or a keyboard that connects ([Idle and the no-controller state](#system-events)) |
| Sleep timer, sleep available (not with a game in the foreground, unless nothing drives the interface, nor with an app there that plays something, nor during a launch or a write, nor while a change of profile waits) | Shell | Nothing: it requests sleep ([Power requests](#system-events)) | — |
| No controller (over critical battery, once it closes) | Shell, first boot, installer | No-controller state ([feedback.md](feedback.md#no-controller)) | A controller or a keyboard connects; the first press of a gamepad it paired; a tap [where touch is enough](feedback.md#no-controller) |
| An app that asks for the keyboard enables a field, with nothing over it | Shell | Keyboard over a program ([keyboard.md](keyboard.md#over-a-program)) | B, the app that has no field any more, the app leaving the front |
| Controller lost (with a game in the foreground only, unless it is an app that plays something; elsewhere a notice; over critical battery or a request to logind, once it closes or is answered) | Shell | Controller lost ([feedback.md](feedback.md#controller-lost-during-a-game)) | B, "Continue without it", the controller returning, the no-controller state replacing it, the game ending |
| Battery critical | Shell, first boot, installer | Battery critical ([feedback.md](feedback.md#critical-battery)) | B, a choice, the charger, the end of the countdown |
| A suspended game exits by itself, or fails and is stopped | Shell | Nothing: the place on screen stays, and the dialogs about the game close ([End of a game](#end-of-a-game)); a notice when it is a failure | — |
| Stopping a game failed | Shell | Nothing moves; notice. A launch that waited for the stop ends ([End of a game](#end-of-a-game)) | — |
| Drive removed | Shell | Nothing; a node on the stack that reads the drive acts instead, with its own event ([Events of a node](#navigation-stack), [content.md](content.md#import), [lifecycle.md](lifecycle.md#update)) | — |
| The drive of a running copy removed, Import off the stack | Shell | Notice of the copy's end ([content.md](content.md#import)) | Its duration |
| Update ready or stopped, the update stage not on the stack | Shell | Notice, and Settings > System > System update opens on that step ([lifecycle.md](lifecycle.md#update)) | Its duration |
| Any other event with a notice | Shell, first boot, installer | Notice ([feedback.md](feedback.md#notice-rules)) | Its duration |
| Volume or brightness key (not while quick access is open) | Shell, first boot, installer | Level indicator ([feedback.md](feedback.md#level-indicator)) | 1.5 s after the last change |
| An enabled output is not the primary | Shell | Companion, on that output ([multi-screen.md](multi-screen.md)) | The output is disabled or disconnected, or becomes the primary |
| A display connects or disconnects, or the lid changes which display shows the picture, and the picture moves | Shell, first boot, installer | Notice "Now showing on <display name>"; the mode applies with no dialog and no pause ([multi-screen.md](multi-screen.md#hotplug)) | Its duration |

After 5 s, the power key is logind's and powers off from any state ([lifecycle.md](lifecycle.md#power-off-and-restart)).

## Ways back and exceptions

Every screen and every layer has a B way back, HOME goes to Home, and its hold opens quick access. The ordinary cases, where they do what the grammar says, are the pages and panels of [navigation.toml](navigation.toml). The table lists the places where the effect is worth stating; the exceptions follow.

| Where | B | HOME held, or `quick` |
|---|---|---|
| Home, system row and profile button | Focus back to the recent row | Quick access |
| Library | Home, with the Library tile that opened it focused | Quick access |
| Settings, content column | Navigation column | Quick access |
| Settings, navigation column | Home, with the Settings button focused | Quick access |
| Game options panel | Close the panel | Quick access over the panel |
| "Who's playing?", switch or remove dialog over home (`Who's playing`, `Confirm (switch)`, `Remove game`), and the dialogs of Profiles | Cancel: one level, so the switch dialog goes back to "Who's playing?" where that opened it | Quick access over the dialog. The close dialog: [Exceptions to quick access](#exceptions-to-quick-access) |
| Dialog over quick access (close game, power menu, controller lost, critical battery) | Back to quick access: one level | [Exceptions to quick access](#exceptions-to-quick-access) |
| Launching (B from the spinner on, with the hint "Cancel") | Cancel the launch; the screen that launched it returns, the tile focused | Quick access over that screen; the launch continues, and when the game maps the menu stays open over it, gaining the game's entries ([Events of a node](#navigation-stack)) |
| Quick access | Close it | Close it (same) |
| First boot, installer | The previous step ([Navigation stack](#navigation-stack)) | Quick access; its entries are Volume, Screen (with `screen-choice`), Brightness and Power |
| Import | The screen that opened Import (Add, Transfers or Settings; Home, after first boot); a copy continues | Quick access |
| Update, every state | The screen that opened the update; a job in progress continues | Quick access |

Quick access has no entry that leads home: HOME does, from the menu as from everywhere. During a launch no game is open yet, so the menu over the launching screen has the entries Volume, Screen (with `screen-choice`), Brightness, Sleep (where sleep is available) and Power; it gains the game's entries when the game maps. During first boot and in the installer the menu has the entries Volume, Screen (with `screen-choice`), Brightness and Power, and its power menu has no Sleep ([lifecycle.md](lifecycle.md#first-boot), [lifecycle.md](lifecycle.md#installation)). While a write is in progress the menu has no Sleep or Power entry ([System events](#system-events)).

### HOME

A press of HOME, acting on its release, has one effect wherever the shell shows Home's stack: it goes to Home, with the fresh focus on the recent row.

- **From a screen, a panel, a dialog or quick access**, the stack clears ([Clearing](#navigation-stack)): every layer closes without acting, and an import copy goes on in the background as it does when the player leaves the screen.
- **From a game**, under quick access or not, the game pauses and stays suspended: Home shows with it first and focused.
- **On Home itself**, with nothing over it and whichever row is focused, focus goes to the first slot of the recent row, with boundary feedback when it is there already. HOME never resumes a game: A on its tile does.
- **During a launch**, before or after the spinner, HOME never disturbs the launch: it asks for the game to stay behind Home. The screen and the focus do not change; when the game maps it pauses at once and stays suspended, Home shows with its tile first and focused, and the game never comes to the front. A second HOME changes nothing. With a layer over the launch, HOME closes the layers and makes the request. A launch that ends otherwise (cancelled, failed, sleep) drops it.

First boot and the installer have no Home, so HOME does nothing there and their nodes have no `home` rule; quick access opens as everywhere.

### Exceptions to B

B does nothing in these places, and no hint shows for it. Each is listed here once, by its node in [navigation.toml](navigation.toml).

| Where | Reason |
|---|---|
| `Home Recent` | The recent row is the root of the stack: there is nothing to go back to, and boundary feedback plays. The system row and the profile button are not exceptions: there B moves focus to the recent row, with the hint "Back" ([Within a screen](#within-a-screen)) |
| `First boot: Language`, `Installer: Language` | The first step of the flow: no previous step exists. Every later step has B, even where boot starts the flow on it ([Navigation stack](#navigation-stack)) |
| `Launching` (before the spinner) | A stray press must not cancel a quick launch, which takes under a second. After the spinner shows, B cancels |
| `Quick access`, `Power menu`, `Battery critical`, `Factory reset (confirm)`, `Failure (confirm)`, `Installer: No drive`, `Installer: Failed`, `Update (ready)`, while a request is pending | A request cannot be withdrawn, so the node waits for the answer (it has a `request` action, [Power requests](#system-events)). `Failure` and `Installer: Done` send one too, and B does nothing there anyway |
| `Playing` | The game receives B |
| `Boot`, `Shutting down` | Nothing acts on the boot scene; presses are not queued |
| `Installer: Installing` | Writing is never interrupted by a press |
| `Installer: Done` | The installation is complete and the only forward action is Power off, which B must never trigger |
| `Failure`, `No session` | The recovery client has no previous place (its confirmation dialog is closed with B); with no session, only the power key is read |
| `No-controller state` | It closes by itself when a controller or a keyboard connects, or at the first press of a gamepad it paired, which is swallowed |
| `Idle`, `Asleep` | Any input wakes the screen and is swallowed |

### Exceptions to HOME

[HOME](#home) goes to Home everywhere in the shell except in these places. Each is listed here once, by its node in [navigation.toml](navigation.toml). Before and after the shell (`Boot`, `Shutting down`, the recovery client, sleep), and in first boot and the installer, there is no Home to go to.

| Where | HOME |
|---|---|
| `Launching`, `Launching (spinner)` | Asks for the game to stay behind Home once it maps (`home = "launch"`, [HOME](#home)) |
| `Idle` | Nothing: any input wakes the screen and is swallowed |
| `No-controller state` | Nothing: no input device exists to press HOME |
| `Quick access`, `Power menu`, `Battery critical`, `Factory reset (confirm)`, `Update (ready)`, while a request is pending | Nothing: HOME waits with B for logind's answer (the node has a `request` action, [Power requests](#system-events)) |

### Exceptions to quick access

A hold of HOME, or `quick`, opens quick access everywhere except in these places, first boot and the installer included. Each is listed here once, by its node in [navigation.toml](navigation.toml).

| Where | HOME held, or `quick` |
|---|---|
| `Boot`, `Shutting down`, `Failure`, `Failure (confirm)`, `No session` | Nothing: no shell is on screen to draw a menu, or the recovery client has none |
| `Idle`, `Asleep` | Nothing: any input wakes the screen and is swallowed |
| `No-controller state` | Nothing: no input device exists to press HOME |
| `Confirm (close)`, `Change disc`, `Power menu`, `Controller lost`, `Battery critical` | Over quick access: closes the dialog and the menu together (`close-all`); the game or the screen under the menu takes the buttons back. Opened without quick access under it, it closes the dialog and acts as it does on the node under it (`menu_else`): quick access opens in its place, and a dialog of the same kind under it closes too. So no dialog, and no second power menu, stays under the menu |
| `Quick access`, `Factory reset (confirm)`, `Installer: No drive`, `Installer: Done`, `Installer: Failed`, `Update (ready)`, while a request is pending | Nothing: it waits with B for the answer (the node has a `request` action, [Power requests](#system-events)), so no menu opens over a request in flight. The same holds for the power menu and the critical battery dialog above |
| `Editing (date/time field)` | Ends editing and keeps the previous value, then opens quick access over the page (`menu = "replace"`), so the menu never opens over a half-edited field |
## Navigation graph

[navigation.toml](navigation.toml) is the machine-readable form of this model: every screen, step of a flow and layer of [inventory.md](inventory.md) is a node, with its entry focus rules, its way back, its HOME and quick access rules and its actions, and every system event is a global event. CI checks the file (see below), and the shell's tests walk the shell's states against the graph (`crates/hearth-shell/src/state/conformance.rs`): every state the shell reaches is a node, every A, B, HOME, hold of HOME and system event leads where the graph says, and focus lands on the node's entry rule. Nodes the shell does not implement yet are not walked. The tooling is Python, and the shell's tests check the shell against the graph, not re-implement the invariants ([ADR 0025](../adr/0025-navigation-graph-tooling.md)). When the table of [States and transitions](experience.md#states-and-transitions) and the graph differ, the difference is a defect.

The file is the output of [tools/navigation/gen.py](../../tools/navigation/gen.py), which declares the graph: edit the generator, not the file. [tools/navigation/check.py](../../tools/navigation/check.py) checks the file against this schema and the invariants below, and rejects any key or value that the schema does not document. CI checks the graph with both, as [AGENTS.md](../../AGENTS.md#verification) has them (`-B` leaves no bytecode cache in the tree):

```sh
python3 -B tools/navigation/check.py docs/design/navigation.toml
python3 -B tools/navigation/gen.py <file> && diff -u docs/design/navigation.toml <file>   # the graph is up to date
```

### Schema

A file has one `[meta]` table, any number of `[[global_event]]` tables and any number of `[[node]]` tables, each with any number of `[[node.action]]` tables. Every key of the tables below is optional unless marked required.

`[meta]`, every key required:

| Key | Content |
|---|---|
| `version` | The schema version: `18` |
| `root` | Id of the root node (Home) |
| `start` | Id of the node the system starts in (Boot) |
| `quick_access` | Id of the quick access node |
| `playing` | Id of the node where a game is in the foreground (Playing) |
| `over_game` | Ids of the nodes that leave the screen to the game: Playing, and the keyboard over a program |
| `writes` | Ids of the nodes shown while a write is in progress: installing, applying an update, copying an import ([Writes in progress](#system-events)) |
| `sections` | The names of the Settings sections ([content.md](content.md#settings)), which no `on` label takes |

`[[global_event]]`: a [system event](#system-events).

| Key | Content |
|---|---|
| `event` | Required. The event's name, lowercase words joined by hyphens (`power-key-short`); one event may have several tables, told apart by `phases` and `when` ([invariant 11](#invariants)) |
| `phases` | Required. The phases where it applies: `shell`, `first-boot`, `installer`. It applies to every node that can appear in one of them, where its `when` can hold, except overlays, its own target, a node with an `event:` action of the same name where that action's `when` holds, and a node whose `admits` does not name an event that opens a layer or a screen ([System events](#system-events)) |
| `when` | A condition, see below; absent when the event always applies |
| `target` | The node it opens; absent when the event only has an effect (the power key requesting sleep) |
| `over` | With a target: `current` (default: over the current screen or layer) or `quick-access-if-playing` (over quick access, mapped first, when the node is one of `over_game`; otherwise over the current screen or layer). Over a node with `ended_by_events`, the node closes first and the event opens over the node under it |
| `closes_layers` | With a target: `true` when the event closes the layers first, as the action key of the same name |
| `effect` | What else it does. At least one of `target` and `effect` is present |

`[[node]]`

| Key | Content |
|---|---|
| `id` | Required. The state name of [experience.md](experience.md#states-and-transitions) (`Home Recent`, `Confirm (close)`), or a new name in the same style: `Flow: step` for the states of a flow |
| `kind` | Required. `screen`, `layer` (a panel, a dialog, the no-controller layer, a field being edited), `step` (a state of a flow) or `overlay` (a notice, the level indicator, the companion: never on the stack, no input, [Layers](#layers)). An overlay has only the keys `id`, `kind`, `template`, `phase`, `trigger`, `event` (both required), `spec`, `entry` and its actions: the events that withdraw it, without a target |
| `template` | `T1` to `T9` ([templates.md](templates.md)), or `boot` (boot scene), `recovery` (the recovery client), `plymouth` (the last-resort sentence), `layer` (a layer of [templates.md](templates.md#layers)), `none` (a full-screen game, idle or sleep: no shell template). Absent when the node is drawn in the screen it belongs to (a launch, a field being edited) |
| `phase` | A phase or a list of phases in which the node can appear: `shell` (default), `first-boot`, `installer`, `boot`, `sleep`, `shutdown` or `failure` ([Phases](#system-events)). A node of several phases takes the current one |
| `trigger` | `action` (default: opened by an action of another node) or `event` (opened by a system event) |
| `event` | Present with `trigger = "event"`: the event that opens the node, a global event's name or a description |
| `entry.fresh`, `entry.return` | Required. Focus rules, see below |
| `back` | Required except on an overlay. The effect of B, never a node id: `pop`, `previous-step`, `flow-opener` or `none`, see below |
| `back_reason` | Required when `back` is `none` |
| `back_hint` | Label of the B hint; `Back` when absent. It also labels the B of `back_inner` |
| `back_inner` | Where B moves focus inside the screen before it leaves, or what it does before it closes |
| `home` | Required on a node that can appear in the `shell` phase, except on an overlay, and absent elsewhere. The effect of a press of HOME in that phase ([HOME](#home)): `clear` (clears the stack to Home, pausing a game in the foreground; over a launch, only the layers over it close, and the launch takes the request), `launch` (a launch: asks for the game to stay behind Home; leaving the launch otherwise than by `game-mapped` drops it) or `none` |
| `menu` | Required except on an overlay. The effect of a hold of HOME and of `quick`: `open` (opens quick access over this node), `close` (quick access itself: closes it), `close-all` (a dialog over quick access: closes the dialog and the menu together, [Exceptions to quick access](#exceptions-to-quick-access)), `replace` (closes this node, then opens quick access over the node under it: a field being edited) or `none` |
| `menu_else` | `open`, on a `close-all` node that is also opened without quick access under it: there the dialog closes and quick access acts as on the node under it ([Exceptions to quick access](#exceptions-to-quick-access)) |
| `home_reason` | Why HOME acts as it does, or why it is hinted. Required when `home` or `menu` is `none`, and with `menu_hint` |
| `menu_hint` | Label of a HOME hint, without the glyph (`Hold for menu` for "HOME Hold for menu"), on at most one node (the controller test, [Button grammar](#button-grammar)) |
| `editing` | `true` on a field being edited: A reads "Keep", up and down "Adjust", B "Cancel" |
| `ended_by_events` | `true` on a node that a global event with a target that is not an overlay ends: the node closes first and the event opens over the node under it (a field being edited, the idle state; [System events](#system-events)) |
| `slots` | `true` on a node whose row holds empty slots (Home's recent row): an `A`, `option` or `Y` action there names its element with `on`, since an empty slot accepts none |
| `ends_with_game` | `true` on a dialog about the open game (the close, switch and switch profile dialogs, the discs of the game, controller lost): when that game ends without the player asking, in the foreground or suspended, the dialog closes without acting, before the event applies to the rest of the stack ([End of a game](#end-of-a-game)). It is set on exactly the layers that open only while a game is open |
| `admits` | The only global events that open a layer or a screen over this node (the no-controller state); absent when every event of its phases does |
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
| `button` | Required. `A`, `Y`, `option`, `L1`, `R1`, `L2`, `R2`, `left-right`, `up-down` or `event:<name>` for a transition the system causes (lowercase words joined by hyphens), whose node target replaces this node on the stack under the layers that stay ([Events of a node](#navigation-stack)). B is the node's `back`, HOME its `home` and `menu` |
| `on` | The focused element the action needs, as `kind` or `kind:name`, `kind` one of `game`, `tile`, `slot`, `button`, `entry`, `row`, `key`; absent when any focus accepts it. A `kind` alone accepts every element of that kind; `game` takes no name (the game's state is a condition). `slot` is an empty slot of Home's row: focusable, it takes no name and no action names it. `name` is the element's label, from a capital letter (`button:Go to home`, `row:Volume`), or, on a row, a role or a list family. Roles: `value` (a value that left and right change), `toggle` (a row that A switches), `section` (a section of the Settings navigation column), `field` (an editable value field), `choice` (a row of a single choice in a panel, or an element of one laid out in a row or a grid: a profile, a picture). List families, one row per item: `controller`, `controller-button` (the buttons of the player's controller), `disk` (a drive that can be erased to keep games), `drive`, `games-drive` (one that keeps games), `game`, `game-button` (the buttons of a game's own console), `save`, `language`, `region`, `city`, `component`, `size`, `output`, `network`, the devices of the pairing list, `device-with-display`, `keyboard`, `gamepad`, `audio-device` (paired headphones and speakers, which pair without a question), `transfer` (the import in the list of transfers), `download` (any other entry of that list), `recipe`, `file` (what the player supplies for a recipe) and `supply` (what can be supplied for it) |
| `when` | A condition, see below; absent when the action is always available |
| `target` | The node the action leads to: an id; `pop`, `flow-opener` (as for `back`); `pop-to:<id>`, or several ids joined by `\|` (pops until one of these nodes is on top; it takes focus by its return rule); `pop-layers` (a layer: pops every layer, and the screen under them takes focus by its return rule); or `first-incomplete-step:<flow>` (the state that opens the first step of the flow not completed: a state of step 1, or one that a state of the step before leads to) |
| `clears_stack` | `true` when the action clears the stack to Home before it opens its target (quick access > Home, Go to home, Import games after first boot, a profile chosen in Profiles, a game that comes to the foreground), so Home, not the node it leaves, is the opener of the target |
| `closes_layers` | `true` when the action closes this layer and the layers under it before it opens its target, so the screen under them is the opener of the target. On an `event:` action, the node is replaced and every layer above and under it closes, as for sleep; no layer stays |
| `effect` | What the action does when it leads nowhere, or in addition to the target. At least one of `target` and `effect` is present |
| `on_return` | `true` on an `event:` action that fires only when the node is on top again after a node above it closes (a return-time event), so the node has an action that opens a node above it |
| `request` | `sleep`, `power-off`, `restart` or `reset`: the action asks the system for it, `reset` through systemd and the others through logind ([Power requests](#system-events)). Its node holds B, HOME and quick access while the request is pending, with no hint || `hint` | Required. The label shown for the action, or an empty string when the action has no hint. L2 and R2 may share a label ("Page") and count once |
| `hint_in` | `header` when the screen draws the hint in its own control instead of the hint bar |

Conditions, the values of `when`: one condition or several joined by ", " (all hold), each possibly preceded by `not `.

| Condition | Holds when |
|---|---|
| `first-boot`, `installer` | The system is in that phase |
| `no-controller` | Nothing drives the interface: no gamepad and no keyboard, nor a touch screen where a finger is enough ([feedback.md](feedback.md#no-controller)) |
| `critical-battery-open` | The [critical battery](feedback.md#critical-battery) dialog is open, whatever covers it |
| `write-in-progress` | A write is in progress ([System events](#system-events)) |
| `sleep-available` | logind's `CanSuspend` answers `yes` and the system is in the shell phase |
| `quick-access-open` | Quick access is open |
| `launching` | A launch is in progress: the launching screen is on the stack |
| `game-open` | A game is open, playing or suspended |
| `game-closing` | The game of the focused tile, row, panel or page (on a page about no game, any game) is being closed, by the player or by the shell: its unit has not ended ([End of a game](#end-of-a-game)). It is then neither open nor suspended |
| `game-in-front` | A game is in the foreground, alone or under the layers on the stack |
| `game-suspended` | The game of the focused tile, row, panel or page is the suspended one |
| `other-game-suspended` | Another game than that one is suspended |
| `playing` | The node is Playing: a game is in the foreground, with nothing over it |
| `several-discs` | The open game comes on several discs |
| `takes-keyboard` | The open game is a PC game, or comes from a recipe: it reads a keyboard |
| `asks-for-keyboard` | It is an app whose recipe says that it opens the on-screen keyboard itself |
| `program-keyboard-open` | The on-screen keyboard is open over it ([keyboard.md](keyboard.md#over-a-program)) |
| `disc-in-drive` | The disc of the focused row is in the drive of the game's console, or going in, and the last change did not fail |
| `two-screens-one-output` | Both screens of the open two-screen game share one output |
| `backlight` | An enabled built-in panel has a backlight |
| `battery-low` | The battery is under the action's threshold and not charging |
| `several-drives` | More than one drive is offered: internal drives in the installer, USB drives in Import (after a removal, the drives left) |
| `section-has-focusable-row` | The focused section of the Settings navigation column has a focusable row |
| `drive-mounted` | A USB drive is mounted (udisks2) |
| `no-internal-drive` | No internal drive is large enough to install on |
| `chosen-drive-gone` | The internal drive chosen in the installer is no longer connected |
| `drive-with-games` | A connected USB drive holds games to import; it implies `drive-mounted` |
| `read-drive-mounted` | The drive that the node's state reads is mounted |
| `read-drive` | The drive that a drive-removed event removes is the one that the node's state reads (the drive scanned, copied from, installed from or updated from) |
| `copy-running` | An import is copying |
| `transfers-listed` | The list of transfers holds one: an import that copies, or a download |
| `downloads-listed` | The list of transfers holds one other than an import |
| `download-pausable` | The focused transfer comes over a network, and can be paused and resumed |
| `download-paused` | The player paused the focused transfer |
| `download-needs-player` | The focused transfer waits for other files or for its drive |
| `download-asks` | The focused transfer waits for answers of the player, and its drive is connected |
| `download-not-installed` | The game of the focused transfer could not be installed without the player, and its drive is connected |
| `download-installing` | The game of the focused transfer is being installed, or about to show what it asks |
| `download-open` | The game of the focused transfer asks its questions, behind home |
| `recipe-connected` | The focused transfer needs other files, and a connected USB drive has its recipe |
| `download-failed` | The focused transfer failed, and can be tried again |
| `download-received` | Something of the focused transfer was received |
| `import-on-stack` | An Import state is on the stack |
| `selection-fits` | The games selected for import fit in the free space |
| `nothing-selected` | No game is selected for import |
| `read-network` | The update that the node's state offers comes from the network |
| `destinations-offered` | The focused game of the drive may go into a game of the console ([Which game it is for](content.md#which-game-it-is-for)) |
| `additions-listed` | Something was added to the game, or it has a previous version ([Updates and add-ons of a game](content.md#updates-and-add-ons-of-a-game)) |
| `previous-version` | The game has a previous version, and is neither open, closing nor changing |
| `games-found` | The drive that Import reads holds games, and not recipes alone |
| `recipes-found` | The drive that Import reads holds recipes |
| `recipe-installable` | Nothing keeps the program of the page from being installed ([The page of a recipe](content.md#the-page-of-a-recipe)) |
| `program-known` | The console has another version of the program of the page, or its saves |
| `files-asked` | The recipe of the page asks the player for files |
| `supplies-offered` | The drive or the console has what the focused row of the page of a recipe asks for |
| `update-found` | A connected USB drive holds an update for this console |
| `other-update` | Another connected USB drive than the one that goes holds an update for this console |
| `update-running` | An update is being applied |
| `update-ready` | An update is applied and waits for a restart |
| `update-stopped` | The last update stopped, and the player has not seen why yet |
| `toggled-on` | The focused toggle row is on |
| `focused-row-confirmed` | The focused row already shows "Responds" (the first boot's controller step) |
| `presser-focused` | The focused row is the row of the controller that pressed A (the first boot's controller step) |
| `long-list` | The list on screen is longer than one screen |
| `values-changed` | A value of the panel differs from its default (sort and filter); the game has a layout of its buttons of its own ([Buttons of a game](content.md#buttons-of-a-game)) |
| `no-games` | The console holds no game |
| `orphan-saves` | A save belongs to no game on the console (Settings > Storage > Saves without a game) |
| `game-runs` | The console has what the engine of the game needs, or does not know that it lacks it ([Games beyond the console](content.md#games-beyond-the-console)) |
| `own-storage-empty` | No game is on the console's own storage, whatever its [drives for games](content.md#games-drives) hold |
| `games-drive-known` | The console prepared a drive for games ([Games drives](content.md#games-drives)) |
| `games-drive-connected` | The drive whose page shows is connected |
| `games-drive-used` | The drive whose page shows holds games |
| `game-drive-away` | The game is on a drive that is not connected |
| `disk-to-prepare` | A drive that keeps no game of this console can be erased to keep some |
| `buttons-placed` | The game's buttons can be moved ([Buttons of a game](content.md#buttons-of-a-game)) |
| `more-than-row` | The console holds more games than the recent row shows ([Home](experience.md#home)) |
| `several-profiles` | The console has two profiles or more |
| `profiles-full` | The console has eight profiles or more, so none can be added |
| `profile-current` | The profile of the focused tile is the current one |
| `profile-in-game` | The profile of the page is the current one, and a game is starting, open or closing |
| `profile-waiting` | A profile was chosen and is not the current one yet ([Profiles](content.md#profiles)) |
| `request-pending` | A power request of this node, or of any node for a system event, waits for logind's answer: logind has neither refused it nor started it ([Power requests](#system-events)) |
| `screen-choice` | At least one external display is connected, the device has a built-in panel and its lid is not closed: the player can choose the display mode, which applies to the external display in use ([multi-screen.md](multi-screen.md#display-modes)) |
| `picture-moved` | A display change moved the picture to another display, and no Screen row or Screen arrangement choice made it ([multi-screen.md](multi-screen.md#hotplug)) |
| `connecting` | A device of the pairing list is connecting ([feedback.md](feedback.md#bluetooth-pairing)) |
| `bluetooth-adapter` | The console has a Bluetooth adapter |
| `bluetooth-off` | Airplane mode keeps Bluetooth off ([Airplane mode](content.md#airplane-mode)) |
| `pairs-headphones` | The pairing page is open from Sound |
| `headphones-listed` | Bluetooth is on and headphones or a speaker are paired |
| `controllers-listed` | A controller is connected, or Bluetooth is on and a controller or a keyboard is paired |
| `several-controllers` | Two controllers or more are connected |
| `controller-connected` | The controller of the page is connected |
| `device-paired` | The device of the page is paired, and Bluetooth is on |
| `airplane-mode-offered` | The console has a battery and a radio, it is installed and its first boot is done ([Airplane mode](content.md#airplane-mode)) |
| `wifi-adapter` | The console has a Wi-Fi adapter |
| `network-port` | The console has a port for a network cable |
| `wifi-on` | Wi-Fi is turned on |
| `switch-blocked` | The focused toggle row cannot be switched: a switch of the device keeps it off ([The network list](content.md#the-network-list)), or the controller in use needs Bluetooth ([Airplane mode](content.md#airplane-mode)) |
| `network-usable` | The console can join the network of the focused row: it needs no user account and its protection is not too old |
| `network-known` | The network of the focused row was joined before |
| `network-secured` | The network of the focused row asks for a password |
| `network-connected` | The console is connected to the network of the page |
| `network-name-missing` | The name typed in "Other network" was not found |
| `text-for-network` | The text entry asks for the password or the name of a network |
| `network-time` | The console is connected and its clock follows the network's time ([content.md](content.md#language-and-region)) |

Focus rules. Values of `entry.fresh`:

| Value | Meaning |
|---|---|
| `first` | The first focusable element, or the first tile of the container the screen starts in |
| `fixed:<element>` | Always that element, whatever the history; the element is written as an `on` value of [`[[node.action]]`](#schema). On a launch, `fixed:game` is the launched game's tile |
| `current-value` | The row or option that holds the current value (in "Who's playing?", the profile chosen while a change of profile waits, otherwise the current one); in a flow state, the single-choice marker: `entry.return` is `current-value` exactly then |
| `safe-choice` | The choice that destroys nothing, does not power off and pairs or forgets no device ([Focus on entry](#focus-on-entry)): Cancel, Keep; Sleep in the critical battery dialog, or Close or Keep playing where Power off replaces Sleep |
| `primary-action` | The step's primary button |
| `usb-drive-if-new-games` | The row "USB drive" while a drive holds new games and none is being copied from, otherwise the first element |
| `none` | Nothing is focusable |

Values of `entry.return`, the focus when the node shows again after a node above it closes. Idle changes nothing underneath: when it closes on an input, focus is where it was, whatever the value.

| Value | Meaning |
|---|---|
| `opener` | The element that opened the node above, or that led on from this step; when quick access or an event opened the node above, the element that had focus. When that element was removed (a game deleted), [stable focus](#navigation-stack) applies. After `clears_stack`, and where nothing was stored (a step not shown in this boot), the fresh rule applies |
| `current-value` | The row that holds the current value (a single-choice page or step) |
| `stable-id` | The element that had focus, by id: a node that quick access or an event opens over, or whose stored focus an action sets (a pairing sets the new device's row). If that element is gone, stable focus applies |
| `fresh` | The fresh rule again: a node with nothing focusable or a fixed focus |
| `none` | The node is never returned to: neither quick access nor a global event that gives the place back opens over it, and no action does (an overlay, the boot and shutdown scenes, sleep and the idle state, the recovery dialog, a flow state replaced on the stack, a field being edited) |
### Invariants

The checker checks these on the file in CI; the shell's tests check that the shell's states and transitions match the graph, so the invariants hold for the shell ([ADR 0025](../adr/0025-navigation-graph-tooling.md)).

1. **Reachability.** Every node that can appear in the `shell` phase is reachable from the root by actions (`first-incomplete-step:<flow>` reaching each state it resolves to), a hold of HOME (from every node whose `menu` is `open` or `replace`, or whose `menu_else` is `open`) and global events with a target (from every node they apply to). Every other node is reachable from `start`. A node with `trigger = "event"` names its event and is the target of a global event or of an event action.
2. **Targets exist.** Every `target` that is not a keyword names a node, and every id of a `pop-to` names a node under this one on the stack: each one, not only one of them.
3. **Back.** Every node but an overlay has a `back` from the values above, never a node id. `back = "none"` carries a `back_reason`. A node with an action that has a `request` holds B, HOME and quick access while it is pending. A node with a B way back, or a `back_inner`, has a B hint (`back_hint`, or `Back`). `previous-step` and `flow-opener` are used only inside a flow, and `previous-step` never in the shell; `previous-step` is a `back` value only, never an action `target`, while `flow-opener` is also an action `target`.
4. **Back chain.** Following `back` from a node ends in the root or in a node whose `back` is `none`. `pop` resolves to each node that can open it: the nodes with an action targeting it, other than event actions; Home for a `clears_stack` action and the screens under the layers for a `closes_layers` action, event actions included; for a global event's target, every node the event applies to (quick access for those of `over_game` when `over` is `quick-access-if-playing`), or, when it has `closes_layers`, what closing their layers leaves; for quick access, every node whose `menu` is `open`, and, for a node whose `menu_else` is `open`, the place where a hold at the node under it opens the menu; for the target of any other `event:` action, the openers of the node it replaces, or, with `closes_layers`, what closing the layers under that node leaves; none for `start`: a restart leaves nothing under it. Quick access and the nodes of global events that sit over a node, or over a page or layer it opened, stay over the place its `event:` action leaves (the target, or the place a `pop`, `pop-to` or `flow-opener` shows), with quick access between them and Playing; a return-time event and an event with `closes_layers` leave nothing over it ([Events of a node](#navigation-stack)). A hold of HOME at a node whose `menu` is `replace`, and an event at a node with `ended_by_events`, open over that node's openers instead, and an event that shows an overlay opens over nothing. `previous-step` resolves as defined above, `flow-opener` to the openers of the members of the flow outside it. A node of another phase ends in a node whose `back` is `none`.
5. **Return to Home.** Every node that can appear in the `shell` phase but an overlay, global events included, either reaches Home by B, or its chain ends in a node whose `back` is `none` that HOME leaves (`home` is `clear`), in one that its own events leave by a target (Launching, Idle, the no-controller state), or in the root of a flow of another phase, which follows its own rule (HOME does nothing there). A node of the `shell` phase whose `home` is `none` or `launch` has an event action with a target that leaves it. The `home` of quick access is `clear`.
6. **HOME.** Exactly the nodes that can appear in the `shell` phase, overlays aside, have a `home`: `launch` on exactly the nodes with an `event:game-mapped` action, otherwise `clear` or `none`. Every node but an overlay has a `menu`: `open`, `close` (quick access node only), `close-all`, `replace` or `none`. `none` carries a `home_reason`. `menu_else` appears only on `close-all` nodes and is `open`. `menu_hint` appears on at most one node, with a `home_reason`. Every id of `[meta]` names a node.
7. **Actions.** Every action has `button`, a `hint` key and at least one of `target` and `effect`. No action has the button `B`: B is the node's `back`. `A`, `Y` and `option` actions have a non-empty `hint`, except the opener button of a panel closing it (`Y` or `option` with `target = "pop"` on a layer), which B's hint covers; a hint exists only on an action that is not an event. `clears_stack` and `closes_layers` go with a node target, `pop-layers` is a target of a layer only, and `first-incomplete-step:<flow>` resolves to at least one state. No two actions that are not events have the same button and accept a common element under conditions that can both hold: two `on` values accept a common element when they are equal, when one is absent, or when one is the kind alone of the other (`row` and `row:toggle`); two conditions can both hold unless one negates a condition that the other requires. No action is on `slot`, and on a node with `slots = true`, no `A`, `option` or `Y` action lacks `on`, since an empty slot accepts none. No `on` label is the name of a Settings section (`meta.sections`), so a row never reads as a section.
8. **Hints.** For each focused element and each combination of the conditions of its actions, the distinct labels of the actions that accept it, the B hint and the `menu_hint` number at most three, not counting those drawn with `hint_in`. A reads a label of [Hints by role](#hints-by-role) for its `on` value, or for the kind alone when the value has no line there; where the label follows the element's state (a game: Play or Resume by `game-suspended`; a toggle row: its verb pair by `toggled-on`; a controller row, on a node that names the condition: Check or Choose by `focused-row-confirmed`), each A action names that condition, reads the first label of a pair when it does not hold and the second when it holds, and the other label of the pair is present. `left-right` and `up-down` read "Adjust" or nothing. On a node with `editing = true`, A reads "Keep", `up-down` "Adjust" and `back_hint` is "Cancel".
9. **Entry rules.** Every node has `entry.fresh` and `entry.return` with values from the tables above. A node that quick access, or a global event whose target gives the place back (by B or by an event that pops it), opens or stays over (invariant 4) is returned to, so its `entry.return` is not `none`; the layers that such an event closes first are not. A flow state returns by `opener`, or by `current-value` exactly when its `entry.fresh` is `current-value` (a single choice).10. **Flows.** A node has a `flow` exactly when its `kind` is `step`. The step numbers of a flow run from 1 without a gap, and `previous-step` resolves to at least one state.
11. **Global events.** Every global event names phases, and a target or an effect; `over` and `closes_layers` go with a target. Every node it opens either has a B way back or declares the event that closes it (an `event:` action with a target). Two tables of one event that share a phase have `when`s that cannot both hold. An overlay has at least one action, and its actions are events without a target: the events that withdraw it. Only an event shows an overlay, and it ends nothing: no `closes_layers` or `clears_stack`, and a node with `ended_by_events` stays. Every event that a node `admits` is a global event that opens a layer or a screen. A return-time event is on a node with an action that opens a node above it. `ends_with_game` is on exactly the layers that B closes and whose every opening action or event names in its own `when` a condition on an open game (`game-open`, `game-in-front`, `game-suspended`, `other-game-suspended`, `playing`).
12. **Exceptions are listed once.** The tables [Exceptions to B](#exceptions-to-b), [Exceptions to HOME](#exceptions-to-home) and [Exceptions to quick access](#exceptions-to-quick-access) name, in backticks, exactly the nodes whose `back` is `none`, those with a `home` other than `clear`, and those whose `menu` is `none`, `close-all` or `replace`; each also names the nodes that it covers and that have an action with a `request`. The checker derives the three lists from the nodes.
13. **Schema.** Every key and every value of the file is documented in this schema, and every required key is present; anything else is a defect. Each key has its type: `version` and `step` are numbers, and a boolean is not a number; `editing`, `ended_by_events`, `slots`, `ends_with_game`, `clears_stack`, `closes_layers` and `on_return` are `true`; `phases`, `admits`, `over_game`, `writes` and `sections` are lists of strings, and no list is empty; `phase` is a string or a list of strings; every other key that is not a table is a string. No string is empty, in a list or not, except a `hint`, where the empty string means no hint; no condition of a `when` is empty. The list families of the `on` key are those the checker knows, and each is used.
