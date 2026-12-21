# Design system

Hearth draws no art of its own: the typeface, icons, button glyphs and sounds are existing works under free licences, listed with their sources in [assets.md](assets.md). The only shapes the shell draws are interface primitives (rectangles, rounded rectangles, rings, bars).

The QML module `Hearth.Design`, in the `hearth-design` crate shared by the shell and the recovery client ([ADR 0015](../adr/0015-text-is-a-client-surface.md)), implements this document: `Tokens`, a singleton for colour, type families and motion, and `Metrics`, one per window, for every size. It owns the values; the token names are given here so the two can be compared, and a disagreement is a defect. QML elsewhere uses these names and never a literal colour, size or duration. Input timing (navigation repeat) and the spinner's timing are state, owned by the Rust shell ([interaction.md](interaction.md#navigation-repeat), [Spinner](#components)).

## Units and scaling

Sizes are designed on a 1080-line screen. Each window creates `Metrics { viewHeight: height; uiScale: <setting> }` and every size is multiplied by `unit = viewHeight / 1080 × uiScale`. A 7-inch 1280x800 panel at arm's length and a 55-inch 1080p television at couch distance cover about the same visual angle, so the same layout serves both; the width varies with the aspect ratio (1728 units on 16:10, 1920 on 16:9, 1440 on 4:3) and layouts flow horizontally. Vertically, screens are anchored from the bottom (hint bar, then system row, then recent row) and the hero sits above the recent row, so a larger interface size takes space from the empty top first: at Larger (1.3) a 1080-line screen is 831 units high and the home screen still fits. `uiScale` is the "Interface size" setting, owned by the shell's settings: Standard 1.0, Large 1.15, Larger 1.3. Type sizes are rounded to whole pixels; the smallest, caption, is 14 px on a 1280x800 panel.

## Colour

Dark only, and neutral: a console is used in dim rooms and next to game art, so the interface is a graphite frame with white type and no hue of its own. Colour on screen comes from the games' art and from status (danger, success, warning), never from decoration. One theme means one baseline per screenshot test.

| Token | Value | Use |
|---|---|---|
| `bgBase` | `#101113` | Screen background |
| `bgRaised` | `#18191c` | Large surfaces on the background |
| `bgElevated` | `#222428` | Dialogs, notices, system buttons at rest, selected navigation row |
| `bgOverlay` | `#18191c`, opaque | The HOME menu and other panels |
| `scrim` | `#000000` at 60 % | Drawn by the shell behind dialogs and behind the panels it opens itself (game options, sort and filter); the HOME menu is dimmed under by the compositor instead |
| `stroke`, `strokeStrong` | white at 8 %, 16 % | Separators, outlines, slider tracks |
| `textPrimary` | `#f2f3f5` | Text |
| `textSecondary` | `#b3b6bc` | Values, secondary text |
| `textTertiary` | `#9a9ea5` | Captions and section headers |
| `textDisabled` | `#5a5d63` | Label of a button that cannot be pressed yet; never the only text that explains why |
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

`textDisabled` (2.9 on `bgBase`) marks a button that cannot be pressed yet, always next to a line in `textSecondary` that says why. Colour is never the only signal: focus also changes fill or adds a ring, and a destructive entry names its action and asks for confirmation.

## Type

Atkinson Hyperlegible Next for Latin scripts, chosen for legibility at a distance: it was designed by the Braille Institute to keep similar characters (I l 1, O 0, rn m) apart, which matters on a television across a room. Noto Sans covers Greek and Cyrillic, Noto Sans CJK and Noto Sans Arabic the other scripts, all through fontconfig fallback. Two weights: regular 400 and bold 700. Game titles are laid out with their own direction (a right-to-left title right-aligns in its box); the whole interface mirrors when the interface language is right to left (`LayoutMirroring`).

| Style | Size / line (units) | Weight | Use |
|---|---|---|---|
| display | 64 / 72 | bold | Hero title, first boot titles |
| title | 40 / 48 | bold | Screen titles, dialog titles |
| heading | 30 / 38 | bold | Panel headers, generated tile titles |
| body | 26 / 34 | regular | Rows, body text |
| label | 22 / 28 | regular | Hints, tabs, tile titles, values |
| caption | 19 / 24 | regular | Secondary lines, section headers (sentence case) |

In `Tokens`, the family is `fontFamily` and the weights `weightRegular` and `weightBold`; in `Metrics`, each style has `<style>Size` and `<style>Line` (`displaySize`, `displayLine`, and so on). Times, durations and percentages use tabular figures. Text is in sentence case everywhere, headers included.

