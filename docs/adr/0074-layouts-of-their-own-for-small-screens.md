# 0074: Small screens have layouts of their own

Status: accepted (2026-12-25). Amends the scaling of [design-system.md](../design/design-system.md#units-and-scaling).

## Context
Handhelds with a panel of 3 to 4 inches, 640x480 or 720x720, are among the machines that Hearth runs on. Every size followed the number of lines of the screen, so that a 480-line panel got the page of a television at the scale of 0.44: complete, and too small to read.

A page scaled until its text can be read has 810 x 608 units at 640x480 on 3.5 inches, where the templates were drawn for 1440 x 831 at least. Two columns do not fit in it, nor does a row of large tiles above a row of buttons. The project owner saw the large pages adjusted to this room, and refused them: the same elements have to be arranged for the size, as they are on electronic paper.

## Decision
- **The unit comes from the real size of a built-in panel.** It is never smaller, in millimetres, than on a 7-inch 1280x800 panel, for which the smallest text was chosen. The compositor says which display is built in, as for everything else that depends on it, and gives its size with the output; a screen that is not built in, or that gives none, keeps the scale of its lines, since it is watched from further away.
- **A page always has 800 x 600 units at least**, whatever the panel and the interface size: the layouts are written for that much. On the smallest panels, "Interface size" therefore changes little or nothing.
- **Under 1100 units wide or 700 high, a page has its small layout** ([Small screens](../design/templates.md#small-screens)): the same words, elements, colours and buttons, in regions of its own. `Metrics.narrow` tells it. A page changes only what does not fit, and one component draws both layouts wherever they have the same parts.
- **The focus follows the layout.** The state of the shell is told which one shows (`Input::Narrow`), because the options of a game and the buttons of quick access are on a line there, and the sections of Settings are tabs.
- **The test of the texts covers both**, at three small sizes and at five large ones.

## Alternatives rejected
- **The large layouts, made smaller or tightened.** Built and seen at the real size: the text is too small, or the rows take the whole height and no cover has room.
- **A second interface for small consoles.** Two shells would drift apart; every string, state and rule is common.
- **A layout chosen by model of machine.** The size and the number of lines are enough, and they hold for a machine that nobody described.

## Consequences
- A new screen of the shell is drawn at 640x480 as well, and its small layout is part of the template.
- A panel that gives a wrong size gets a wrong scale. Nothing corrects it: no such panel is known yet.
- The page of a game's buttons has no small layout yet: it comes with the drawings of each machine's controls.
