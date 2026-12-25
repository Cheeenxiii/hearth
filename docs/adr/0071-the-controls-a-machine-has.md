# 0071: The controls of a machine come from a sheet of data

Status: accepted (2026-12-25), not built. Amends [0034](0034-button-layouts-of-games.md): back buttons, and the controls the page shows.

## Context
The page that changes the [buttons of a game](../design/content.md#buttons-of-a-game) knows three controllers, by the labels on their face buttons, and gives each the same twelve buttons. Machines differ more than that: a Steam Deck has four buttons on its back and two trackpads, a handheld with an Allwinner H700 may have no sticks. The page would offer a player a button they do not have and leave out some they do.

It also needs a picture of each. Hearth draws no art of its own, and a search on 2026-12-25 found no drawing under a free licence that shows every control of a Steam Deck, nor any of an H700 handheld (Wikimedia Commons could not be searched). Kenney Input Prompts, already in Hearth, has the marks of the Steam Deck's buttons, and the machine itself only as a small pictogram without its sticks.

## Decision
**A free drawing when there is one, otherwise simple shapes**, as the project owner chose. The Xbox, PlayStation and Joy-Con drawings stay. Any other machine is shown by rounded rectangles, circles and bars, at the places of its controls, with no logo and no imitation of its case. A free drawing found later replaces the shapes.

**A sheet describes the machine, and no code names it.**
- `HEARTH_CONTROLLER_SHEET`, a udev property set through hwdb beside `HEARTH_BUTTON_LABELS` ([0012](0012-shell-protocol-input-and-outputs.md)), names the sheet of a controller. Without it, the labels choose one of the three drawings.
- The compositor passes the name on in `hearth_shell_v1`, for the controller whose labels it announces.
- The shell reads `/usr/share/hearth/controllers/<name>.toml`: the controls there are, what is printed on each, their places in millimetres, and the order of their callouts. The screen may be narrower than it is, to leave room for the controls. A sheet that is missing or cannot be read counts as no property.

A new machine is one sheet and one line of hwdb.

**The page offers what the sheet lists**, and the directions. Trackpads and system buttons are drawn, never offered.

**A back button does what another button does, and takes nothing from it.** No console has buttons like `L4`, `R4`, `L5` and `R5`, so an engine places nothing on them, and they do nothing in its games until the player chooses. The choice is kept for the game apart from its layout, and holds under any of them. In `set_game_buttons`, the four follow the twelve. One without a choice gets no mapping, so 0034 still loads no profile while nothing moves: it stays as InputPlumber's virtual gamepad has it, and Hearth's game host does not read it. InputPlumber names them `LeftPaddle1`, `RightPaddle1`, `LeftPaddle2` and `RightPaddle2` (read in its source, not tried on a Steam Deck).

## Alternatives rejected
- **Only free drawings, and no picture without one**: buttons on the back are the hardest to find by name alone.
- **A back button trades places with the one it copies**, as two front buttons do: the layout holds for every controller with the same labels, so a player who takes another controller, without back buttons, would lose a button of the game.
- **Reading the controls from the kernel**: a device tells which codes it can send, not where the buttons are nor what is printed on them, and InputPlumber hides it behind a virtual gamepad.
- **A family of labels for each machine**: the labels also say how a game's buttons match and which button confirms, which a Steam Deck shares with an Xbox controller.

## Consequences
- The places in a sheet are estimates from public pictures and dimensions, enough to recognise a control.
- Button hints elsewhere follow the labels, so a Steam Deck still shows "LB" there where its button says "L1".
- A game whose engine places no buttons, PC games among them, has no such page: back buttons are there what the virtual gamepad makes of them, which a PC game may know.
- Level 1 reads every sheet of the image and checks that its glyphs exist, that every control has a callout and that no two callouts share one. Whether the shapes are recognised needs a person with the machine.

## What would change it
- InputPlumber describing the controls of a controller and their places.
- A console whose own controller has back buttons.
