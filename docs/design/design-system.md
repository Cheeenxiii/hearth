# Design system

Hearth draws no art of its own: the typeface, icons, avatars, button glyphs and sounds are existing works under free licences, listed with their sources in [assets.md](assets.md). The only shapes the shell draws are interface primitives (rectangles, rounded rectangles, rings, bars).

The QML module `Hearth.Design`, in the `hearth-design` crate shared by the shell, the recovery client and applications ([ADR 0015](../adr/0015-text-is-a-client-surface.md)), implements this document: `Tokens`, a singleton for colour, type families and motion, and `Metrics`, one per window, for every size. It also holds the components that another program uses ([ADR 0042](../adr/0042-a-shared-interface-library.md)). It owns the values; the token names are given here so the two can be compared, and a disagreement is a defect. A size named here that the module lacks belongs to a component that is not built; it joins the module with the component. QML elsewhere uses these names and never a literal colour, size or duration, which `tools/design/check.py` checks. Input timing (navigation repeat) and the spinner's timing are state, owned by the Rust side of each program ([interaction.md](interaction.md#navigation-repeat), [Spinner](#components)).

## Models

Compare a screen with the Switch, the PS5 and published platform guidelines. The Steam Deck's interface is never a design reference, by decision of the project owner; the device stays a supported hardware profile.

## Units and scaling

