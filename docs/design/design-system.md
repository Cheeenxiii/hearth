# Design system

Hearth draws no art of its own: the typeface, icons, button glyphs and sounds are existing works under free licences, listed with their sources in [assets.md](assets.md). The only shapes the shell draws are interface primitives (rectangles, rounded rectangles, rings, bars).

The QML module `Hearth.Design`, in the `hearth-design` crate shared by the shell and the recovery client ([ADR 0015](../adr/0015-text-is-a-client-surface.md)), implements this document: `Tokens`, a singleton for colour, type families and motion, and `Metrics`, one per window, for every size. It owns the values; the token names are given here so the two can be compared, and a disagreement is a defect. QML elsewhere uses these names and never a literal colour, size or duration. Input timing (navigation repeat) and the spinner's timing are state, owned by the Rust shell ([interaction.md](interaction.md#navigation-repeat), [Spinner](#components)).

## Units and scaling

Sizes are designed on a 1080-line screen. Each window creates `Metrics { viewHeight: height; uiScale: <setting> }` and every size is multiplied by `unit = viewHeight / 1080 × uiScale`. A 7-inch 1280x800 panel at arm's length and a 55-inch 1080p television at couch distance cover about the same visual angle, so the same layout serves both; the width varies with the aspect ratio (1728 units on 16:10, 1920 on 16:9, 1440 on 4:3) and layouts flow horizontally. Vertically, screens are anchored from the bottom (hint bar, then system row, then recent row) and the title of the focused tile sits above the recent row, so a larger interface size takes space from the empty top first: at Larger (1.3) a 1080-line screen is 831 units high and the home screen still fits. `uiScale` is the "Interface size" setting, owned by the shell's settings: Standard 1.0, Large 1.15, Larger 1.3. Type sizes are rounded to whole pixels; the smallest, caption, is 14 px on a 1280x800 panel.

## Colour

Dark only, and neutral: a console is used in dim rooms and next to game art, so the interface is a graphite frame with white type and no hue of its own. Colour on screen comes from the games' art and from status (danger, success, warning), never from decoration. One theme means one baseline per screenshot test.

