# Screen templates

Every screen of the shell and of Hearth's applications is an instance of one of twelve templates, and every transient element is one of four layers. A new screen picks a template; it does not invent a layout. A screen that fits no template is a design change: add or change a template here first, and every screen that uses it changes with it.

Regions are given in design units (see [design-system.md](design-system.md#units-and-scaling)). `W` is the window width in units.

## Frame

Shared by templates 1 to 4 and by T9 to T11.

| Region | Geometry | Content |
|---|---|---|
| Status bar | `marginX` from both sides, `marginTop` from the top, `statusBarHeight` high | Left: the screen's title (title type) on templates that have one (T2 Grid, T3 List, T9 Controller, T10 Browse); nothing on T11 Item, nor on T4 Stage unless it stands for the empty or failed content of a page, whose title stays; on T1 Shelf, the profile button ([experience.md](experience.md#home)). Right, on Home only ([experience.md](experience.md#home)), left to right: airplane mode ([content.md](content.md#airplane-mode)), Wi-Fi (only while connected by Wi-Fi, [feedback.md](feedback.md#network)), battery (hidden without one) and time. Nothing else; no date. |
| Content | between the status bar and the hint bar | The template's regions |
| Hint bar | right-aligned at `marginX`, `marginBottom` from the bottom | At most three hints, primary action rightmost |

## Templates

| No. | Template | Regions | Used by |
|---|---|---|---|
| T1 | Shelf | Frame, with the profile button at the left of its status bar; shelf row, with the small title of the focused tile above that tile, following the focus (content in [experience.md](experience.md#home)); system row (round buttons in one group centred horizontally, a `bgRaised` pill with padding `space3`); at the bottom left, at `marginX` and `marginBottom`, the connected controllers and, `space5` after them, the display-mode icon. Anchored from the bottom. | Home |
| T2 | Grid | Frame; tab bar (L, R glyphs at its ends) at `tabBarTop`, the first row at `tabbedContentTop`; screen action at the right of the tab bar, its glyph first, `hintGlyphGap` before the label; grid left-aligned at `marginX`, columns as many as fit between the margins, tiles widened to fill the row ([experience.md](experience.md#library)); the header (title, tabs, screen action) is opaque `bgBase` down to `space4` above the first row, then a `space4` fade; a [ScrollIndicator](design-system.md#components) when the grid overflows; the hint zone below `contentBottom` is opaque `bgBase`, with a `hintFade` fade above it. Without tabs, the first row starts at `contentTop` and the screen's action is in the hint bar. Profiles is a grid of one row of [ProfileTile](design-system.md#components)s, centred horizontally between the margins and vertically between `contentTop` and `contentBottom`. | Library, Profiles, the pictures of a profile; any future collection |
| T3 | List | Frame. After the title and `space5`, on its line, the sections as [Tabs](design-system.md#components); when the longest name leaves too little room, the title goes, never the name, so the first icon keeps its place. Rows from `rowPadding` left of `marginX` to `listShare` of the width, grouped under [SectionHeader](design-system.md#components)s, the first header at `settingsTop`; they scroll in the space above the hints. From `space6` after the rows to W − `marginX`, at `settingsTop`, what has the focus: its picture, `space5` under it its name in heading type, and its explanation in label type, `textSecondary`. A row without a picture has its name level with the first row, and nothing stands in for the picture; an explanation takes at most the room above the hints, and what needs more text is a page. A page opened from a row keeps the tabs and the preview, with its name in heading type at `settingsTop` over its rows, `space4` between them. A page that needs the whole width (the controller test) has neither, and starts at `contentTop`. A profile's page, without tabs, has two columns: on the left, from `marginX` to the horizontal centre, the name, then its rows; on the right, the avatar ([content.md](content.md#profile-page)). A list whose rows need more than a line about them, such as the downloads, has the rows on the left and what has the focus on the right: its art, its name and its details. | Settings and every settings page, of the applications too, controller test, storage, downloads, a profile's page |
| T4 | Stage | Frame; text column at `marginX`, `stageTextWidth` wide: an optional icon (`emptyStateIcon`, `textSecondary`, in empty and failure states), display title and body text, left-aligned; control column at half the width plus `stageControlOffset`, at most `stageControlWidth` wide: one control group (a list, rows, buttons or a progress bar); every button in it is `buttonStackWidth` wide, or as wide as the longest label among them asks, up to the column. A screen with a single button and no list places the button in the text column, `space6` under the body; a screen that asks for a press shows the glyph of the button there. Both columns are centred vertically in the band `contentTop` to `contentBottom`. [StepDots](design-system.md#components) at `marginX` at the bottom when the screen is a step of a sequence (never in the status bar). | First boot, empty states, Add and its transfers, import, update, factory reset, full-screen errors |
| T5 | Panel | Full-height side panel (`overlayPanelWidth`, the only panel width) from the left over the current screen (quick access: from the right, its header the status bar's right group, at the status bar's place and right inset): header block, list; no footer except the quick access bottom row: the hints of the focused entry, derived as everywhere, right-aligned. Quick access is always a toplevel of the `overlay` role, so the compositor dims every output under it lightly (`scrimLight`), game or not, and the shell draws no scrim for it; the panels the shell opens inside its own screen (sort and filter) lie over `scrim`. The screen's hint bar is hidden; the panel's hints sit inside it, bottom left, except in quick access, which right-aligns them. | Quick access, sort and filter |
| T6 | Dialog | Centred card (`dialogWidth`; `choiceWidth` for a list to choose from; "Who's playing?" as wide as its row of tiles, [ProfileTile](design-system.md#components)) over `scrim`: optional art or avatar, title, optional subtitle with its own small picture, body (text, a vertical list of Rows, which scrolls when it is longer than the room above the hint bar, or one row of profile tiles for "Who's playing?"), buttons from the body's x across the content width (two buttons share it, (content − `space3`) / 2 each; one button takes all of it), the safe one focused (none when the body is a list or a row of tiles). | Every confirmation; power menu; "Who's playing?"; the choice of what a button does |
| T7 | Companion | Whole secondary output; no focus, no status bar, no hints. | Secondary outputs |
| T8 | Text entry | Frame, the title being what is asked; the keyboard, centred, from `contentBottom` upward; over it, centred between `contentTop` and the keyboard, the message, the field and the line that says why Done is greyed. Sizes in [design-system.md](design-system.md#sizes). | Every line of text the player types |
| T9 | Controller | Frame; a setting for the whole page, a Row in `bgRaised` as wide as `dialogWidth`, centred at `contentTop`; `space4` under it, two columns of [callouts](design-system.md#components), at `marginX` on both sides, a button of the controller each, `space1` apart and `space4` between groups; between the columns, the [drawing of the controller](design-system.md#components), as large as fits `calloutGap` from both; the description of what has focus in the left half, its last line `descriptionBottom` from the bottom. | Buttons of a game |
| T10 | Browse | [Below](#t10-browse) | Where the player chooses among a lot without a name in mind: the home of an application, the selection of all their games, a store |
| T11 | Item | [Below](#t11-item) | One thing, what to do with it and what it holds: a film, a series, a comic, an album, a game, on the console or not yet |
| T12 | Player | [Below](#t12-player) | What fills the screen while it is watched, read or listened to, in an application |

One full-screen moment sits outside the frame because nothing else is on screen: the boot scene, whose layout is fixed in [lifecycle.md](lifecycle.md#boot). A launch is over Home, or the library, and has no text but its hint ([experience.md](experience.md#start-a-game)).

### T10 Browse

- **Top.** On the console, the title and the tab bar of T2, whose tabs never take the focus. In an application, the menu of `Hearth.Kit`: profile or settings at the left, search and pages in the middle, time at the right; the focus enters it from the first row.
- **What has the focus**, in words, at `marginX`, from `tabbedContentTop` on the console and under the menu in an application: its name in display type on one line, or its logo; one line of facts in label type, `textSecondary`, separated by " · "; in an application, a summary on at most three lines in body type. It has no button, since A acts on the tile, and does not repeat the cover, which is in the row.
- **Behind**, `bgBase`. A film or a series has its backdrop. A cover is never enlarged or blurred into one.
- **Rows.** A heading in label type, then the tiles `space4` under it, `homeTileGap` apart, the first at `marginX`, the last cut by the edge of the screen when the row goes on. A row has at most twelve tiles, then one that opens the rest as a T2 Grid. Games are `homeTile` in the first row and `libraryTile` in the others; the covers of films and books keep their shape and are `uprightTile` wide. An empty row is not shown, and a row keeps the tile that it was left on.
- **Scrolling.** The row with the focus comes to one fixed line, and rows end under the hint zone as in T2.
- **Focus on entry**: the first tile of the first row; on return, the tile that was left.
- **Buttons.** A opens the tile, or, on a game that is not on the console, does the one thing to do with it; ≡ shows its options; B goes back one level. On the home of an application, B goes from the rows to the menu, and from the menu asks to quit.

### T11 Item

- **Picture.** The cover at `marginX` from `contentTop`: `homeTile` wide when it is square, `uprightCover` when it is upright. A film or a series has its backdrop behind the page instead. A game has the [large cover](#large-cover).
- **Words**, `space6` beside the cover, or at `marginX` over the backdrop: the name in display type on at most two lines, or its logo; its facts as in T10; its progress when it is under way; a summary on at most four lines in body type, `readingWidth` at most.
- **Actions**, on one line, an [ActionRow](design-system.md#components): the main one, then at most four round buttons with their names. When there are more, the last is "More", which holds what is rarely used and which ≡ opens too.
- **What it holds**, under them: volumes in a row, episodes or songs as Rows; then what is like it, as one row of T10.
- **Focus on entry**: the main action. Down goes to what it holds.
- **Buttons.** B goes back; ≡ opens "More" from the actions, and the options of what has the focus below them.

#### Large cover

The page of a game, and of nothing else: one that is on the console ([content.md](content.md#game-page)), or one that a store or a recipe offers. The cover is what the player knows it by, and takes the left of the screen.

- **Picture.** The cover at `marginX` from `contentTop`, a square of `itemCover`, cropped as on its tile, with its badge and its spinner. Nothing is behind the page.
- **Words**, `space7` beside the cover: the name in display type on at most two lines, cut with an ellipsis after them; the facts in label type, `textSecondary`, on two lines, and one more only for what the player has to know. No line stands empty or fills in for what is not known.
- **Actions**, `space6` under the words. Words and actions are centred together on the height of the cover. The cover gives way to the actions, down to 440 units. On a screen that leaves it less, such as a 4:3 one with a large interface size, the page is laid out as on a [small screen](#small-screens). There is never a second line of actions.
- **What it holds**, when it has some, is under the actions. The words then start level with the top of the cover, the right column scrolls under a `hintFade`, and the cover stays still.

### T12 Player

- The content has the whole screen, with nothing over it. A direction or A shows the controls, which leave by themselves after a few seconds, but never while it is paused.
- The controls are at the bottom over a fade of `bgBase`: the name, the bar with the times under its ends, the round buttons, and the hints at their usual place.
- B hides the controls, then leaves. The place is kept, and leaving never asks.
- The rest belongs to the content: turning pages, the words of a song.

## States

Every template has these.

| State | What shows |
|---|---|
| Loading | The frame at once, with its title and the hints that act. After 500 ms, a [Spinner](design-system.md#components) where the content will be; never its outline in grey. A picture that is not read yet is a plain tile in `stroke` |
| Empty | T4 in place of the content, under the title of the page: the icon of the subject, what is missing, one sentence that says how to fill it, and the button that does it |
| Failed | T4 in the same place: the icon, what cannot be done and why, in plain words, and "Try again", focused. When a part alone fails, the rest stays and one line says so |
| Without a network | What is on the machine shows first and works. The rest says that its server does not answer. No page is a dead end |
| Cannot act yet | Greyed and focusable, with its reason ([Rules](#rules)) |

## Screens covered

| Screen | Layout |
|---|---|
| 1920x1080, 1280x720, 1280x800, 1024x768, 2560x1080 | The templates as they are written: the number of columns and the height left change |
| 640x480, 720x480, 720x720, on a panel of 3 to 4 inches | Layouts of their own: [Small screens](#small-screens) |
| Upright, on a phone or a tablet; applications only | The same pages, words and order, with the regions one under the other |
| Touch | Everything in an application; on the console, what [interaction.md](interaction.md#touch) lists |
| Electronic paper; Hearth Reader only | Layouts of its own, below. Nothing has the focus, so T10 has no words above its rows. Pages turn instead of scrolling, nothing fades and no tile is cut by the edge. Loading is said in words, since a spinner cannot turn. In T12, a tap in the middle shows the controls until the next one |

A panel of 3 to 4 inches and electronic paper do not get the large layouts made smaller: each template has a layout drawn for them, with the same purpose, names, words, buttons and elements, and its own regions. A template says here how it is laid out there before a screen that uses it is built for them. None is settled yet for electronic paper.

### Small screens

A page has its small layout when it is less than 1100 units wide or 700 high ([Units and scaling](design-system.md#units-and-scaling), [ADR 0074](../adr/0074-layouts-of-their-own-for-small-screens.md)). The frame, the components and the hints are those of the other screens; the margins, the rows and the paddings are smaller ([Sizes](design-system.md#small-screens)). What changes in the focus is in [navigation.md](navigation.md#small-screens).

| Template | On a small screen |
|---|---|
| T1 Shelf | The tile that has the focus is shown large, `homeTile` wide, at `marginX` under the status bar, with its name in title type and its last play beside it. Under it, the recent row with small tiles (`recentTile`), which hold no words, "Paused" and the spinner being on the large one. The system buttons are at the bottom left on the line of the hints, without a pill, `homeButton` wide, and the name of the focused one is at their right. The connected controllers, when there are several, and the display-mode icon follow the profile button in the status bar |
| T2 Grid | Whole rows make a page, which up and down turn: no row is cut and there is no fade or scroll indicator. The name of the focused tile has its own line in body type over the hints, whose left end says "Page 2 of 5" in place of the hint of B. The tabs are on the line of the title, which they replace, and the screen's action has the icon `arrows-down-up` for "Sort and filter" |
| T3 List | One column. The sections are [Tabs](design-system.md#components) with icons over the rows, on L and R, the current one alone with its name. A page opened from a row keeps the tabs, over its own name; the controller test has its own name as title. A profile's page keeps the avatar at the right of its rows, half as wide |
| T4 Stage | The text over the control, both at the left, from the top; its title is in title type and its body in label type. The values of its rows end at the margin, and a scroll indicator is in it. A stage with only a button stays centred vertically |
| T5 Panel | Sort and filter keep the panel. Quick access is a sheet from the bottom, as wide as the screen and with its two upper corners rounded: the status bar's right group with the name of the game at the left, the rows that left and right change (volume, brightness, screens), the other entries on one line of round buttons with their names, then the hints. When the names do not all fit, only the focused one shows |
| T6 Dialog | As wide as the margins leave at most, centred between the top margin and the hints. A row of profiles holds four, with a caret on each side it can scroll to |
| T7 Companion | The same regions, with the name in title type |
| T8 Text entry | The field takes the width of the keyboard, until a finger needs the Cancel button. The keys that name what they do are in caption type, and hold the glyph of their button only when there is room |
| T9 Controller | Not settled |
| T10 Browse | Not settled |
| T11 Item | The cover at the left, `itemCover` wide, the name and the facts beside it, the [ActionRow](design-system.md#components) under both. It is the same for a game: the cover is never the [large one](#large-cover) |
| T12 Player | Not settled |

## Layers

| Layer | Placement | Takes focus |
|---|---|---|
| Notice | Top right of the primary output, `marginTop` from the top and right edge at W − `marginX`, over the right group of Home's status bar, which hides under it; while quick access is open, left of the panel, right edge at W − `overlayPanelWidth` − `space4`; stacks downward `space2` apart, at most three, sharing the width of the widest. Replaced by the level indicator while it shows | No |
| Level indicator | Top right of the primary output, `marginTop`: volume and brightness, hidden while quick access is open. It sits over the right group of Home's status bar, which hides under it, and replaces the notices while it shows | No |
| No-controller state | Drawn by the shell in its overlay-role toplevel on the primary output, above panels and dialogs and below notices; the [critical battery](feedback.md#critical-battery) dialog alone opens over it, in the same toplevel. A game in the foreground is paused under it. The compositor dims every output under it with `scrim` ([technical need](technical-needs.md#overlay-dim-level)). It is T6's card, without buttons ([feedback.md](feedback.md#no-controller)) | Yes |
| Scrim | Under dialogs, and under sort and filter | — |

## Rules

- One template per screen; a screen never mixes two. The empty or failed state of a page is T4 in its place.
- A template's regions are filled with the components of [design-system.md](design-system.md#components) only.
- On a [small screen](#small-screens), no panel takes room beside a dialog or a notice, and the system row is at the left.
- Centred elements are exactly the boot scene, the failure screen, the T1 system row, the setting and the controller of T9, the row of tiles of Profiles and of "Who's playing?", the names under profile tiles and round buttons and the jump letter; everything else is start-aligned (right-aligned in right-to-left languages). Dialogs sit at the centre of the area that quick access does not cover: the centre of the output while it is closed, x = (W − `overlayPanelWidth`) / 2 over it. Where the area beside the panel is narrower than the dialog's width + 2 × `space4`, the dialog is centred on the output, over the panel. Notices sit at the top right of the output. Both have start-aligned text.
- A greyed row or button ([Unavailable elements](navigation.md#within-a-screen)) has its label in `textDisabled` and a line in label type, `textSecondary`, that says why: beneath a button, at the value's place in a row. A greyed row whose value still matters (Date and Time while the network sets the clock) keeps it, in `textDisabled`, and its reason is the description. A choice held by a pending power request has no such line ([Power requests](navigation.md#system-events)).
- Which layer shows focus is decided in [navigation.md](navigation.md#layers).
- Lists, grids and shelves never wrap focus; edges are the template's edges.
- The QML module implements each template as one component (`ShelfTemplate`, `GridTemplate`, `ListTemplate`, `StageTemplate`, `PanelTemplate`, `DialogTemplate`, `CompanionTemplate`, `TextEntryTemplate`) whose regions are properties the screen fills; templates hold geometry only, no logic. T10 to T12 become components with the first screens that use them; until then, the [gallery](charter.md#the-gallery) shows T10 and T11.
