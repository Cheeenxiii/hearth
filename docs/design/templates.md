# Screen templates

Every screen of the shell is an instance of one of eight templates, and every transient element is one of four layers. A new screen picks a template; it does not invent a layout. A screen that fits no template is a design change: add or change a template here first, and every screen that uses it changes with it.

Regions are given in design units (see [design-system.md](design-system.md#units-and-scaling)). `W` is the window width in units.

## Frame

Shared by templates 1 to 4.

| Region | Geometry | Content |
|---|---|---|
| Status bar | `marginX` from both sides, `marginTop` from the top, `statusBarHeight` high | Left: the screen's title (title type) on templates that have one (T2 Grid, T3 List); on T4 Stage, and on a T6 Dialog over it, the controllers; nothing on T1 Shelf. Right, on Home only ([experience.md](experience.md#home)), left to right: Wi-Fi (only while connected by Wi-Fi, [feedback.md](feedback.md#network)), battery (hidden without one) and time. Nothing else; no date. |
| Content | between the status bar and the hint bar | The template's regions |
| Hint bar | right-aligned at `marginX`, `marginBottom` from the bottom | At most three hints, primary action rightmost |

## Templates

| No. | Template | Regions | Used by |
|---|---|---|---|
| T1 | Shelf | Frame; shelf row, with the small title of the focused tile above that tile, following the focus (content in [experience.md](experience.md#home)); system row (round buttons in one group centred horizontally, a `bgRaised` pill with padding `space3`); at the bottom left, at `marginX` and `marginBottom`, the connected controllers and, `space5` after them, the display-mode icon. Anchored from the bottom. | Home |
| T2 | Grid | Frame; tab bar (L, R glyphs at its ends) at the top of the content; screen action at the right of the tab bar, its glyph first, `hintGlyphGap` before the label; grid left-aligned at `marginX`, columns as many as fit between the margins, tiles widened to fill the row ([experience.md](experience.md#library)); the header (title, tabs, screen action) is opaque `bgBase` down to `space4` above the first row, then a `space4` fade; a [ScrollIndicator](design-system.md#components) when the grid overflows; the hint zone below `contentBottom` is opaque `bgBase`, with a `hintFade` fade above it. | Library; any future collection |
| T3 | List | Frame; navigation column (`settingsNavWidth`, entries with icons; its rows start `rowPadding` left of `marginX`, so the icons align on `marginX` with the title), a vertical divider from `contentTop` to `contentBottom`, content column (rows run to W − `marginX`, the right edge of the status bar; only paragraphs keep `readingWidth`): an optional glyph strip (the controller test's wrapping line of ButtonGlyphs), then rows grouped under [SectionHeader](design-system.md#components)s; the first content row is at the same y as the first navigation row, and a page's first SectionHeader sits above that line, `space2` over the row. A page opened from a row (About, the controller test) starts with its name in heading type at `contentTop`, and its rows start `headingLine` + `space4` below; the description of the focused row is pinned `descriptionBottom` from the bottom, at the start of the content column, and the rows scroll in the space above it, which ends `space4` over its first line. Without a navigation column (game details) the screen has two columns: on the left, from `marginX` to the horizontal centre, a header block (the title only), information rows, then manage rows; on the right, the game's art ([content.md](content.md#game-details)). | Settings and every settings page, controller test, storage, game details |
| T4 | Stage | Frame; text column at `marginX`, `stageTextWidth` wide: an optional icon (`emptyStateIcon`, `textSecondary`, in empty and failure states), display title and body text, left-aligned; control column at half the width plus `stageControlOffset`, at most `stageControlWidth` wide: one control group (a list, rows, buttons or a progress bar); every button in it is `buttonStackWidth` wide, or as wide as the longest label among them asks, up to the column. A screen with a single button and no list places the button in the text column, `space6` under the body; a screen that asks for a press shows the glyph of the button there. Both columns are centred vertically in the band `contentTop` to `contentBottom`. [StepDots](design-system.md#components) at `marginX` at the bottom when the screen is a step of a sequence (never in the status bar). | First boot, empty states, import, update, factory reset, full-screen errors |
| T5 | Panel | Full-height side panel (`overlayPanelWidth`, the only panel width) from the left over the current screen (the HOME menu: from the right, its header the status bar's right group, at the status bar's place and right inset): header block, list; no footer except the HOME menu's bottom row: the display-mode icon at the left (while `screen-choice` holds) and the hints of the focused entry, derived as everywhere, right-aligned. The HOME menu is always a toplevel of the `overlay` role, so the compositor dims every output under it lightly (`scrimLight`), game or not, and the shell draws no scrim for it; the panels the shell opens inside its own screen (game options, sort and filter) lie over `scrim`. The screen's hint bar is hidden; the panel's hints sit inside it, bottom left, except in the HOME menu, whose bottom row right-aligns them after the display-mode icon. | HOME menu, game options, sort and filter |
| T6 | Dialog | Centred card (`dialogWidth`) over `scrim`: optional art, title, optional subtitle, body (text, or a vertical list of Rows for the power menu), buttons from the body's x across the content width (two buttons share it, (content − `space3`) / 2 each; one button takes all of it), the safe one focused (none when the body is a list). | Every confirmation; power menu |
| T7 | Companion | Whole secondary output; no focus, no status bar, no hints. | Secondary outputs |
| T8 | Text entry | Frame, the title being what is asked; the keyboard, centred, from `contentBottom` upward; over it, centred between `contentTop` and the keyboard, the message, the field and the line that says why Done is greyed. Sizes in [design-system.md](design-system.md#sizes). | Every line of text the player types |

One full-screen moment sits outside the frame because nothing else is on screen: the boot scene, whose layout is fixed in [lifecycle.md](lifecycle.md#boot). Launching a game is not one: it stays on home ([experience.md](experience.md#start-a-game)).

## Layers

| Layer | Placement | Takes focus |
|---|---|---|
| Notice | Top right of the primary output, `marginTop` from the top and right edge at W − `marginX`, over the right group of Home's status bar, which hides under it; while the HOME menu is open, left of the panel, right edge at W − `overlayPanelWidth` − `space4`; stacks downward `space2` apart, at most three, sharing the width of the widest. Replaced by the level indicator while it shows | No |
| Level indicator | Top right of the primary output, `marginTop`: volume and brightness, hidden while the HOME menu is open. It sits over the right group of Home's status bar, which hides under it, and replaces the notices while it shows | No |
| No-controller state | Drawn by the shell in its overlay-role toplevel on the primary output, above panels and dialogs and below notices; the [critical battery](feedback.md#critical-battery) dialog alone opens over it, in the same toplevel. A game in the foreground is paused under it. The compositor dims every output under it with `scrim` ([technical need](technical-needs.md#overlay-dim-level)). It is T6's card, without buttons ([feedback.md](feedback.md#no-controller)) | Yes |
| Scrim | Under dialogs, and under game options and sort and filter | — |

## Rules

- One template per screen; a screen never mixes two.
- A template's regions are filled with the components of [design-system.md](design-system.md#components) only.
- Centred elements are exactly the boot scene, the failure screen, the T1 system row and the jump letter; everything else is start-aligned (right-aligned in right-to-left languages). Dialogs sit at the centre of the area that an open panel does not cover: the centre of the output with no panel open, x = (`overlayPanelWidth` + W) / 2 over a left panel (game options, sort and filter), x = (W − `overlayPanelWidth`) / 2 over the HOME menu. Where the area beside a panel is narrower than `dialogWidth` + 2 × `space4`, the dialog is centred on the output, over the panel. Notices sit at the top right of the output. Both have start-aligned text.
- A greyed row or button ([Unavailable elements](navigation.md#within-a-screen)) has its label in `textDisabled` and a line in label type, `textSecondary`, that says why: beneath a button, at the value's place in a row. A greyed row whose value still matters (Date and Time while the network sets the clock) keeps it, in `textDisabled`, and its reason is the description. A choice held by a pending power request has no such line ([Power requests](navigation.md#system-events)).
- Which layer shows focus is decided in [navigation.md](navigation.md#layers).
- Lists, grids and shelves never wrap focus; edges are the template's edges.
- The QML module implements each template as one component (`ShelfTemplate`, `GridTemplate`, `ListTemplate`, `StageTemplate`, `PanelTemplate`, `DialogTemplate`, `CompanionTemplate`, `TextEntryTemplate`) whose regions are properties the screen fills; templates hold geometry only, no logic.