## Spacing and shape

Spacing, margins and radii are in [Sizes](#sizes); buttons and pills are fully rounded.

## Sizes

Every size in `Metrics`, in units of the 1080-line design space. Type sizes and `clockSize`, `wordmarkSize` and `companionClockSize` are rounded to whole pixels. `Metrics.libraryColumns(width)` gives the library grid's columns for a window `width` pixels wide: as many `libraryTile` tiles, `libraryGapX` apart, as fit between the `marginX` margins.

| Names | Units | Use |
|---|---|---|
| `space1` to `space7` | 4, 8, 16, 24, 32, 48, 64 | Spacing steps |
| `marginX`, `marginTop`, `marginBottom` | 64, 40, 36 | Screen margins |
| `radiusSmall`, `radiusMedium`, `radiusLarge`, `radiusDialog` | 8, 16, 22, 28 | Badges; rows and notices; tiles; dialogs |
| `focusGap`, `focusRingWidth` | 4, 5 | Focus ring |
| `homeTile`, `homeTileGap` | 304, 28 | Home recent row; a focused tile keeps its size |
| `homeRowGap`, `systemRowBottom` | 74, 146 | Home vertical rhythm, from the bottom |
| `libraryTile`, `libraryGapX`, `libraryGapY` | 236, 32, 92 | Library grid; the vertical gap holds the title and its line |
| `systemButton`, `systemButtonGap` | 88, 40 | System row |
| `rowHeight`, `rowPadding` | 80, 28 | Rows |
| `iconSize`, `glyphSize` | 34, 40 | Icons; button glyphs |
| `buttonHeight` | 72 | Buttons |
| `overlayPanelWidth`, `dialogWidth` | 640, 800 | Panels (the HOME menu and the other left panels) and dialogs |
| `settingsNavWidth` | 470 | Navigation column of T3 List |
| `statusBarHeight`, `clockSize` | 48, 26 | Status bar |
| `toggleWidth`, `toggleHeight` | 64, 36 | Toggle |
| `sliderTrack`, `sliderKnob` | 8, 28 | Slider and level indicator track |
| `meterHeight` | 12 | ProgressBar |
| `tabPaddingX`, `tabPaddingY` | 26, 10 | Tabs |
| `hintGlyphGap`, `hintGap` | 12, 36 | Hint bar |
| `noticeHeight`, `noticeMaxWidth`, `levelIndicatorWidth` | 72, 960, 440 | Notice layer and level indicator |
| `stepDot`, `stepDotActive` | 12, 36 | StepDots |
| `readingWidth`, `bootMessageWidth` | 960, 960 | Longest line of running text; failure screen text block |
| `panelShadow` | 60 | Panel shadow blur toward the content |
| `dialogArt`, `jumpLetter` | 120, 160 | Dialog art, jump letter |
| `boundaryNudge`, `panelSlide` | 8, 24 | Edge feedback; distance a panel travels as it fades in |
| `burnInShift` | 24 | Largest offset of static content on idle screens |
| `wordmarkSize` | 72 | Wordmark |
| `companionArt`, `companionClockSize` | 420, 120 | Companion screen |

## Components

Sizes are `Metrics` names; colours are `Tokens` names.

| Component | Specification |
|---|---|
| **GameTile** | Square; art cropped to fill; radius `radiusLarge`; soft shadow. Home: `homeTile`, `homeTileGap` apart, the same size focused or not, bottom-aligned `homeRowGap` above the system row. Library: `libraryTile` whether focused or not. Badge ("Paused") top left: `accent` rectangle with `textOnAccent` text, radius `radiusSmall`, caption type in bold. Every game has a key colour: a hue derived from its id, at fixed saturation and lightness, the same whether or not it has art. A game without art gets a flat tile in its key colour with its title in heading type at the bottom left; nothing else is drawn. |
| **FocusRing** | Around tiles and system buttons: `focusGap` in `bgBase`, then `focusRingWidth` in `focusRing`. No glow and no breathing: focus is a still ring. |
| **SystemButton** | Circle `systemButton`, `systemButtonGap` apart, bottom at `systemRowBottom`, `bgElevated`, icon in `textPrimary`. Focused: `focusFill` with a `textOnFocus` icon, focus ring, label beneath. |
| **Row** | Height `rowHeight`, radius `radiusMedium`, padding `rowPadding`, label in body type, value right in `textSecondary`. Rows carry no icon unless the icon is the information (a status, a device type). Focused: `focusFill` background, `textOnFocus` content. Danger rows use `danger`, `dangerOnFocus` when focused. On a focused row every control and icon in it switches to `textOnFocus`: a toggle's or slider's fill and knob in `textOnFocus`, its unfilled track in `textOnFocus` at 25 %, a status icon (`success`, `warning`) in `textOnFocus`; `dangerOnFocus` is the only colour kept. |
| **SectionHeader** | Caption type in `textTertiary`, sentence case, `space4` above the first row it heads. |
| **Toggle** | `toggleWidth` x `toggleHeight` track; on: `accent` track, `textOnAccent` knob. |
| **Slider** | Track `sliderTrack` high in `strokeStrong`, fill `accent`, knob `sliderKnob`. Steps of 5 %. |
| **ProgressBar** | Track `meterHeight` high in `strokeStrong`, fully rounded, fill `accent`, no knob; when it reports a share, the percentage beneath in label type, `textSecondary`, tabular figures. Update, installation, import, storage use. |
| **Button** | Height `buttonHeight`, pill, label type in bold, rest fill `stroke`; focused as Row. |
| **Dialog** | Width `dialogWidth`, radius `radiusDialog`, padding `space6`, `bgElevated`, over `scrim`; art `dialogArt`, title, body in `textSecondary`, buttons right-aligned, safe button first and focused. |
| **Panel** | Full height, `overlayPanelWidth` from the left, `bgOverlay`; shadow `panelShadow` toward the content. |
| **Tabs** | Label type; pill with `tabPaddingX`, `tabPaddingY`; active: `focusFill`, `textOnFocus`; L and R glyphs at the ends. |
| **ButtonGlyph** | The [Kenney Input Prompts](assets.md) image for the button on the active controller family, `glyphSize` high. Until the family is known ([open question 1](README.md#open-questions)) the generic set is used. |
| **HintBar** | Bottom right at `marginBottom`; a ButtonGlyph, `hintGlyphGap`, its label in label type; `hintGap` between hints; primary action last. At most three hints. |
| **Notice** | Bar, radius `radiusMedium`, `bgElevated`, `noticeHeight` high, at most `noticeMaxWidth` wide; a status icon at `iconSize` in the tone's colour, then one sentence in label type. Rules and placement in [feedback.md](feedback.md#notice-rules). |
| **LevelIndicator** | Bar `levelIndicatorWidth` by `noticeHeight`, `bgElevated`: icon, a track (`sliderTrack`, `strokeStrong`, `accent` fill, no knob), the value in label type. Rules in [feedback.md](feedback.md#volume-and-brightness). |
| **StatusBar** | `statusBarHeight` at `marginTop`; controllers left, battery and time right in label type, time at `clockSize` bold. |
| **Spinner** | The Material Symbols `progress_activity` icon at `iconSize`, `textSecondary`, one turn per `spinnerPeriod`; once shown, it stays at least 500 ms, a timer of the Rust state. On a launching tile it is drawn in `textPrimary` over `scrim` covering the tile, so it reads on any art. |
| **Jump letter** | `jumpLetter` square, `bgOverlay`, display type, beside the scrollbar. |
| **StepDots** | First boot and import steps: `stepDot` circles in `strokeStrong`, the current one a pill `stepDotActive` wide in `accent`. |
| **Wordmark** | The word "Hearth" in the interface typeface, bold, `wordmarkSize`, `textPrimary`. It is the only brand element: Hearth has no logo. |

## Icons

Material Symbols Rounded, weight 400, unfilled, grade 0, at `iconSize` and in the colour of the text beside them. Icons mark the system row, the status bar, status in notices and device types; list rows and menu entries are text only. The shell refers to an icon by its Material Symbols name:

| Use | Name |
|---|---|
| Library | `grid_view` |
| Import | `usb` |
| Controllers | `sports_esports` |
| Settings | `settings` |
| Battery (level steps), low, charging | `battery_0_bar` to `battery_full`, `battery_alert`, `battery_charging_full` |
| Volume, muted | `volume_up`, `volume_off` |
| Brightness | `brightness_medium` |
| Bluetooth | `bluetooth` |
| Display | `tv` |
| Storage | `hard_drive` |
| Information, warning, error, success | `info`, `warning`, `error`, `check` |
| Spinner | `progress_activity` |
| Value that opens a page, value that cycles | `chevron_right`; `chevron_left` and `chevron_right` |
| Selected choice | `check` |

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