| Token | Value | Use |
|---|---|---|
| `bgBase` | `#101113` | Screen background |
| `bgRaised` | `#18191c` | Large surfaces on the background |
| `bgElevated` | `#222428` | Dialogs, notices, system buttons at rest, selected navigation row |
| `bgOverlay` | `#18191c`, opaque | The HOME menu and other panels |
| `scrim` | `#000000` at 60 % | Drawn by the shell behind dialogs and behind the panels it opens itself (game options, sort and filter); under the HOME menu the compositor dims with `scrimLight` instead, and under the no-controller state it dims with `scrim` ([technical need](technical-needs.md#overlay-dim-level)). The scrim and the surface colours alone separate a layer from what is under it: nothing in Hearth casts a shadow |
| `scrimLight` | `#000000` at 30 % | The lighter dim the compositor draws over every output under the HOME menu, so that the paused game stays recognisable |
| `stroke`, `strokeStrong` | white at 8 %, 16 % | Outlines, the T3 divider, slider tracks |
| `textPrimary` | `#f2f3f5` | Text |
| `textSecondary` | `#b3b6bc` | Values, secondary text |
| `textTertiary` | `#9a9ea5` | Captions and section headers |
| `textDisabled` | `#5a5d63` | Label of a button or row that cannot act yet (still focusable); never the only text that explains why |
| `accent` | `textPrimary` | The interface's only emphasis, white: toggles on, slider and progress fill, current step, player numbers, the "Paused" badge |
| `textOnAccent` | `bgBase` | Text on `accent` |
| `focusRing` | `#ffffff` | Focus ring |
| `focusFill`, `textOnFocus` | `textPrimary`, `bgBase` | Focused rows and buttons invert |
| `danger`, `dangerOnFocus` | `#ff6b6b`, `#b3261e` | Destructive entries |
| `success`, `warning` | `#5fd38d`, `#f2c14e` | Status |

Contrast of each text colour on the surfaces it is used on (WCAG 2 ratio; `bgOverlay` has the colour of `bgRaised`):

| Text | `bgBase` | `bgRaised`, `bgOverlay` | `bgElevated` |
|---|---|---|---|
| `textPrimary` | 17.0 | 15.8 | 14.0 |
| `textSecondary` | 9.3 | 8.7 | 7.6 |
| `textTertiary` | 7.0 | 6.5 | 5.8 |
| `danger` | 6.8 | 6.3 | 5.6 |
| `success` | 10.1 | 9.4 | 8.3 |
| `warning` | 11.3 | 10.5 | 9.3 |
| `textOnFocus` on `focusFill` | 17.0 | | |
| `dangerOnFocus` on `focusFill` | 5.9 | | |

On `focusFill` only `textOnFocus` and `dangerOnFocus` are used ([Row](#components)).

`textDisabled` (2.9 on `bgBase`) marks a button or row that cannot act yet (it stays focusable, and A on it shows the reason in a notice), always next to a line in `textSecondary` that says why. Colour is never the only signal: focus also changes fill or adds a ring, and a destructive entry names its action and asks for confirmation.

## Type

Atkinson Hyperlegible Next for Latin scripts, chosen for legibility at a distance: it was designed by the Braille Institute to keep similar characters (I l 1, O 0, rn m) apart, which matters on a television across a room. Noto Sans covers Greek and Cyrillic, Noto Sans CJK and Noto Sans Arabic the other scripts, all through fontconfig fallback. Two weights: regular 400 and bold 700. Game titles are laid out with their own direction (a right-to-left title right-aligns in its box); the whole interface mirrors when the interface language is right to left (`LayoutMirroring`).

| Style | Size / line (units) | Weight | Use |
|---|---|---|---|
| display | 64 / 72 | bold | First boot titles, the companion's title |
| title | 40 / 48 | bold | Screen titles, dialog titles |
| heading | 34 / 42 | bold | Panel titles, settings page names, generated tile titles |
| body | 26 / 34 | regular | Rows, body text |
| label | 22 / 28 | regular | Hints, tabs, tile titles, values |
| caption | 19 / 24 | regular | Secondary lines, section headers (sentence case) |

In `Tokens`, the family is `fontFamily` and the weights `weightRegular` and `weightBold`; in `Metrics`, each style has `<style>Size` and `<style>Line` (`displaySize`, `displayLine`, and so on).

Figures: clocks (status bar, companion clock) and dates use proportional figures (`pnum`). Values that update in place (level percentages, progress, sizes, stick values) use tabular figures (`tnum`), so they do not shift as digits change. Atkinson Hyperlegible Next, in the Google Fonts build named in [assets.md](assets.md), offers `pnum` and `tnum` and no alternate zero (no `zero`, `ss01` or other stylistic feature), so display sizes keep the font's own zero. Text is in sentence case everywhere, headers included.

## Spacing and shape

Spacing, margins and radii are in [Sizes](#sizes); buttons and pills are fully rounded.

## Sizes

Every size in `Metrics`, in units of the 1080-line design space. Type sizes and `clockSize`, `wordmarkSize` and `companionClockSize` are rounded to whole pixels.

| Names | Units | Use |
|---|---|---|
| `space1` to `space7` | 4, 8, 16, 24, 32, 48, 64 | Spacing steps |
| `marginX`, `marginTop`, `marginBottom` | 64, 40, 36 | Screen margins |
| `radiusSmall`, `radiusMedium`, `radiusLarge`, `radiusDialog` | 8, 16, 22, 28 | Badges; rows and notices; tiles; dialogs and the system row's group |
| `focusGap`, `focusRingWidth` | 4, 5 | Focus ring |
| `homeTile`, `homeTileGap` | 304, 28 | Home recent row; a focused tile keeps its size |
| `homeRowGap`, `systemRowBottom` | 74, 146 | Home vertical rhythm, from the bottom |
| `libraryTile`, `libraryGapX`, `libraryGapY` | 228, 32, 92 | Library grid, left-aligned at `marginX`; `libraryTile` is the minimum tile width: with n = floor((W − 2 × `marginX` + `libraryGapX`) / (`libraryTile` + `libraryGapX`)) columns, the tile is (W − 2 × `marginX` − (n − 1) × `libraryGapX`) / n wide (`Metrics.libraryColumns(width)`, `Metrics.libraryTileWidth(width)`); the vertical gap holds the title and its line |
| `systemButton`, `systemButtonGap` | 88, 40 | System row |
| `rowHeight`, `rowPadding` | 80, 28 | Rows |
| `iconSize`, `glyphSize` | 34, 40 | Icons in the status bar, notices and the system row; button glyphs |
| `iconRow`, `iconGap`, `chevronOffset`, `panelValueMaxWidth` | 32, 20, 6, 150 | Leading icon of a Row; gap between that icon and the label; shift of a chevron to align its stroke with the right edge of values; widest value of a row in a panel |
| `emptyStateIcon` | 96 | Icon above the title of an empty state; drawn so that its visible stroke, not its box, starts at `marginX` |
| `buttonHeight`, `buttonMinWidth`, `buttonStackWidth`, `buttonPadding` | 72, 280, 440, 40 | Buttons: height; minimum width; width of buttons stacked with other buttons; horizontal padding |
| `overlayPanelWidth`, `dialogWidth` | 480, 800 | The one panel width (the HOME menu, game options, sort and filter) and dialogs |
| `panelPaddingX`, `panelPaddingY`, `panelFade` | 32, 40, 48 | Panel padding; fade under the panel header while the list scrolls |
| `settingsNavWidth`, `descriptionBottom` | 470, 100 | Section list of T3 List; distance of the focused entry's description from the bottom |
| `contentTop`, `contentBottom`, `hintFade` | 132, 980, 40 | Vertical band of the content between the status bar and the hint bar (y from the top); fade above `contentBottom` where scrolling content meets the hint zone |
| `stageTextWidth`, `stageControlWidth`, `stageControlOffset` | 720, 640, 32 | T4 Stage: width of the text column; maximum width of the control column; its offset from the horizontal centre |
| `statusBarHeight`, `clockSize` | 48, 26 | Status bar; the HOME menu's header row |
| `toggleWidth`, `toggleHeight` | 64, 36 | Toggle |
| `sliderTrack`, `sliderKnob`, `sliderValueWidth` | 8, 28, 64 | Slider and level indicator track; width of the right-aligned value of a level row or a controller test row |
| `controlTrack` | 240 | Fixed width of the bar of a controller test row |
| `meterHeight` | 12 | ProgressBar |
| `tabPaddingX`, `tabPaddingY` | 26, 10 | Tabs |
| `hintGlyphGap`, `hintGap` | 12, 36 | Hint bar |
| `noticeHeight`, `noticeMaxWidth`, `levelIndicatorWidth` | 72, 960, 440 | Notice layer (placed at `marginTop`, right edge at W − `marginX`, where the level indicator also sits, or at W − `overlayPanelWidth` − `space4` while the HOME menu is open) and level indicator |
| `stepDot`, `stepDotActive` | 12, 36 | StepDots |
| `scrollIndicatorWidth`, `scrollIndicatorRadius` | 4, 2 | ScrollIndicator bar width and corner radius |
| `playerDot` | 32 | Numbered player dot in a controller notice |
| `readingWidth`, `bootMessageWidth` | 1040, 960 | Width of a paragraph (descriptions, body text, text pages); failure screen text block |
| `dialogArt`, `panelArt`, `rowArt`, `jumpLetter` | 120, 96, 56, 160 | Art of dialogs; art of a panel header (HOME menu, game options); a game's cover at the start of a row (import); jump letter |
| `boundaryNudge`, `panelSlide` | 8, 24 | Edge feedback; distance a panel travels as it fades in |
| `burnInShift` | 24 | Largest offset of static content on idle screens |
| `wordmarkSize` | 72 | Wordmark |
| `companionArt`, `companionClockSize` | 420, 120 | Companion screen |

## Components

Sizes are `Metrics` names; colours are `Tokens` names.

| Component | Specification |
|---|---|
| **GameTile** | Square; art cropped to fill; radius `radiusLarge`. Home: 12 slots in the recent row, games first, then empty slots, and past 12 games the Library tile ([Home](experience.md#home)); `homeTile`, `homeTileGap` apart, the same size focused or not, bottom-aligned `homeRowGap` above the system row. Library: at least `libraryTile` wide ([Sizes](#sizes)), the same focused or not, `libraryGapX` apart, the grid left-aligned at `marginX`; only the focused tile has a caption under it (title in label type, one line, then play time in caption type), the others show their art alone. Badge ("Paused") top left: `accent` rectangle with `textOnAccent` text, radius `radiusSmall`, caption type in bold. Every game has a key colour: a hue derived from its id, at fixed saturation and lightness, the same whether or not it has art. A game without art gets a flat tile in its key colour with its title in heading type at the bottom left, at the same bottom inset as the title of an art tile; nothing else is drawn; when it is focused, its caption under it holds the play time line only, since the title is already in the tile. |
| **EmptySlot** | A slot of the home recent row with no game: `homeTile` square, radius `radiusLarge`, flat `bgRaised`, nothing drawn in it. Focusable, with the [FocusRing](#components) of a tile; nothing acts on it ([Home](experience.md#home)). |
| **FocusRing** | Around tiles, empty slots and system buttons: `focusGap` in `bgBase`, then `focusRingWidth` in `focusRing`. No glow and no breathing: focus is a still ring. |
| **SystemButton** | Circle `systemButton`, `systemButtonGap` apart, bottom at `systemRowBottom`, `bgElevated`, icon in `textPrimary`. Focused: `focusFill` with a `textOnFocus` icon, focus ring, label beneath. |
| **Row** | Height `rowHeight`, radius `radiusMedium`, padding `rowPadding`, label in body type, value right in `textSecondary`. A Row may carry a leading icon at `iconRow` in `textSecondary`, `iconGap` before the label. Navigation entries carry one (every entry of the HOME menu, game options, the settings section list, the power menu, the manage rows of game details); value rows (a setting with its value, a toggle, a choice in a list) outside the HOME menu do not; device rows keep their device-type icon. Focused: `focusFill` background, `textOnFocus` content. A single choice is drawn one way everywhere: the chosen row shows `check` on the right in `textSecondary` (`textOnFocus` when focused); there are no radio or check-box icons. A value that cycles shows `chevron_left` and `chevron_right` when focused, `space2` from the value, in `textOnFocus`; a row that opens a page ends with `chevron_right` in `textSecondary`; chevrons are icons at `iconRow`, drawn `chevronOffset` to the right so that the glyph's stroke ends on the right edge of a toggle or value in the other rows. In a panel (the HOME menu, game options, sort and filter) a value is at most `panelValueMaxWidth` wide and elided. Danger rows, icon included, use `danger`, `dangerOnFocus` when focused. On a focused row every control and icon in it switches to `textOnFocus`: a toggle's or slider's fill and knob in `textOnFocus`, its unfilled track in `textOnFocus` at 25 %, a status icon (`success`, `warning`) in `textOnFocus`; `dangerOnFocus` is the only colour kept. Which layer shows focus is in [navigation.md](navigation.md#layers). |
| **SectionHeader** | Caption type in `textTertiary`, sentence case, `space4` above the first row it heads. It replaces a separator line: sections are told apart by their header, never by a rule. |
| **Toggle** | `toggleWidth` x `toggleHeight` track; on: `accent` track, `textOnAccent` knob. |
| **Slider** | Track `sliderTrack` high in `strokeStrong`, fill `accent`, knob `sliderKnob`. Steps of 5 %. |
| **Level row** | A Row for Volume and Brightness: icon (`iconRow`), `iconGap`, a Slider track filling the remaining width, then the value, `sliderValueWidth` wide, right-aligned, tabular figures. The text label is not drawn and stays the row's accessible name. All tracks start at the same x. Focused: the icon, track fill, knob and value are `textOnFocus`, the empty track `textOnFocus` at 25 %. |
| **ProgressBar** | Track `meterHeight` high in `strokeStrong`, fully rounded, fill `accent`, no knob; when it reports a share, the percentage beneath in label type, `textSecondary`, tabular figures (update, installation, import); the storage bar shows no percentage. |
| **Button** | Height `buttonHeight`, pill, label type in bold, label centred, horizontal padding `buttonPadding`, at least `buttonMinWidth` wide; buttons stacked with other buttons are all `buttonStackWidth` wide. A secondary button's fill is `stroke`; focused as Row. |
| **Dialog** | Width `dialogWidth`, radius `radiusDialog`, padding `space6`, `bgElevated`, over `scrim`; art `dialogArt`, title, body in `textSecondary`, buttons from the body's x across the content width (two buttons: (content − `space3`) / 2 each; one button: the whole width), safe button focused. |
| **Panel** | Full height, `overlayPanelWidth` from the left (the HOME menu: from the right), `bgOverlay`, padding `panelPaddingX` by `panelPaddingY`. Header: the game's art at `panelArt` when the panel is about a game, title in heading type (the game's title or the panel's name, as "Sort and filter"), then up to two meta lines (play time first, then the last session), each `captionLine` high in caption type, `textSecondary`. Under the header, while the list scrolls, a fade in `bgOverlay` is fully opaque at the header's bottom edge and transparent `panelFade` below it, so a row under the header is never hard-clipped. The list scrolls as in [navigation.md](navigation.md#within-a-screen); in the HOME menu the header (its game block included) and the bottom row are fixed and only the entries scroll between them. The focused row stays at least `panelFade` + `space4` above the panel's hints. The panel's hints sit inside it, bottom left, at `panelPaddingX` from the left and `marginBottom` from the bottom (the HOME menu: one bottom row, the display-mode icon at the left and the hints right-aligned); the screen's hint bar is hidden while a panel is open. No footer. The HOME menu's header is the status bar's right group, right-aligned at `marginX` from the panel's right edge, the status bar's own right inset, not at `panelPaddingX`, so that it sits exactly where the status bar's group sits. |
| **Tabs** | Label type; pill with `tabPaddingX`, `tabPaddingY`; the active tab is a `bgElevated` pill with its label in bold `textPrimary` (the style of the selected Settings section), the others a regular `textSecondary` label with no pill; L and R glyphs at the ends. A tab never takes focus and never uses `focusFill`: only the focused element does. |
| **ButtonGlyph** | The [Kenney Input Prompts](assets.md) image for the button on the active controller family, `glyphSize` high. Until the family is known ([open question 1](README.md#open-questions)) the generic set is used. |
| **HintBar** | Bottom right at `marginBottom`; a ButtonGlyph, `hintGlyphGap`, its label in label type; `hintGap` between hints; primary action last. At most three hints (a hint is one label, so "L2 R2 Page" counts as one; a screen that already shows three leaves a fourth action unhinted). One glyph per button: L2 and R2 are two glyphs. Directional hints use the D-pad glyph (horizontal or vertical variant), never arrow characters. A hint never names an action without a focused target ([interaction.md](interaction.md#button-glyphs)). |
| **Notice** | Bar, radius `radiusMedium`, `bgElevated`, `noticeHeight` high, at most `noticeMaxWidth` wide, notices stacked together sharing the width of the widest; a status icon at `iconSize` in the tone's colour, in an `iconSize`-wide box so that the sentences align, then one sentence in label type. Top right of the primary output at `marginTop`, the level indicator's place, or left of the panel while the HOME menu is open; stacked notices go downward `space2` apart. Rules and placement in [feedback.md](feedback.md#notice-rules). While a notice covers the status bar's right group, the group is hidden, as under the level indicator. |
| **LevelIndicator** | Bar `levelIndicatorWidth` by `noticeHeight`, `bgElevated`: icon, a track (`sliderTrack`, `strokeStrong`, `accent` fill, no knob), the value in label type. Rules in [feedback.md](feedback.md#volume-and-brightness). |
| **StatusBar** | `statusBarHeight` at `marginTop`; on the left, the screen's title (T2, T3) or the controllers (T4, and a T6 over it), nothing on Home; on the right, in label type, the Wi-Fi icon (only while connected, and only once a network feature exists, [ADR 0020](../adr/0020-offline-first-and-player-engines.md)), the battery and the time, in that order from left to right, the time at `clockSize` bold in proportional figures. Dimmed, not hidden, while a panel is open; the HOME menu covers its right group with the same group (Wi-Fi when connected, battery, time) in its own header, at the same place and the same right inset `marginX`. |
| **Spinner** | The Material Symbols `progress_activity` icon at `iconSize`, `textSecondary`, one turn per `spinnerPeriod`; once shown, it stays at least 500 ms, a timer of the Rust state. On a launching tile it is drawn in `textPrimary` over `scrim` covering the tile, so it reads on any art. |
| **ScrollIndicator** | A bar `scrollIndicatorWidth` wide, radius `scrollIndicatorRadius`: track `stroke`, thumb `textTertiary`, thumb length proportional to the visible part of the list. Shown only when a list overflows, `space4` to the right of the list it scrolls; in the library grid (T2) and the import list (T4). |
| **Jump letter** | `jumpLetter` square, `bgOverlay`, display type, centred on the grid. While it shows (600 ms), a `bgBase` scrim at 40 % covers the grid under it. |
| **StepDots** | First boot and import steps: `stepDot` circles in `strokeStrong`, the current one a pill `stepDotActive` wide in `accent`. |
| **Wordmark** | The word "Hearth" in the interface typeface, bold, `wordmarkSize`, `textPrimary`. It is the only brand element: Hearth has no logo. |

## Icons

Material Symbols Rounded, weight 400, unfilled, grade 0, at `iconSize` (`iconRow` in a Row) and in the colour of the text beside them. Icons mark navigation entries (leading icon of a [Row](#components) at `iconRow`), device rows, the system row, Home's bottom left (controllers and display mode), the HOME menu's bottom row (display mode), the status bar and status in notices. They are never decorative: no icon on a heading, body text or a value row outside the HOME menu. The shell refers to an icon by its Material Symbols name:

| Use | Name |
|---|---|
| Library; Settings > Games | `grid_view` |
| Import | `usb` |
| Controllers (status bar on T4, Home's bottom left, Settings section) | `sports_esports` |
| Wi-Fi connected (status area) | `wifi` |
| Display mode: External, This screen, Both | `tv`, `stay_current_landscape`, `devices` |
| Settings; Settings > System | `settings` |
| HOME menu: Resume; game options: Play | `play_arrow` |
| HOME menu: Home | `home` |
| HOME menu: Screen | `monitor` |
| HOME menu: Screen layout | `vertical_split` |
| HOME menu: bottom row, left | the icon of the current display mode |
| HOME menu: Close game | `close` |
| HOME menu: Sleep | `bedtime` |
| HOME menu: Power | `power_settings_new` |
| Power menu: Sleep, Restart, Power off | `bedtime`, `restart_alt`, `power_settings_new` |
| Game options: Favourite, Game details, Remove game | `star`, `info`, `delete` |
| Settings > Language and region | `language` |
| Battery (level steps), low, charging | `battery_0_bar` to `battery_full`, `battery_alert`, `battery_charging_full` |
| Volume, muted; Settings > Sound | `volume_up`, `volume_off` |
| Brightness | `brightness_medium` |
| Bluetooth | `bluetooth` |
| Display; Settings > Display | `tv` |
| Storage; Settings > Storage | `hard_drive` |
| Information, warning, error, success | `info`, `warning`, `error`, `check` |
| Spinner | `progress_activity` |
| Row that opens a page; value that cycles | `chevron_right`; `chevron_left` and `chevron_right` |
| Chosen row of a single choice | `check` |

Feature specifications name icons by these Material Symbols names only.

## Game picture

`hearth-emu` draws the area around the game's picture in the frame it presents ([ADR 0016](../adr/0016-game-host-draws-around-the-picture.md)); the setting that chooses it is in [experience.md](experience.md#the-game-picture). These values are read by the game host, not by QML:

| Value | Amount | Meaning |
|---|---|---|
| Black bars | `#000000` | The default. True black, not `bgBase`, so the bars disappear on OLED panels and match a television's own borders. |
| Fill blur | 0.03 × output height | Standard deviation of the Gaussian blur, in output pixels, applied to the game's own frame scaled to cover the game's toplevel; each toplevel's fill stops at its edge. Computed on a copy downsampled by 8 and scaled back, so the cost does not grow with the output's size. |
| Fill brightness | 0.4 | The blurred frame is multiplied by this value, so the picture stays the brightest thing on screen. |

## Motion

| Token | Duration | Use |
|---|---|---|
| `durationFast` | 100 ms | Focus moves, press feedback, boundary nudge |
| `durationBase` | 160 ms | Panels and dialogs |
| `durationSlow` | 240 ms | Screen changes |

Entering uses `easingEnter` (OutCubic), leaving `easingExit` (InCubic), moving `easingMove` (InOutCubic). Motion confirms an action and never decorates it. Panels fade in while travelling `panelSlide`; dialogs and screens fade; nothing scales, bounces, glows or loops. Focus moves the ring at once and the previous element fades back in `durationFast`. Every animation is retargetable from its current value; only scrolling uses a spring. The home-to-game cross-fade belongs to the compositor.

Reduced motion (Settings > System > Accessibility): panel travel and scrolling springs are removed; fades remain.

Spring values are initial and unverified until tuned on a real GPU.

Other values in `Tokens`:

| Token | Value | Use |
|---|---|---|
| `idleDimLevel` | 0.3 | Picture or backlight level while idle-dimmed ([lifecycle.md](lifecycle.md#idle)) |
| `spinnerPeriod` | 1000 ms | Spinner turn |
| `keySaturation`, `keyLightness` | 0.32, 0.34 | Saturation and lightness of a game's key colour ([GameTile](#components)) |
| `scrollSpring`, `scrollDamping` | 4.0, 0.45 | Scrolling spring |

## Sound

Every interface sound is a file of Kenney's [Interface Sounds](assets.md) pack, vendored byte for byte from its WAV distribution (44.1 kHz, 16-bit, peaks at about −1 dBFS), loaded in memory and played with `QSoundEffect` at the gain below; lengths are measured from those files. Each pairing is confirmed by listening when the shell first plays it, and a replacement comes from the same pack.

| Sound | File | Length | Gain | When |
|---|---|---|---|---|
| move | `tick_002.wav` | 23 ms | −24 dB | Focus moves; at most one per 50 ms during repeat |
| boundary | `tick_004.wav` | 55 ms | −22 dB | Edge reached |
| accept | `select_001.wav` | 62 ms | −18 dB | A on any element |
| back | `back_001.wav` | 68 ms | −20 dB | B |
| tab | `click_004.wav` | 22 ms | −22 dB | L1, R1, L2, R2 |
| toggle | `toggle_004.wav` | 74 ms | −20 dB | Toggle and slider steps |
| panel open, close | `open_001.wav`, `close_001.wav` | 148 ms | −20 dB | The HOME menu and other panels |
| launch | `maximize_003.wav` | 212 ms | −16 dB | Launch begins |
| notice | `pluck_001.wav` | 112 ms | −20 dB | A notice of information or warning appears |
| error | `error_008.wav` | 139 ms | −18 dB | A notice of failure appears |
| boot | `confirmation_002.wav` | 562 ms | −14 dB | First frame of the first screen after power on, whichever screen it is ([lifecycle.md](lifecycle.md#boot)) |

Interface sounds follow the system volume and can be turned off in Settings > Sound. No interface sound plays while a game is in the foreground; the HOME menu's sounds play over the paused game.

## Accessibility

Interface size (three steps, Settings > Display), reduced motion, interface sounds off, and every hint also reachable through the visible focused element. Focus is visible by fill inversion or ring, not by colour alone.
