# Screen templates

Every screen of the shell is an instance of one of seven templates, and every transient element is one of three layers. A new screen picks a template; it does not invent a layout. A screen that fits no template is a design change: add or change a template here first, and every screen that uses it changes with it.

Regions are given in design units (see [design-system.md](design-system.md#units-and-scaling)). `W` is the window width in units.

## Frame

Shared by templates 1 to 4.

| Region | Geometry | Content |
|---|---|---|
| Status bar | `marginX` from both sides, `marginTop` from the top, `statusBarHeight` high | Left: the screen's title (title type) on templates that have one (T2 Grid, T3 List), otherwise the controllers (T1 Shelf, T4 Stage, and T6 Dialog over those). Right: battery (hidden without one) and time. Nothing else. |
| Content | between the status bar and the hint bar | The template's regions |
| Hint bar | right-aligned at `marginX`, `marginBottom` from the bottom | At most three hints, primary action rightmost |

## Templates

| No. | Template | Regions | Used by |
|---|---|---|---|
| T1 | Shelf | Frame; hero (display title with one context line under it, left-aligned at `marginX`, bottom `space4` above the focused tile; content in [experience.md](experience.md#home)); shelf row; system row (round buttons, centred). Anchored from the bottom. | Home |
| T2 | Grid | Frame; tab bar (L, R glyphs at its ends) at the top of the content; screen action at the right of the tab bar with its glyph; grid, columns as many as fit; scrollbar at the right edge. | Library; any future collection |
| T3 | List | Frame; navigation column (`settingsNavWidth`), divider, content column: an optional header line (art and title for game details; a ProgressBar summary for storage), an optional glyph strip (the controller test's wrapping line of ButtonGlyphs), then rows grouped under [SectionHeader](design-system.md#components)s; description of the focused row under the list. | Settings and every settings page, controller test, storage, game details |
| T4 | Stage | Frame; left half: display title and body text, left-aligned; right half: one control group (a list, rows, buttons or a progress bar); [StepDots](design-system.md#components) at the bottom left when the screen is a step of a sequence (never in the status bar). | First boot, empty states, import, update, factory reset, full-screen errors |
| T5 | Panel | Full-height side panel (`overlayPanelWidth`) from the left over the current screen: header block, list, footer. The HOME menu is always a toplevel of the `overlay` role, so the compositor dims every output under it, game or not, and the shell draws no scrim for it; the panels the shell opens inside its own screen (game options, sort and filter) lie over `scrim`. The screen's own hints are hidden; the panel's hints sit at the bottom right. | HOME menu, game options, sort and filter |
| T6 | Dialog | Centred card (`dialogWidth`) over `scrim`: optional art, title, optional subtitle, body, buttons right-aligned with the safe one first and focused. | Every confirmation; power menu |
| T7 | Companion | Whole secondary output; no focus, no status bar, no hints. | Secondary outputs |

One full-screen moment sits outside the frame because nothing else is on screen: the boot scene, whose layout is fixed in [lifecycle.md](lifecycle.md#boot). Launching a game is not one: it stays on home ([experience.md](experience.md#start-a-game)).

## Layers

| Layer | Placement | Takes focus |
|---|---|---|
| Notice | Top centre of the primary output, `marginTop`; stacks downward, at most three. When a T5 panel is open, centred on the area the panel does not cover | No |
| Level indicator | Top right of the primary output, `marginTop`: volume and brightness, hidden while the HOME menu is open. It sits over the status bar's right group, which hides under it | No |
| Scrim | Under dialogs, and under game options and sort and filter | — |

## Rules

- One template per screen; a screen never mixes two.
- A template's regions are filled with the components of [design-system.md](design-system.md#components) only.
- Centred elements are exactly the boot scene, the failure screen and the T1 system row; everything else is start-aligned (right-aligned in right-to-left languages). Dialogs and notices sit at the centre of the output, with start-aligned text.
- Unavailable list rows are hidden. Only a button may be disabled: its label is in `textDisabled` and a line in `textSecondary` beside or beneath it says why.
- Lists, grids and shelves never wrap focus; edges are the template's edges.
- The QML module implements each template as one component (`ShelfTemplate`, `GridTemplate`, `ListTemplate`, `StageTemplate`, `PanelTemplate`, `DialogTemplate`, `CompanionTemplate`) whose regions are properties the screen fills; templates hold geometry only, no logic.
