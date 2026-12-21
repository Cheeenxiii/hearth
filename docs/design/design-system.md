# Design system

The QML module `Hearth.Design`, added with the `hearth-shell` crate (M1) under `crates/hearth-shell/qml/Hearth/Design/`, implements this document: `Tokens`, a singleton for colour, type families and motion, and `Metrics`, one per window, for every size. Once it lands it owns the values; the token names are given here so the two can be compared, and a disagreement is a defect. QML elsewhere uses these names and never a literal colour, size or duration. Input timing (navigation repeat, HOME long press) is state, owned by the Rust shell ([interaction.md](interaction.md#navigation-repeat)).

## Units and scaling

Sizes are designed on a 1080-line screen. Each window creates `Metrics { viewHeight: height; uiScale: <setting> }` and every size is multiplied by `unit = viewHeight / 1080 × uiScale`. A 7-inch 1280x800 panel at arm's length and a 55-inch 1080p television at couch distance cover about the same visual angle, so the same layout serves both; the width varies with the aspect ratio (1728 units on 16:10, 1920 on 16:9, 1440 on 4:3) and layouts flow horizontally. Vertically, screens are anchored from the bottom (hint bar, then system row, then recent row) and the hero sits above the recent row, so a larger interface size takes space from the empty top first: at Larger (1.3) a 1080-line screen is 831 units high and the home screen still fits. `uiScale` is the "Interface size" setting, owned by the shell's settings: Standard 1.0, Large 1.15, Larger 1.3. Type sizes are rounded to whole pixels; the smallest, caption, is 14 px on a 1280x800 panel.

## Colour

Dark only: a console is used in dim rooms and next to game art, and one theme means one baseline per screenshot test.

| Token | Value | Use |
|---|---|---|
| `bgBase` | `#14110f` | Screen background |
| `bgRaised` | `#1e1a17` | Large surfaces on the background |
| `bgElevated` | `#2a2420` | Dialogs, system buttons at rest, selected navigation row |
| `bgOverlay` | `#1e1a17` at 94 % | Overlay and quick settings panels |
| `scrim` | `#0a0807` at 62 % | Behind dialogs |
| `stroke`, `strokeStrong` | warm white at 8 %, 16 % | Separators, outlines, slider tracks |
| `textPrimary` | `#f5efe8` | Text |
| `textSecondary` | `#bdb2a6` | Values, secondary text |
| `textTertiary` | `#8a7f74` | Captions and section headers on `bgBase` or `bgRaised` only |
| `textDisabled` | `#5e554d` | Disabled |
| `accent` | `#ff8a3d` | Ember: badges, active tab, slider fill, toggles on |
| `accentBright` | `#ffb070` | Accent text on dark ("Paused") |
| `textOnAccent` | `#1a0f07` | Text on accent |
| `focusRing`, `focusGlow` | `#ffc27a`, `#ff9646` at 55 % | Focus |
| `focusFill`, `textOnFocus` | `textPrimary`, `bgBase` | Focused rows and buttons invert |
| `danger`, `dangerOnFocus` | `#ff6b5d`, `#9a2016` | Destructive entries |
| `success`, `warning` | `#6fd08c`, `#f2c14e` | Status |

Contrast on `bgBase`: primary 16.5:1, secondary 9.0:1, tertiary 4.8:1 (captions only), accent 8.0:1, danger 6.7:1. Colour is never the only signal: focus also changes shape or fill, danger also carries an icon.

## Type

Inter for Latin, Greek and Cyrillic; Noto Sans CJK and Noto Sans Arabic through fontconfig fallback. Weights: regular 400, medium 500, semibold 600. Game titles are laid out with their own direction (a right-to-left title right-aligns in its box); the whole interface mirrors when the interface language is right to left (`LayoutMirroring`).

| Style | Size / line (units) | Weight | Use |
|---|---|---|---|
| display | 64 / 72 | semibold | Hero title, first boot titles |
| title | 40 / 48 | semibold | Screen titles, dialog titles |
| heading | 30 / 38 | semibold | Panel headers, generated tile titles |
| body | 26 / 34 | regular | Rows, body text |
| label | 22 / 28 | medium | Hints, tabs, tile titles, values |
| caption | 19 / 24 | medium | Secondary lines, section headers (uppercase, +1 tracking) |

Times, durations and percentages use tabular figures.

## Spacing and shape

Spacing steps: 4, 8, 16, 24, 32, 48, 64 units (`space1` to `space7`). Screen margins: 64 horizontal, 40 top, 36 bottom. Radii: 8 small (system badges), 16 medium (rows), 22 large (tiles), 28 dialogs; buttons and pills are fully rounded.

## Components

Sizes are `Metrics` names; colours are `Tokens` names.

| Component | Specification |
|---|---|
| **GameTile** | Square; art cropped to fill; radius `radiusLarge`; soft shadow. Home: `homeTile`, focused `homeTileFocused`, `homeTileGap` apart, bottom-aligned `homeRowGap` above the system row. Library: `libraryTile` whether focused or not. Badge ("Paused") top left: `accent` pill, caption type in semibold. Generated art: two-stop gradient from a hue derived from the game id, play glyph at `generatedGlyphOpacity`, title in heading type. |
| **FocusRing** | Around tiles and system buttons: `focusGap` in `bgBase`, then `focusRingWidth` in `focusRing`, then a `focusGlowRadius` glow in `focusGlow` (MultiEffect shadow). While focus rests the glow opacity breathes between `focusPulseLow` and `focusPulseHigh` over `focusPulsePeriod`. |
| **SystemButton** | Circle `systemButton`, `systemButtonGap` apart, bottom at `systemRowBottom`, `bgElevated`, icon in `textPrimary`. Focused: `focusFill` with a `textOnFocus` icon, focus ring, label beneath. |
| **Row** | Height `rowHeight`, radius `radiusMedium`, padding `rowPadding`, icon `iconSize`, label in body type, value right in `textSecondary`. Focused: `focusFill` background, `textOnFocus` content, ring `rowFocusRingWidth`, glow `rowFocusGlowRadius`. Danger rows use `danger`, `dangerOnFocus` when focused. |
| **Toggle** | `toggleWidth` x `toggleHeight` track; on: `accent` track, `textOnAccent` knob. |
| **Slider** | Track `sliderTrack` high in `strokeStrong`, fill `accent`, knob `sliderKnob`. Steps of 5 %. |
| **Button** | Height `buttonHeight`, pill, label type in semibold, rest fill `stroke`; focused as Row. |
| **Dialog** | Width `dialogWidth`, radius `radiusDialog`, padding `space6`, `bgElevated`, over `scrim`; art `dialogArt`, title, body in `textSecondary`, buttons right-aligned, safe button first and focused. |
| **Panel** | Full height, `bgOverlay`; overlay `overlayPanelWidth` from the left, quick settings `quickPanelWidth` from the right; shadow `panelShadow` toward the content. |
| **Tabs** | Label type; pill with `tabPaddingX`, `tabPaddingY`; active: `focusFill`, `textOnFocus`; L and R glyphs at the ends. |
| **HintBar** | Bottom right at `marginBottom`; glyph `glyphSize` in `textPrimary` with a `bgBase` label (circle for one character, rounded rectangle for more); `hintGlyphGap` to its text; `hintGap` between hints; primary action last. At most three hints. |
| **Notice** | Pill, `bgElevated`, icon in a `noticeIcon` circle tinted with the status colour at `noticeTintOpacity`, label type, top centre at `marginTop`. |
| **StatusBar** | `statusBarHeight` at `marginTop`; controllers left, battery and time right in label type, time at `clockSize` semibold. |
| **Launch view** | Tile at `launchTile` centred over the ambient background, title beneath, `spinner` when shown. |
| **Jump letter** | `jumpLetter` square, `bgOverlay`, display type, beside the scrollbar. |
| **Ambient background** | Focused game art scaled by `ambientArtScale`, blurred by `ambientBlur`, at `ambientOpacity`, under a vertical gradient of `bgBase` from `ambientShadeTop` to `ambientShadeBottom` opacity. MultiEffect caps its blur at 64 pixels, so the art is drawn at a quarter of its size before blurring; unverified on a real GPU. |

## Motion

| Token | Duration | Use |
|---|---|---|
| `durationFast` | 120 ms | Focus moves, press feedback, boundary nudge |
| `durationBase` | 200 ms | Panels, sheets, dialogs, tile growth |
| `durationSlow` | 320 ms | Screen changes, ambient background cross-fade |
| `durationLaunch` | 450 ms | Tile to launch view |

Entering uses `easingEnter` (OutCubic), leaving `easingExit` (InCubic), moving `easingMove` (InOutCubic). Panels slide their own width plus `panelSlideExtra` and fade from 0; dialogs scale from `dialogScaleFrom` and fade; tiles animate size, never position jumps. Every animation is retargetable from its current value; scrolling uses the spring tokens. The home-to-game cross-fade belongs to the compositor.

Reduced motion (Settings > System > Accessibility): slides, scales and the focus breathing become 120 ms cross-fades; the launch view appears without the zoom.

Spring values are initial and unverified until tuned on a real GPU.

## Sound

Short sounds with a soft attack and no high-frequency content, 48 kHz 16-bit stereo WAV loaded in memory and played with `QSoundEffect`. Peak levels below.

| Sound | Length | Level | When |
|---|---|---|---|
| move | 30 ms | -24 dBFS | Focus moves; at most one per 50 ms during repeat |
| boundary | 60 ms | -22 dBFS | Edge reached |
| accept | 80 ms | -18 dBFS | A on any element |
| back | 70 ms | -20 dBFS | B |
| tab | 50 ms | -22 dBFS | L1, R1, L2, R2 |
| toggle | 60 ms | -20 dBFS | Toggle and slider steps |
| panel open, close | 180 ms | -20 dBFS | Overlay, quick settings, sheets |
| launch | 400 ms | -16 dBFS | Launch begins; rising |
| error | 220 ms | -18 dBFS | A notice of failure appears |
| boot | 2 s | -14 dBFS | First home frame after power on; the only melodic sound |

Interface sounds follow the system volume and can be turned off (Quick settings and Settings > Sound). No interface sound plays while a game is in the foreground; the overlay's sounds play over the paused game.

## Accessibility

Interface size (three steps), reduced motion, interface sounds off, and every hint also reachable through the visible focused element. Focus is visible by fill inversion or ring, not by colour alone.