Sizes are designed on a 1080-line screen. Each window creates `Metrics { viewWidth: width; viewHeight: height; panelHeight: <millimetres>; uiScale: <setting> }` and every size is multiplied by `unit = viewHeight / 1080 × uiScale`. A 7-inch 1280x800 panel at arm's length and a 55-inch 1080p television at couch distance cover about the same visual angle, so the same layout serves both; the width varies with the aspect ratio (1728 units on 16:10, 1920 on 16:9, 1440 on 4:3) and layouts flow horizontally. Vertically, screens are anchored from the bottom (hint bar, then system row, then recent row) and the title of the focused tile sits above the recent row, so a larger interface size takes space from the empty top first: at Larger (1.3) a 1080-line screen is 831 units high and the home screen still fits. `uiScale` is the "Interface size" setting, owned by the shell's settings: Standard 1.0, Large 1.15, Larger 1.3. Type sizes are rounded to whole pixels; the smallest, caption, is 19 px on a 1280x800 panel ([Smallest sizes](#smallest-sizes)).

A built-in panel smaller than 7 inches is held at the same distance, so its unit is not smaller there: `panelHeight`, which `Panels.height(Screen.name)` gives, is the real height of the panel, 0 for any other screen, and a unit has at least the 0.087 mm that it has on a 7-inch 1280x800 panel. Whatever the panel and the interface size, a screen has 800 x 600 units at least. Under 1100 units wide or 700 high, `narrow` is true and the page has its [small layout](templates.md#small-screens) ([ADR 0074](../adr/0074-layouts-of-their-own-for-small-screens.md)). A 640x480 panel of 3.5 inches has 810 x 608 units, a 720x480 panel of 3.4 inches 900 x 600, and a 720x720 panel of 4 inches 814 x 814; "Interface size" changes little or nothing there.

## Colour

Dark only, and neutral: a console is used in dim rooms and next to game art, so the interface is a graphite frame with white type and no hue of its own. Colour on screen comes from the games' art, never made up for a game without any, from the avatars that players choose and from status (failure, success, warning), never from decoration. The one exception is the player's: the picture of a [theme](content.md#themes) behind Home ([ADR 0087](../adr/0087-a-theme-for-each-profile.md)). A theme changes no colour of the interface, so every other screen has one baseline per screenshot test.

| Token | Value | Use |
|---|---|---|
| `bgBase` | `#101113` | Screen background |
| `bgRaised` | `#18191c` | Large surfaces on the background |
| `bgElevated` | `#222428` | Dialogs, notices, system buttons at rest, selected navigation row, focused row |
| `bgOverlay` | `#18191c`, opaque | Quick access and other panels |
| `scrim` | `#000000` at 60 % | Drawn by the shell behind dialogs and behind the panel it opens itself (sort and filter); under quick access the compositor dims with `scrimLight` instead, and under the no-controller state it dims with `scrim` ([technical need](technical-needs.md#overlay-dim-level)). The scrim and the surface colours alone separate a layer from what is under it: nothing in Hearth casts a shadow |
| `scrimLight` | `#000000` at 30 % | The lighter dim the compositor draws over every output under quick access, so that the game under it, which goes on, stays readable; also over the blurred ground of a [cover](#components) |
| `stroke`, `strokeStrong` | white at 8 %, 16 % | Outlines, the T3 divider, slider tracks; `stroke` also fills a button at rest, the tile of a game without art, but on Home (`bgTile`), and the disc of an avatar whose picture is not read or missing, on any surface |
| `bgTile` | `stroke` over `bgBase`, opaque | The tile of a game without art on Home, over which the picture of a theme does not show |
| `textPrimary` | `#f2f3f5` | Text |
| `textSecondary` | `#c3c6cc` | Values, secondary text |
| `textTertiary` | `#9a9ea5` | Captions and section headers |
| `textDisabled` | `#5a5d63` | Label of a button or row that cannot act yet (still focusable); never the only text that explains why |
| `accent` | `textPrimary` | The interface's only emphasis, white: toggles on, slider and progress fill, current step, player numbers, the "Paused" badge, the mark of the current profile or picture |
| `textOnAccent` | `bgBase` | Text on `accent` |
| `focusRing` | `#ffffff` | Focus ring; frame of a focused row |
| `focusFill`, `textOnFocus` | `textPrimary`, `bgBase` | Focused buttons and system buttons invert; the field being edited in a row |
| `danger` | `#ff6b6b` | Failures only: the icon of a failure notice and the critical battery. A destructive entry is not a failure and keeps the colours of any other entry |
| `success`, `warning` | `#5fd38d`, `#f2c14e` | Status |

Contrast of each text colour on the surfaces it is used on (WCAG 2 ratio; `bgOverlay` has the colour of `bgRaised`):

| Text | `bgBase` | `bgRaised`, `bgOverlay` | `bgElevated` |
|---|---|---|---|
| `textPrimary` | 17.0 | 15.8 | 14.0 |
| `textSecondary` | 11.0 | 10.3 | 9.1 |
| `textTertiary` | 7.0 | 6.5 | 5.8 |
| `danger` | 6.8 | 6.3 | 5.6 |
| `success` | 10.1 | 9.4 | 8.3 |
| `warning` | 11.3 | 10.5 | 9.3 |
| `textOnFocus` on `focusFill` | 17.0 | | |

On `focusFill` only `textOnFocus` is used.

Over the picture of a theme, all the text and icons of Home are `textPrimary`, the battery included, which keeps its shape and loses its colour. Each picture has an opacity over `bgBase` that leaves `textPrimary` 4.5:1 at least on its brightest place, averaged over the width of the stroke of a letter; a test computes it (`crates/hearth-shell/tests/themes.rs`).

`textDisabled` (2.9 on `bgBase`, 2.7 on `bgOverlay`, 2.4 on `bgElevated`) marks a button or row that cannot act yet (it stays focusable, and A on it shows the reason in a notice), always next to a line in `textSecondary` that says why. Colour is never the only signal: focus also adds a frame or a ring, or inverts the fill, and a destructive entry names its action and asks for confirmation.

## Type

Manrope for Latin, Greek, Cyrillic and Vietnamese, a geometric sans serif chosen by the project owner from three pairings set in the real screens. Noto Sans, Noto Sans CJK and Noto Sans Arabic cover the other scripts through fontconfig fallback. One weight everywhere, 500: hierarchy comes from size and colour, never from bold, which made the interface look heavy beside the Switch and the PS5. Game titles are laid out with their own direction (a right-to-left title right-aligns in its box); the whole interface mirrors when the interface language is right to left (`LayoutMirroring`).

| Style | Size / line (units) | Use |
|---|---|---|
| display | 64 / 72 | First boot titles, the companion's title, the name on T10 Browse and T11 Item |
| title | 44 / 52 | Screen titles, dialog titles |
| heading | 38 / 46 | Panel titles, settings page names, generated tile titles |
| body | 32 / 42 | Rows, body text |
| label | 30 / 38 | Hints, tabs, tile titles, values |
| caption | 26 / 32 | Secondary lines, section headers (sentence case), badges, player numbers |

In `Tokens`, the family is `fontFamily` and the weight `fontWeight`; in `Metrics`, each style has `<style>Size` and `<style>Line` (`displaySize`, `displayLine`, and so on).

Figures: clocks (status bar, companion clock) and dates use proportional figures (`pnum`). Values that update in place (level percentages, progress, sizes, stick values) use tabular figures (`tnum`), so they do not shift as digits change. Manrope has both features and no alternate zero. It has no narrow no-break space (U+202F): French strings use the no-break space (U+00A0) before punctuation and units, so that no character falls back to another typeface. Text is in sentence case everywhere, headers included.

### Smallest sizes

A television is read from a couch and a 7-inch panel at arm's length, so nothing on screen goes below these sizes, at the Standard interface size:

| Element | Smallest size |
|---|---|
| Any text | caption, 26 |
| Text the player needs in order to act: rows, values, hints, tabs, notices, warnings, the reason a choice is greyed, the title of the focused tile | label, 30 |
| Time and battery percentage in the status bar and the quick access header | `clockSize`, 40 |
| Icons | `iconRow`, 44; the icon of the profile button when the profile has no picture, 39, three quarters of its disc; chevrons and the check of a Row and the icon of a mark on a tile or an avatar, `chevronSize`, 36; an icon inside a line of text, the size of that text |
| Button glyphs | `glyphSize`, 48 |

A string that does not fit is shortened, wrapped or elided as its component says; its type is never made smaller. The secondary output during a game follows the same rule.

They come from published captures of the two consoles Hearth is compared with. Each figure is the height of a digit or a capital, as a share of the screen's height; Hearth's are computed from Manrope's digits and capitals, 0.72 of the type size:

| Element | Switch | PS5 | Hearth |
|---|---|---|---|
| Time | 2.8 % | 2.5 % | 2.7 % |
| Battery percentage | 2.8 % | not shown | 2.7 % |
| Button hint | 2.5 % | not measured | 2.0 % |
| Settings row | 2.4 % | 2.0 % | 2.1 % |
| Page title | 3.2 % | 3.1 % | 2.9 % |

The captures are the [Switch home and theme settings](https://www.techradar.com/how-to/how-to-enable-dark-mode-on-nintendo-switch), the [PS5 home](https://global.techradar.com/nl-nl/how-to/zo-verwijder-je-astros-playroom-van-je-ps5) and the [PS5 video settings](https://kotaku.com/ps5-capture-screenshot-video-settings-best-1851227132), measured to within about two pixels; legibility on a real television is unverified.

## Spacing and shape

Spacing, margins and radii are in [Sizes](#sizes); buttons and pills are fully rounded.

## Sizes

Every size in `Metrics`, in units of the 1080-line design space. Type sizes and `clockSize`, `wordmarkSize` and `companionClockSize` are rounded to whole pixels, and so are the column of a profile and its gap, so that the discs and the icons on them stay sharp.

| Names | Units | Use |
|---|---|---|
| `space1` to `space7` | 4, 8, 16, 24, 32, 48, 64 | Spacing steps |
| `marginX`, `marginTop`, `marginBottom` | 64, 40, 36 | Screen margins |
| `radiusSmall`, `radiusMedium`, `radiusLarge`, `radiusDialog` | 8, 16, 22, 28 | Badges; rows and notices; tiles; dialogs. A shape that wraps others follows their corners: its radius is theirs plus the padding, so round buttons sit in a pill |
| `focusGap`, `focusRingWidth`, `focusFrameWidth` | 4, 5, 4 | Focus ring; frame inside the edge of a focused row |
| `homeTile`, `homeTileGap` | 360, 28 | Home recent row; a focused tile grows into its gaps ([Motion](#motion)) and its slot keeps its size |
| `homeRowGap`, `systemRowBottom` | 74, 146 | Home vertical rhythm, from the bottom: the recent row ends `homeRowGap` above the top of the system buttons, whose bottom is `systemRowBottom` from the bottom of the screen |
| `libraryTile`, `libraryGap` | 228, 32 | Library grid, left-aligned at `marginX`; `libraryTile` is the minimum tile width: with n = floor((W − 2 × `marginX` + `libraryGap`) / (`libraryTile` + `libraryGap`)) columns, the tile is (W − 2 × `marginX` − (n − 1) × `libraryGap`) / n wide (`Metrics.libraryColumns(width)`, `Metrics.libraryTileWidth(width)`); the gap is the same between rows and between columns |
| `uprightTile`, `uprightCover` | 200, 300 | Width of the cover of a film or a book, in a row and on its own page; its height follows its shape |
| `systemButton`, `systemButtonGap`, `systemButtonIcon` | 96, 40, 52 | System row; the icon in a button |
| `profileButton` | 52 | Disc of Home's profile button, as high as the status bar (`statusBarHeight`): 38.5 px on a 1280x800 panel, 34.7 px at 1280x720, 52 px at 1080p |
| `profileTile`, `profileTileGap` | 192, 16 | [ProfileTile](#components): widest column of a profile; gap between two columns |
| `avatarTile`, `avatarGap` | 144, 32 | Grid of pictures, left-aligned at `marginX`, sized as the library's: `avatarTile` is the minimum width of a disc, `avatarGap` the gap in both directions |
| `avatarIcon` | 0.75 | Side of the icon that stands for a missing picture, or of `plus` on "Add a profile", as a share of the disc's width; no unit |
| `profileAvatar` | 360 | Avatar on a profile's page |
| `rowHeight`, `rowPadding` | 80, 28 | Rows: least height; padding at the sides |
| `touchTarget`, `touchSlop` | 80, 24 | [Touch](interaction.md#touch): least side of what a finger takes; how far a tap may move |
| `iconSize`, `glyphSize` | 48, 48 | Icons in the status bar, at the bottom left of Home, in the quick access bottom row and in notices; button glyphs |
| `iconRow`, `chevronSize`, `iconGap`, `chevronOffset`, `panelValueMaxWidth` | 44, 36, 20, 12, 230 | Leading icon of a Row; chevrons and the check of a Row; gap between that icon and the label; shift of a chevron to align its stroke with the right edge of values; widest value of a row in a panel |
| `emptyStateIcon` | 96 | Icon above the title of an empty state; drawn so that its visible stroke, not its box, starts at `marginX` |
| `buttonHeight`, `buttonMinWidth`, `buttonStackWidth`, `buttonPadding` | 80, 280, 440, 40 | Buttons: least height; minimum width; least width of buttons stacked with other buttons; horizontal padding |
| `overlayPanelWidth`, `dialogWidth` | 640, 800 | The one panel width (quick access, sort and filter) and dialogs |
| `choiceWidth` | 640 | A dialog that holds a list to choose from |
| `calloutWidth`, `calloutHeight`, `calloutGap` | 400, 72, 96 | T9 Controller: greatest width of a callout, at most 28 % of the width between the margins, and its greatest height, less where the rows would pass `contentBottom`; from a callout to the drawing |
| `calloutLine`, `calloutLineLit`, `calloutDot` | 2, 4, 14 | Line from a callout to its button, at rest and focused, and the dot at its end |
| `panelPaddingX`, `panelPaddingY`, `panelFade` | 32, 40, 48 | Panel padding; fade under the panel header while the list scrolls |
| `listShare` | 0.46 | Right edge of the rows of T3 List beside a preview, as a share of the width; no unit |
| `settingsTop` | 156 | Top of the rows and of the preview of T3 List: `contentTop` + `space4` |
| `previewHeight`, `previewIcon` | 460, 150 | The preview of T3 List: greatest height of a picture, less where the texts under it need the room; the icon that stands for a device or a network |
| `descriptionBottom` | 100 | Distance of the focused entry's description from the bottom, where the template has no preview |
| `contentTop`, `contentBottom`, `hintFade` | 132, 980, 40 | Vertical band of the content between the status bar and the hint bar (y from the top; `contentBottom` stays 100 above the bottom of the screen at every interface size); fade above `contentBottom` where scrolling content meets the hint zone |
| `stageTextWidth`, `stageControlWidth`, `stageControlOffset` | 720, 720, 32 | T4 Stage: width of the text column, less where it would come closer than `space5` to the control column; maximum width of the control column; its offset from the horizontal centre |
| `statusBarHeight`, `clockSize` | 52, 40 | Status bar and the quick access header row; type size of the time and the battery percentage |
| `toggleWidth`, `toggleHeight` | 64, 36 | Toggle |
| `sliderTrack`, `sliderKnob`, `sliderValueWidth` | 8, 28, 112 | Slider and level indicator track; width of the right-aligned value of a level row or a controller test row |
| `controlTrack` | 240 | Fixed width of the bar of a controller test row |
| `meterHeight` | 12 | ProgressBar |
| `tabPaddingX`, `tabPaddingY` | 26, 8 | Tabs |
| `tabBarTop`, `tabbedContentTop` | 122, 224 | T2 with tabs: top of the tab bar; top of the first row |
| `hintGlyphGap`, `hintGap` | 12, 36 | Hint bar |
| `noticeHeight`, `noticeMaxWidth`, `levelIndicatorWidth` | 80, 960, 480 | Notice layer (placed at `marginTop`, right edge at W − `marginX`, where the level indicator also sits, or, except on a [small screen](templates.md#small-screens), at W − `overlayPanelWidth` − `space4` while quick access is open) and level indicator |
| `stepDot`, `stepDotActive` | 12, 36 | StepDots |
| `scrollIndicatorWidth`, `scrollIndicatorRadius`, `scrollIndicatorGap` | 4, 2, 24 | ScrollIndicator bar width and corner radius, and the space between it and its list |
| `playerDot` | 40 | Numbered player dot, beside the controllers icon, at the start of a controller's row and in a controller notice |
| `readingWidth`, `bootMessageWidth` | 1040, 960 | Width of a paragraph (descriptions, body text, text pages); failure screen text block |
| `dialogArt`, `panelArt`, `rowArt`, `jumpLetter` | 120, 96, 56, 160 | Art or avatar of dialogs; art of a panel header (quick access, the options of a transfer); a game's cover at the start of a row, and the picture at the start of a dialog's subtitle; jump letter |
| `keyboardMaxWidth` | 1600 | The [keyboard](keyboard.md) is as wide as the screen less `marginX` on both sides, and no wider than this; centred |
| `keyboardMaxHeight` | 520 | Its five rows, from `contentBottom` upward; less where the interface size leaves less room above `textFieldZone` |
| `keyGap` | 8 | Between two keys, inside the share of each |
| `textFieldHeight`, `textFieldWidth` | 96, 960 | The field, centred over the keyboard; narrower where the Cancel button would not fit beside it, `space4` apart, whether or not the button shows |
| `textFieldZone` | 220 | Kept from `contentTop` for the message, the field and the line under it |
| `boundaryNudge`, `panelSlide`, `noticeDrop` | 15, 110, 66 | Edge feedback; distance a panel and a notice travel as they fade in |
| `travelEpsilon` | 0.1 | How near its end a travel on a spring stops |
| `burnInShift` | 24 | Largest offset of static content on idle screens |
| `wordmarkSize` | 72 | Wordmark |
| `launchCover` | 60 % of the height | The cover of a game that is launched, at the centre |
| `companionArt`, `companionClockSize` | 420, 120 | Companion screen |

### Small screens

With the [small layout](templates.md#small-screens), these sizes differ; the others stay the same.

| Names | Units | Use |
|---|---|---|
| `marginX`, `marginTop`, `marginBottom` | 32, 24, 24 | Screen margins |
| `contentTop`, `contentBottom`, `descriptionBottom` | 92, 84 from the bottom, 84 | Band of the content |
| `tabBarTop`, `tabbedContentTop` | 24, 96 | The tabs take the line of the title |
| `rowHeight`, `buttonHeight`, `frameRoom`, `rowPadding` | 68, 68, 12, 20 | Rows and buttons; `frameRoom`, 16 on the other screens, is what a row or a button keeps above and below its text |
| `homeTile`, `homeTop`, `recentTile`, `homeTileGap` | the lesser of 46 % of the width and the height less 322; 92; 92; 20 | Home: the large cover and its top, the tiles of the row. Elsewhere, `recentTile` is `homeTile` |
| `homeButton`, `homeButtonIcon`, `homeButtonGap` | 52, 36, 16 | Home's system buttons. Elsewhere, `systemButton`, `systemButtonIcon` and `systemButtonGap` |
| `systemButton`, `systemButtonIcon` | 72, 40 | Round buttons of an ActionRow and of quick access |
| `itemTop`, `itemCover` | 40; the lesser of 40 % of the width and the height less 298 | T11 Item. Elsewhere, for the [large cover](templates.md#large-cover), `contentTop`, and the least of 42 % of the width, `space5` less than the band of the content, and what 800 for the words and the actions leave of the width |
| `libraryTile`, `libraryGap`, `libraryNameTop` | 182, 20, 126 from the bottom | The library, where `libraryTile` is the greatest width of a tile: the number of columns is rounded up; the line of the focused title |
| `profileAvatar`, `companionArt` | 180, 325 | A profile's page; the companion |
| `panelPaddingY`, `panelArt` | 24, 80 | Panels |
| `dialogPadding`, `dialogArt` | 24, 96 | Dialogs; `dialogPadding` is `space6` on the other screens |
| `textFieldHeight`, `textFieldZone`, `keyIcon` | 72, 140, 32 | Text entry; `keyIcon`, 44 on the other screens, is the icon and the glyph of a key |
| `scrollIndicatorGap` | 4 | The scroll indicator, which is in the margin |
| `testGlyph`, `testGlyphRoom` | 32, 4 | The buttons in the controller test and the room around each: 48 and 8 on the other screens |
| `dialogWidth`, `choiceWidth`, `noticeMaxWidth` | at most the width between the margins | Dialogs and notices |
| `hintGap` | 24 | Hint bar |

### Room for text

Text never leaves the frame that holds it. A frame (row, button, field, dialog, notice) takes its height from its text: the lines as high as their type styles say, plus `space3` above and below, or `space6` in a dialog, less on a [small screen](#small-screens). The height in the table above is the least it takes, so that a frame with one line has the same height everywhere. No other frame has a fixed height, but for three whose size the screen gives: a key of the keyboard and a callout, whose word is short, and the tile of a game, whose title is elided.

- **Lists.** A list places each row under the real height of the one before, and its scroll stops follow. In a list of like things to choose from or to read (languages, controllers, time zones, the games of a drive, the files not imported), every row is as high as the tallest, so that the list keeps one rhythm. In a list of different entries (settings, quick access), each row has its own height, so that a value that grows moves only what follows it.
- **Shortened text.** The interface's own words are never cut: they wrap, or go on a line of their own. Only names it does not choose (a game, a drive, a controller, a file) are elided.
- **Check.** The test `text_fits` of `hearth-shell` lays every screen out with long names, in each language, at each interface size and at the sizes of screens the design targets, and fails for a text that overflows its frame, runs over another, or is cut without being such a name. A new screen or state is added to it.

## Components

Sizes are `Metrics` names; colours are `Tokens` names.

| Component | Specification |
|---|---|
| **GameTile** | Square; radius `radiusLarge`. The art is shown whole, centred, on a ground made of its own middle square, blurred, under `scrimLight`; art that shows at least `coverFillShare` of itself when it fills the tile is cropped to fill it instead, so that a nearly square cover has no thin bands. Focused, it grows in its slot ([Motion](#motion)) and nothing around it moves. Home: 12 slots in the recent row, games first, then empty slots, and past 12 games the Library tile ([Home](experience.md#home)); `homeTile`, `homeTileGap` apart, bottom-aligned `homeRowGap` above the system row. Library: at least `libraryTile` wide ([Sizes](#sizes)), `libraryGap` apart, the grid left-aligned at `marginX`; the title of the focused one is on the line of the hints ([Library](experience.md#library)). Badge ("Paused") top left: `accent` rectangle with `textOnAccent` text, radius `radiusSmall`, caption type. The Library tile is `bgRaised`, with the `squares-four` icon at its top left and the count of games and apps in heading type at its bottom left, on two lines at most. A game without art gets a plain tile, in `stroke`, with its title at the centre, in title type on Home and in heading type in the library, whose tiles are smaller, `space4` from its edges, on three lines at most; on a very small screen it is in label type, `space2` from the edges; the first smaller style that holds the title and its longest word is taken, down to caption type, which breaks words and ends with an ellipsis. Under "Paused", the title keeps clear of the badge. Nothing else is drawn. |
| **TileMark** | What is told about a tile, one mark at most in a corner so that they never collide: at the top left, its state ("Paused", on this device); at the top right, the rest (seen, how many are left to read, its device is off). `space3` from the edges, `playerDot` high, radius `radiusSmall`, `bgElevated`, with an icon at `chevronSize` or caption text in `textPrimary`; "Paused" alone is in `accent`. What is under way (a download, a film, a book) has a ProgressBar `sliderTrack` high at the bottom, `space3` from the edges. |
| **EmptySlot** | A slot of the home recent row with no game: `homeTile` square, radius `radiusLarge`, flat `bgRaised`, nothing drawn in it. Focusable, with the [FocusRing](#components) of a tile; nothing acts on it ([Home](experience.md#home)). |
| **FocusRing** | Around tiles, empty slots, system buttons and avatars: `focusGap` in the colour of the surface (`bgBase`; `bgElevated` in a dialog), then `focusRingWidth` in `focusRing`. It grows with what it surrounds. No glow and no breathing: once settled, focus is a still ring. |
| **SystemButton** | Circle `systemButton`, `systemButtonGap` apart, bottom at `systemRowBottom`, `bgElevated`, icon at `systemButtonIcon` in `textPrimary`. Focused: `focusFill` with a `textOnFocus` icon, focus ring, label beneath. Greyed ([Unavailable elements](navigation.md#within-a-screen)): its icon in `textDisabled`, and the fill stays `bgElevated` when focused. |
| **Avatar** | The player's picture ([assets.md](assets.md)), square, filling a disc that cuts it, read at the size it shows. It has its own background, is never tinted and never has an outline. Until it is read, the disc is plain, in `stroke`. A profile without a picture, or whose picture this version does not know or cannot read, shows the icon `user` in `textPrimary`, `avatarIcon` times the disc's width, centred on that plain disc. Focused: the [FocusRing](#components), round; the disc never inverts. The current profile or picture, where several show, has a mark at the bottom right of the disc's bounding box: a `playerDot` disc in `accent` with `check` in `textOnAccent` at `chevronSize`, `focusGap` of the surface's colour around it, drawn over the focus ring. |
| **ProfileTile** | A column: an Avatar, then `space3` under it the profile's name in label type, centred, `textSecondary` (`textPrimary` when focused), on at most two lines, broken between words, with an ellipsis. Profiles places the row as if a name took two lines, whatever they are, so that a profile added or removed never moves it; "Who's playing?", whose profiles do not change while it is open, is as high as its names need. The column is min(`profileTile`, (A − 7 × `profileTileGap`) / 8) wide (`Metrics.profileTileWidth(available)`), where A is the width available, so eight tiles fit one row and the size does not depend on their number; the disc is the column less `focusGap` + `focusRingWidth` and what `tileFocusScale` adds to it on each side, so the focus ring stays inside the column. In Profiles, A = W − 2 × `marginX`; in "Who's playing?", A = W − 2 × `marginX` − 2 × `space6`, the card is as wide as its discs and its padding, so the first disc is at the x of the header and the last one ends at the padding; with two profiles it keeps the width of three, or that of its title when it is longer, and the row is centred in it. Widths are under this table. "Add a profile" is the same column, its disc holding the icon `plus` in `textPrimary`, in the same box. More than eight tiles, which only a recovery of lost profiles can produce ([ADR 0029](../adr/0029-player-profiles.md)), keep the size of eight: the row then starts at its first tile and scrolls as Home's recent row does, the focused tile fully visible with an edge of the next one. |
| **Row** | As high as its text and at least `rowHeight` ([Room for text](#room-for-text)), radius `radiusMedium`, padding `rowPadding`, label in body type, value right in `textSecondary`. A Row may carry a leading icon at `iconRow` in the colour of its label, `iconGap` before the label. Navigation entries carry one (every entry of quick access, the power menu, the rows of a profile's page); value rows (a setting with its value, a toggle, a choice in a list) outside quick access do not; device rows keep their device-type icon, a network's row has its [signal icon](content.md#the-network-list), and a row about a game starts with its art at `rowArt` ([Art and icons, or text alone](#art-and-icons-or-text-alone)). Focused: `bgElevated` background and a frame `focusFrameWidth` wide in `focusRing` along the inside of the row's edge; the label, icons and controls keep their colours, and the value becomes `textPrimary`. On a surface that is already `bgElevated` (a dialog) the frame alone marks it. A single choice is drawn one way everywhere: the chosen row shows `check` on the right in the colour of a value; there are no radio or check-box icons. A value that cycles shows `caret-left` and `caret-right` when focused, `space2` from the value, in the value's colour; a row that opens a page ends with `caret-right` in the value's colour; chevrons are icons at `chevronSize`, drawn `chevronOffset` to the right so that the glyph's stroke ends on the right edge of a toggle or value in the other rows. In a panel (quick access, sort and filter) a value is at most `panelValueMaxWidth` wide, less where its label leaves less room; a label is never elided for its value. A value that does not fit beside its label, with the chevrons it has when focused, goes under it in caption type, still at the right, on as many lines as it takes, and the row grows. In a list to choose from, where a second line tells an entry from its like, the value goes down to that line instead, before the label is shortened. A row may have both a value and a toggle: the value stands `space3` before the toggle. A row that destroys something (Close game, Remove game, Factory reset) looks like any other: its label names the action and a dialog asks before anything is lost. Which layer shows focus is in [navigation.md](navigation.md#layers). |
| **SectionHeader** | Caption type in `textTertiary`, sentence case, `space4` under the rows before it and `space2` above the first row it heads. It replaces a separator line: sections are told apart by their header, never by a rule. |
| **Toggle** | `toggleWidth` x `toggleHeight` track; on: `accent` track, `textOnAccent` knob. |
| **Slider** | Track `sliderTrack` high in `strokeStrong`, fill `accent`, knob `sliderKnob`. Steps of 5 %. |
| **Level row** | A Row for Volume and Brightness: icon (`iconRow`), `iconGap`, a Slider track filling the remaining width, then the value, right-aligned in a column at least `sliderValueWidth` wide that also holds "Muted", tabular figures. The text label is not drawn and stays the row's accessible name. All tracks start at the same x. Focused as a Row; the slider keeps its colours. |
| **ProgressBar** | Track `meterHeight` high in `strokeStrong`, fully rounded, fill `accent`, no knob; when it reports a share, the percentage beneath in label type, `textSecondary`, tabular figures (update, installation, import); the storage bar shows no percentage. In a Row or on a tile, it is `sliderTrack` high and has no percentage beneath. |
| **Speed graph** | On the page of downloads only, in its right column: the last minute, filled in `strokeStrong` under a line in `accent`, the speed above it at the left in label type with tabular figures and the period at the right in `textSecondary`. Redrawn once a second, while the page shows. |
| **Button** | At least `buttonHeight` high, pill (radius `buttonHeight` / 2), label type, label centred, horizontal padding `buttonPadding`, at least `buttonMinWidth` wide; buttons stacked with other buttons are all as wide as the longest label among them asks, at least `buttonStackWidth` and at most the width of their column. A label longer than its button wraps, and the button grows ([Room for text](#room-for-text)). A button's fill at rest is `stroke`, whatever it does. Focused: `focusFill` with `textOnFocus` text. The main action of T11 has its icon at `iconRow` before its label, `space3` apart; no other button has one. |
| **ActionRow** | The actions of T11, `space6` apart (`space5` on a small screen): a Button with its icon, then round buttons drawn as SystemButtons, each with its name of one or two words centred `space3` under it in label type, `textSecondary`, `textPrimary` when focused. |
| **Key** | A share of the [keyboard](keyboard.md) less `keyGap`, radius `radiusMedium`. Characters, Space and the ":" key of an address are `bgElevated`, the other keys `bgRaised`. A character, that ":" included, is in heading type; "Space", "Done", the name of the arrangement and that of the other page in label type; the rest are icons at `iconRow`, alone, as on any keyboard. The button that presses the key stands before them, `space2` apart. Pressed: `focusFill` with `textOnFocus` at once, back in `durationFast`. Focused: the same fill with the FocusRing, which leaves while the key is held. Shift shows an outlined arrow when off and a filled one for one capital; locked, it stays drawn as pressed, its arrow underlined. The forms of a letter are keys on a `bgOverlay` strip, the keyboard under them dimmed as by `scrim`. |
| **Text field** | `textFieldWidth` wide and at least `textFieldHeight` high, radius `radiusMedium`, `bgRaised`, outline `strokeStrong`, padding `rowPadding`; the text on one line in heading type, scrolled to keep the caret in sight; a still caret `focusFrameWidth` wide in `accent`. The message, in `textPrimary`, and the line under it, in `textSecondary`, are in label type, `space3` from it. |
| **Callout** | What one button of the controller does, on T9 Controller: `bgRaised`, radius `radiusMedium`, the button's glyph in `textSecondary` on the side of the drawing and the text beside it, aligned to it; focused, as a Row. Its line, in `textDisabled`, leaves level and goes straight to the button, where it ends in a dot in `textTertiary`; focused, both are in `focusRing`. A callout that takes no focus has no background and is in `textTertiary`. |
| **Controller drawing** | A [vector drawing](assets.md) of the controller, its colours replaced: body `bgElevated`, buttons `bgRaised` with an outline in `textTertiary`, tops of the sticks and shoulders `stroke`, edges `textDisabled`, signs `textSecondary`. The focused button is filled with `focusFill`, its sign in `textOnFocus`. A machine without a free drawing is drawn with simple shapes in the same tones: case `bgElevated` edged in `textDisabled`, its screen `bgBase`, buttons `bgRaised` with an outline in `textTertiary`, tops of the sticks and tabs of the shoulder and back buttons `stroke`, what cannot be changed (trackpads, system buttons) outlined in `textDisabled`, letters `textSecondary`. |
| **Dialog** | Width `dialogWidth` ("Who's playing?": [ProfileTile](#components)), radius `radiusDialog`, padding `space6`, `bgElevated`, over `scrim`. Header of a dialog about a game or a profile: its art (radius `radiusMedium`) or its avatar at `dialogArt`, then, `space4` after it and centred on it, the title on at most two lines and an optional subtitle in label type, `textSecondary`, on at most two lines. A subtitle that names what comes next (the game to play, the profile to switch to) starts with its art (radius `radiusSmall`) or its avatar at `rowArt`, `space3` before the text and `space2` under the title. Then, `space5` apart (`space6` in "Who's playing?", whose discs have a focus ring), the body in `textSecondary` and the buttons from the body's x across the content width (two buttons: (content − `space3`) / 2 each; one button: the whole width), safe button focused. |
| **Panel** | Full height, `overlayPanelWidth` from the left (quick access: from the right), `bgOverlay`, padding `panelPaddingX` by `panelPaddingY`. Header: the game's art at `panelArt` when the panel is about a game, title in heading type (the game's title or the panel's name, as "Sort and filter"), then up to two meta lines (play time first, then the last session), each `captionLine` high in caption type, `textSecondary`. Under the header, while the list scrolls, a fade in `bgOverlay` is fully opaque at the header's bottom edge and transparent `panelFade` below it, so a row under the header is never hard-clipped. The list scrolls as in [navigation.md](navigation.md#within-a-screen); in quick access the header (its game block included) and the bottom row are fixed and only the entries scroll between them. The focused row stays at least `panelFade` + `space4` above the panel's hints. The panel's hints sit inside it, bottom left, at `panelPaddingX` from the left and `marginBottom` from the bottom (quick access: one bottom row, the hints right-aligned); the screen's hint bar is hidden while a panel is open. No footer. The quick access header is the status bar's right group, right-aligned at `marginX` from the panel's right edge, the status bar's own right inset, not at `panelPaddingX`, so that it sits exactly where the status bar's group sits. |
| **Tabs** | Label type; pill with `tabPaddingX`, `tabPaddingY`; the active tab is a `bgElevated` pill with its label in `textPrimary`, the others a `textSecondary` label with no pill; L and R glyphs at the ends, at `glyphSize`, `space3` from the tabs, which are `space2` apart. Tabs with icons (the sections of Settings) are their icons alone, but the open one, whose icon goes with its label; on a [small screen](templates.md#small-screens) they are centred between the glyphs, which are at both margins. Tabs that do not all fit scroll between the glyphs, which stay, with the active tab in the middle as far as the ends allow and a `space6` fade on each side where tabs are hidden. A tab never takes focus and never uses `focusFill`: only the focused element does. |
| **ButtonGlyph** | The [Kenney Input Prompts](assets.md) image for the button on the active controller family, or for its position when the family is unknown ([Button glyphs](interaction.md#button-glyphs)), its drawing `glyphSize` high without the margin of the file. |
| **HintBar** | Bottom right at `marginBottom`; a ButtonGlyph in `textPrimary`, `hintGlyphGap`, its label in label type; `hintGap` between hints; primary action last, but in text entry ([keyboard.md](keyboard.md#controller)). At most three hints (a hint is one label, so "L2 R2 Page" counts as one; a screen that already shows three leaves a fourth action unhinted). One glyph per button: L2 and R2 are two glyphs. Directional hints use the D-pad glyph (horizontal or vertical variant), never arrow characters. A hint never names an action without a focused target ([interaction.md](interaction.md#button-glyphs)). None on the remote of a television, which an app can be driven with. |
| **Notice** | Bar, radius `radiusMedium`, `bgElevated`, at least `noticeHeight` high with `space3` of padding above and below the text, `space4` at the sides, at most `noticeMaxWidth` wide, notices stacked together sharing the width of the widest; a status icon at `iconSize` in the tone's colour, in an `iconSize`-wide box so that the sentences align, then one sentence in label type. Top right of the primary output at `marginTop`, the level indicator's place, or left of the panel while quick access is open; stacked notices go downward `space2` apart. Rules and placement in [feedback.md](feedback.md#notice-rules). While a notice covers the status bar's right group, the group is hidden, as under the level indicator. |
| **LevelIndicator** | Bar `levelIndicatorWidth` by `noticeHeight`, `bgElevated`: icon, a track (`sliderTrack`, `strokeStrong`, `accent` fill, no knob), the value in label type. Rules in [feedback.md](feedback.md#volume-and-brightness). |
| **StatusBar** | `statusBarHeight` at `marginTop`; on the left, the screen's title (T2, T3, T9, T10), the profile button on Home; on the right, on Home only ([status area](experience.md#home)), the airplane icon (in [airplane mode](content.md#airplane-mode) only), the Wi-Fi icon (only while connected by Wi-Fi, [feedback.md](feedback.md#network)), the battery and the time, in that order from left to right, the battery percentage in `textSecondary` and the time in `textPrimary`, both at `clockSize`, the time in proportional figures. Dimmed, not hidden, while a panel is open; quick access has the same group (airplane mode, Wi-Fi when connected, battery, time) in its own header, over every screen, and covers Home's with it, at the same place and the same right inset `marginX`. |
| **Spinner** | The `circle-notch` icon at `iconSize`, `textSecondary`, one turn per `spinnerPeriod`; once shown, it stays at least 500 ms, a timer of the Rust state. On a launching tile, and on the disc of a profile whose [change](content.md#profiles) waits, it is drawn in `textPrimary` over `scrim` covering the tile or the disc, so it reads on any art. |
| **ScrollIndicator** | A bar `scrollIndicatorWidth` wide, radius `scrollIndicatorRadius`: track `stroke`, thumb `textTertiary`, thumb length proportional to the visible part of the list. Shown only when a list overflows, `scrollIndicatorGap` to the right of the list it scrolls; in the library grid (T2), the import list (T4) and a list in a dialog (T6), where it is `space3` away. |
| **Jump letter** | `jumpLetter` square, `bgOverlay`, display type, centred on the grid. While it shows (600 ms), a `bgBase` scrim at 40 % covers the grid under it. |
| **StepDots** | First boot and import steps: `stepDot` circles in `strokeStrong`, the current one a pill `stepDotActive` wide in `accent`. |
| **Wordmark** | The word "Hearth" in the interface typeface, `wordmarkSize`, `textPrimary`. It is the only brand element: Hearth has no logo. |

Column and disc of a ProfileTile, computed from the formula above with the room around the disc rounded up to a whole pixel, in units:

| Window | Interface size | Profiles: column, disc | "Who's playing?": column, disc | Card with eight profiles, of the width between the margins |
|---|---|---|---|---|
| 1280x800 | Standard | 185, 158 | 173, 146 | 1565 of 1600 |
| 1280x800 | Large | 157, 131 | 144, 119 | 1340 of 1375 |
| 1280x800 | Larger | 136, 111 | 124, 99 | 1169 of 1201 |
| 1280x720, 1920x1080 | Standard | 192, 166 | 192, 166 | 1720 of 1792 |
| 1280x720, 1920x1080 | Large | 179, 152 | 167, 141 | 1515 of 1542 |
| 1280x720, 1920x1080 | Larger | 154, 129 | 142, 118 | 1321 of 1349 |

The default name fits on one line in the narrowest of them: "Profile 8" is 117 wide in label type (measured in Manrope).

## Icons

Phosphor, in its fill style, at `iconSize` (`iconRow` in a Row) and in the colour of the text beside them. The glyphs that are only lines have no useful fill and use the bold style: `arrow-clockwise`, `bluetooth`, `caret-left`, `caret-right`, `check`, `circle-notch`, `dots-three`, `download-simple`, `globe`, `plus`, `power`, `wifi-high`, `wifi-low`, `wifi-medium`, `wifi-none` and `x`. Three are used in both: `arrow-fat-up-bold` names the outline of `arrow-fat-up`, and `caret-left-fill` and `caret-right-fill` the solid carets, which the keyboard has because its symbols include < and >. Icons mark navigation entries (leading icon of a [Row](#components) at `iconRow`), device rows, network rows, the system row, Home's bottom left (controllers and display mode), the quick access bottom row (display mode), the status bar, status in notices and the subject of an empty or failed screen. [Art and icons, or text alone](#art-and-icons-or-text-alone) says when a new element takes one. The shell refers to an icon by its Phosphor name:

| Use | Name |
|---|---|
| Library; Settings > Games | `squares-four` |
| Add, on home | `plus` |
| Transfers; notices of an import; "Download", among an item's actions | `download-simple` |
| Controllers (status bar on T4, Home's bottom left, Settings section, pairing row) | `game-controller` |
| Keyboard, in the row of a device | `keyboard` |
| Wi-Fi connected (status area) | `wifi-high` |
| Airplane mode (status area, quick access) | `airplane` |
| Settings > Network | `network` |
| Signal of a network, from none to strong | `wifi-none`, `wifi-low`, `wifi-medium`, `wifi-high` |
| Network that asks for a password | `lock-simple` |
| Display mode: External, This screen, Both | `monitor`, `device-tablet`, `devices` |
| Other consoles, the subject of a page without any | `devices` |
| "More", the last of an item's actions | `dots-three` |
| Settings; Settings > System | `gear-six` |
| The main action of an item: Play, Resume | `play` |
| Quick access: Screen | `monitor` |
| Quick access: Layout | `columns` |
| Quick access: Change disc | `disc` |
| Quick access: Close game | `x` |
| Quick access: Sleep | `moon` |
| Quick access: Power | `power` |
| Mark of a tile whose device is off | `power` |
| Power menu: Sleep, Restart, Power off | `moon`, `arrow-clockwise`, `power` |
| Options of a transfer: Pause, Resume and Continue, Try again, Remove | `pause`, `play`, `arrow-clockwise`, `trash` |
| Power menu: Home, to build | `house` |
| "Sort and filter" on a small screen, where it has no words | `arrows-down-up` |
| The page of a game: Close, Favourite, Buttons, Remove | `x`, `star`, `game-controller`, `trash` |
| Avatar of a profile without a known picture | `user` |
| Add a profile; "My list", among an item's actions | `plus` |
| A profile's page: Name, Picture, Delete profile | `pencil-simple`, `user`, `trash` |
| Settings > Language and region | `globe` |
| Battery in five steps, charging | `battery-empty`, `battery-low`, `battery-medium`, `battery-high`, `battery-full`; `battery-charging` |
| Volume, muted; Settings > Sound | `speaker-high`, `speaker-x` |
| Brightness | `sun` |
| Bluetooth | `bluetooth` |
| Headphones; USB drive, in a row or as the subject of a failure | `headphones`; `usb` |
| Display; Settings > Display | `monitor` |
| Storage, the subject of a failed write included; Settings > Storage | `hard-drive` |
| Information, warning, failure, success | `info`, `warning`, `warning-circle`, `check` |
| Spinner | `circle-notch` |
| Row that opens a page; value that cycles | `caret-right`; `caret-left` and `caret-right` |
| Chosen row of a single choice; in place of its own icon, a round button that is on (airplane mode, favourite), on a small screen | `check` |
| Keyboard: Backspace; caret left, right | `backspace`; `caret-left-fill`, `caret-right-fill` |
| Keyboard: Shift off, one capital, locked | `arrow-fat-up-bold`, `arrow-fat-up`, `arrow-fat-line-up` |
| Keyboard: show, hide the password | `eye`, `eye-slash` |

Feature specifications name icons by these Phosphor names only.

### Art and icons, or text alone

For each element, ask whether a picture would help the player find it among several from a couch. If it would not, keep text alone: a picture that is vague, repeated or everywhere makes nothing stand out.

**A thing that has a picture shows it.** The picture is the same on every screen.

- A game that is the subject of a row, a card, a dialog or a panel shows its art or, without art, its plain tile. A notice keeps its status icon or player dot instead.
- A player profile shows its avatar beside its name, in a dialog's title and subtitle included. The profile that a notice is about is not named, and the notice keeps its status icon.
- In a row, a connected controller shows its [player dot](#sizes), and any other device (headphones, display, USB drive) the icon of its type. So does every row of a list of paired devices, connected or not, so that its icons align.
- In a row, a Wi-Fi network shows the icon of its signal.

**An entry of a first-level list has an icon**: the system row, the sections of Settings, quick access and the power menu. A new list of that kind follows them.

**A stage (T4) that is empty or reports a failure** shows the icon of its subject once, above its title.

**Everything else is text alone**, in particular:

- the rows of a page inside a settings section, whose section already has the icon; the player reads their values;
- choices in a list of values, headings, buttons that carry a verb (but the actions of an item, [ActionRow](#components)), and body text. A warning line under a list or a control has the `warning` icon; the body of a dialog has none;
- anything without an obvious icon: if none comes to mind within five seconds, use none.

**In every case:**

- An icon stands beside its label, never instead of it. Exceptions: the system row, which labels its focused button; the mark of a tile, whose words are in the facts of the focused tile; the status bar and the quick access header; Home's bottom left; on a small screen, the sections of Settings that are not the current one and the library's "Sort and filter"; the level and bottom rows of quick access; the level indicator; the spinner; the [keyboard](keyboard.md)'s keys that every keyboard marks with a symbol.
- The rows of one group (under one SectionHeader, or between two gaps) all have a picture, or none has.
- An icon stands for the subject or action that the [icon table](#icons) gives it. On one screen it repeats only for the same subject, such as several displays.
- Colour is never the only sign of a state.

**Reasons.**

- Apple asks for menu icons "sparingly and with purpose", on all the items of a group or on none, and for no icon where none clearly represents the item ([Menus](https://developer.apple.com/design/human-interface-guidelines/menus)).
- Microsoft gives icons to the most used items and to standard symbols, because cryptic icons "create visual clutter" ([Menu flyout and menu bar](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/menus)).
- The Nielsen Norman Group finds that few icons are understood by everyone, asks for a visible text label, and gives the five-second test ([Icon Usability](https://www.nngroup.com/articles/icon-usability/)).
- The PS5 has icons on its settings sections, none on the rows of its Storage page, and art in its list of games ([captures](https://www.techadvisor.com/how-to/game/delete-games-ps5-3801253)). The Switch shows art and icon buttons on its home, and lists its settings sections as text ([captures](https://www.techradar.com/how-to/how-to-enable-dark-mode-on-nintendo-switch)). Hearth follows the PS5 for the sections.

## Game picture

`hearth-emu` draws the area around the game's picture in the frame it presents ([ADR 0016](../adr/0016-game-host-draws-around-the-picture.md)); the setting that chooses it is in [experience.md](experience.md#the-game-picture). These values are read by the game host, not by QML:

| Value | Amount | Meaning |
|---|---|---|
| Black bars | `#000000` | The default. True black, not `bgBase`, so the bars disappear on OLED panels and match a television's own borders. |
| Fill blur | 0.03 × output height | Standard deviation of the Gaussian blur, in output pixels, applied to the game's own frame scaled to cover the game's toplevel; each toplevel's fill stops at its edge. Computed on a copy downsampled by 8 and scaled back, so the cost does not grow with the output's size. |
| Fill brightness | 0.4 | The blurred frame is multiplied by this value, so the picture stays the brightest thing on screen. |

## Motion

Motion answers the player. It shows that the press was felt, where the focus went and what came of it, and it never decorates. These rules hold everywhere:

- **Nothing waits for a motion.** Input acts at once, on the state of the shell, and every motion turns back from wherever it is.
- **Only an answer bounces.** What the player does may overshoot and settle: the focus, a press, an edge, a launch, a panel or a dialog that opens, a toggle. A notice drops in the same way, because it calls the player. Everything else fades or slides without overshoot, and nothing moves on its own: no loop but the spinner and a progress bar without an end to show, no glow, no breathing.
- **One event, one answer.** The motion and the sound of an event start together.
- **The more often it happens, the less it shows.** Moving the focus is small and quiet; launching a game is the largest movement and the loudest answer of the interface.
- **While a game is in front the interface does not move**, except for a notice.

| Token | Duration | Use |
|---|---|---|
| `durationFast` | 100 ms | Change of colour, a level that moves; half of it, the push at an edge |
| `durationLeave` | 90 ms | Fade of a screen, a dialog or the panel of a game that leaves |
| `durationBase` | 160 ms | Fade of quick access and notices, and of a panel or a dialog that opens |
| `durationSlow` | 240 ms | Screen changes, home that goes black around a launch, and the cover that opens on its game |
| `pressTime` | 75 ms | How long a pressed element is pushed in |

Entering uses `easingEnter` (OutCubic), leaving `easingExit` (InCubic), moving `easingMove` (InOutCubic). A screen or a page that takes the place of another never shows through it: the one that leaves fades out as it was, focus and hints included, then the next one fades in (`Pages`). The pages are drawn through a picture for it, whose cost on a real GPU is unverified. A panel or a dialog also leaves as it was. The home-to-game cross-fade belongs to the compositor.

| Answer | Movement | Spring |
|---|---|---|
| Focus | The ring moves at once. A tile, a profile or a picture to choose grows to `tileFocusScale`, a system button or the profile button to `buttonFocusScale`; the one left goes back | `lift` |
| Press | A on an element that acts: it shrinks to `pressScale` of its size for `pressTime`, a row to `rowPressScale`. A key of the keyboard inverts instead, and where A leaves the screen or its dialog, the change of screen is the answer | `lift` |
| Edge | What holds the focus is pushed by `boundaryNudge` in the direction pressed; down for B with nowhere to go. Once per press, however long it is held | `nudge` |
| Launch | The cover leaves its tile for the centre of the screen, `launchCover` wide, while home goes black behind it. When the game is in front, it grows to `launchScale` as it fades out. When home shows again, it goes back to its tile the same way. Nothing waits for it: a game that is ready shows, wherever the cover is | `panel` |
| Panel | Travels `panelSlide` from its edge as it fades in, and goes back the same way | `panel` |
| Dialog | Grows from `dialogScale` as it fades in | `lift` |
| Toggle, level | The knob of a toggle slides over; that of a level follows it, and is `knobScale` larger while it changes | `lift` |
| Notice | Drops by `noticeDrop` as it fades in | `lift` |
| Scroll | A list follows the focus | `scroll` |

A spring is a pair of `SpringAnimation` values. Its stiffness is 62.5 times `spring`, and its damping ratio 31.25 times `damping` over the square root of that stiffness: under 1 it overshoots.

| Tokens | Values | Damping ratio |
|---|---|---|
| `liftSpring`, `liftDamping` | 9.9, 0.49 | 0.62 |
| `panelSpring`, `panelDamping` | 9.9, 0.62 | 0.78 |
| `nudgeSpring`, `nudgeDamping` | 14.4, 0.48 | 0.50 |
| `scrollSpring`, `scrollDamping` | 6.7, 0.54 | 0.82 |

| Token | Value |
|---|---|
| `tileFocusScale`, `buttonFocusScale` | 1.04, 1.08 |
| `pressScale`, `rowPressScale` | 0.96, 0.985 |
| `launchScale` | 1.5 |
| `coverFillShare` | 0.9, the least part of a cover that shows when it fills its [tile](#components) |
| `themeHeight` | 1440, the most lines that the picture of a [theme](content.md#themes) is read at: those of the files, but for the smallest |
| `dialogScale`, `knobScale` | 0.94, 1.22 |
| `liftEpsilon` | 0.0005, how near its end a change of size stops |

Reduced motion (Settings > Display): nothing changes size, travels or springs. Fades and changes of colour remain, and the ring, the frame and the inverted fill still show the focus.

The values were chosen by the project owner on a filmed prototype of three strengths, and are unverified on a real GPU.

Other values in `Tokens`:

| Token | Value | Use |
|---|---|---|
| `idleDimLevel` | 0.3 | Picture level while idle-dimmed ([lifecycle.md](lifecycle.md#idle)) |
| `spinnerPeriod` | 1000 ms | Spinner turn |

## Sound

Every interface sound is one of Google's [Material sound resources](assets.md) or, for the three moments that carry the console, the start, a launch and the return from a game, one of [Click & Chime](assets.md): two chimes and a kalimba. They are decoded once to WAV (48 kHz, 16-bit), loaded in memory and played by the shell through one PipeWire stream, its loudest sample at the peak below. The silence some files begin with is skipped, so that a sound answers the press at once. A replacement comes from the same set as the sound it replaces.

The sounds are cheerful and soft: short, rounded notes, most of them of one major chord, rising to accept, falling to go back, without shrill highs. A set that is dark, slides down or sounds minor makes the interface gloomy. The project owner chose both sets by ear, each among four, played at equal loudness over the same film of the shell. The Material sounds are provisional: too close to a phone, they are to be reworked sound by sound ([#140](https://github.com/hearth-console/hearth/issues/140)).

Sounds with the same peak are not equally loud, so the peak is what gives each the loudness of its rank: that of its loudest 100 ms, weighted as in ITU-R BS.1770. The more often a sound plays, the quieter it is, and the rarest, the start and the launch, stay at least 10 LU above the focus. The tests of the shell measure it. The levels lean towards quiet and are still to be judged by ear on real speakers. A sound is heard for as long as it stays within 20 dB of its loudest.

| Sound | File | Heard for | Loudness | Peak | When |
|---|---|---|---|---|---|
| move | `navigation_forward-selection-minimal.wav` | 58 ms | −39 LUFS | −26.4 dB | Focus moves, left and right or a level key change a value, or a key of the keyboard is pressed; at most one per 50 ms during repeat |
| boundary | `ui_tap-variant-01.wav` | 28 ms | −36 LUFS | −24.4 dB | Edge or limit of a level reached |
| accept | `notification_simple-01.wav` | 131 ms | −33 LUFS | −25.7 dB | A on any element, or Y that resets the [buttons of a game](content.md#buttons-of-a-game) |
| back | `navigation-cancel.wav` | 150 ms | −33 LUFS | −19.8 dB | B, or HOME that leaves a screen |
| tab | `navigation_hover-tap.wav` | 22 ms | −36 LUFS | to set | L1, R1, L2, R2. Not implemented |
| toggle | `state-change_confirm-up.wav` | 342 ms | −33 LUFS | −25.4 dB | A toggle switches, or a game to import is chosen or left out |
| panel open, close | `ui_unlock.wav`, `ui_lock.wav` | 70 ms, 90 ms | −33 LUFS | −22.9 dB, −18.4 dB | Quick access, the page of a game, sort and filter, and the power menu, which closes with `back` |
| launch | `reward_chime_01.wav` | 1160 ms | −29 LUFS | −23.1 dB | Launch begins |
| home | `kalimba_note_03.wav` | 460 ms | −31 LUFS | −26.8 dB | HOME leaves a game, from quick access too |
| notice | `notification_simple-02.wav` | 360 ms | −30 LUFS | −21.4 dB | A notice of information or warning appears |
| error | `alert_error-03.wav` | 112 ms | −30 LUFS | −19.3 dB | A notice of failure appears |
| boot | `reward_chime_06.wav` | 1300 ms | −27 LUFS | −20.2 dB | The first screen after power on shows, whichever it is ([lifecycle.md](lifecycle.md#boot)) |

Interface sounds follow the system volume and can be turned off in Settings > Sound. The sounds follow the controller. While a game has it, the interface is silent, notices included; while quick access is open over a game the controller is the menu's, and its sounds play.

An input makes one sound at most: that of a notice, before that of the press. A press that changes nothing is silent, and B or HOME at the edge of Home sounds as an edge. Quick access and the page of a game close with `panel close`, unless HOME leaves a game under them, any other layer with `back`. HOME during a launch is silent, unless it closes a layer over it. A sound asked for while the same one plays starts it again; different sounds mix. The stream is active only around a sound, so the output can go to sleep, and a sound that no output took within 500 ms is dropped.

## Accessibility

Interface size (three steps, Settings > Display), reduced motion, interface sounds off, and every hint also reachable through the visible focused element. Focus is visible by a frame, a ring or an inverted fill, not by colour alone.
