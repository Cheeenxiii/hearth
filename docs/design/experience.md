# Experience

## Principles

1. **The player forgets the games are emulated.** A game in Hearth behaves like a native game on a console or a PC. The interface never names a platform, a format or an emulation concept: no system names, codes or logos on tiles, in the overlay or in notices; none of the words ROM, core, BIOS, emulator, save state, shader, dump, or region applied to a game. The import help is the one place that names the file types Hearth accepts, because the player prepares those files. The original platform appears in two places only: the game's details and the library's platform filter. Saving is the game's own; closing a game is closing a game.
2. **Content first.** Game art carries the colour; the interface is a warm, dark frame around it.
3. **One obvious action.** Every screen has one focused element, and A does the expected thing to it.
4. **Nothing waits for the user to understand the system.** No loading screen without progress, no error code, no dialog that asks a technical question.
5. **Console, not desktop** ([AGENTS.md](../../AGENTS.md)): no cursor, no window, no black frame. HOME always answers: during first boot it opens quick settings, so the console can always be powered off.

## Screens

Interface strings quoted here are the English source text; translations live with the shell's other strings.

| Screen | Purpose | Shell state |
|---|---|---|
| Home, recent row | Resume or start a recent game; reach the library and system | `Home { view: Recent }` |
| Home, library | All games, as a grid | `Home { view: Library }` |
| Game options | Actions on one game | sheet over Home |
| Confirm | Destructive or exclusive choice | dialog over the current screen |
| Launching | From the chosen tile to the game's first frame | `Launching { game }` |
| Playing | The game, nothing else | `Playing` |
| Overlay | Menu over a paused game, opened with HOME | `Overlay { entry }` |
| Quick settings | Volume, brightness, battery, controllers, power | panel over any screen |
| Settings | Everything that persists | `Settings { section, entry }` |
| First boot | Language, controller, date and time, first games | `FirstBoot { step }` (M5) |

Notices (volume, errors, controllers) are drawn on the `notice` role and never take focus.

## Home

From top to bottom, on every output size:

- **Status bar**: connected controllers on the left (one numbered dot each, in player order); battery and time on the right. Battery is hidden on devices without one.
- **Hero**: the focused game's title in display type, above it one line of context: "Paused · Played 12 h 40 min" for the suspended game, otherwise the last session date and total play time. The background is the focused game's art, blurred to colour fields ([ambient background](design-system.md#components)); it cross-fades in `durationSlow` when focus moves.
- **Recent row**: the suspended game first, with a "Paused" badge, then recently played games by last play date, at most 11, then the Library tile with the game count. The focused tile grows (`homeTile` to `homeTileFocused`), bottom-aligned; the row scrolls so the focused tile stays fully visible with at least one tile's edge visible on the side it can scroll to.
- **System row**: round buttons, centred: Library, Import (from M3), Controllers, Settings, Power. The focused button shows its label beneath.
- **Hint bar**, bottom right.

A game without art gets a generated tile: a gradient from a hue derived from its game id, a faint play glyph and the title in heading type. A game never shows its file name: until the M3 library brings real titles, the title is the file name without its extension, with `_` and `.` turned into spaces, bracketed and parenthesised tags removed (`(USA)`, `[!]`), and runs of spaces collapsed.

## Library

A grid under the status bar, which shows "Library" and the game count instead of controllers.

- **Tabs** (L1, R1): All, Favourites, Recently added, Two screens. A tab with no game is hidden; when only "All" remains, the tab bar is hidden. Tabs are collections, never platforms.
- **Sort and filter** (Y): a sheet with sort (recent, name, play time) and filters (never played, favourites). The platform filter lives here, last, labelled "Original platform".
- **Grid**: tiles of `libraryTile`, `libraryGapX` apart horizontally and `libraryGapY` vertically, which leaves room for the title (label type, one line, ellipsis) and a caption ("Played 4 h 12 min" or "Never played"). Columns: as many as fit between the `marginX` margins (6 on 16:9 and 16:10). Focused tile: ring only, no growth, so the grid never moves under the focus.
- **Jump** (L2, R2): previous or next letter when sorted by name, previous or next page otherwise. The letter shows for 600 ms next to the scrollbar.
- **Empty**: an outlined USB drive, "No games yet", one sentence on importing, one button ("How to prepare the drive") opening a help page.

## Journeys

### Start a game

1. A on a tile that is not the suspended game. If a game is suspended, the confirm dialog opens first (see [Switch games](#switch-games)).
2. `Launching`: the tile scales to the centre (`launchTile`, `durationLaunch`, `easingEnter`) over the game's blurred art, title beneath. The game unit starts at the same time.
3. When the game maps its first toplevel (`game_mapped`), the shell sends `show_game`; the compositor cross-fades home to game.
4. Before 1.5 s, B does nothing and HOME is held: if pressed, the overlay opens as soon as the game maps, so a quick launch is never cancelled by a stray press and HOME still answers. If 1.5 s pass without a mapped game, a spinner fades in under the title, and B or HOME cancels: the game is stopped and home returns.
5. If the game exits before mapping, the shell returns home with the matching notice ([Notices](#notices)).

Target: under 1.5 s from A to the game's first frame on a supported device, so the spinner is the exception.

### Pause and resume (HOME)

1. HOME during play: the shell maps the overlay, then pauses the game as [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) orders it (`Pause()`, then `FreezeUnit`, after 2 s at most), so HOME answers at once. The compositor dims and blurs the game; the panel slides in from the left (`durationBase`, `easingEnter`).
2. Overlay entries, top to bottom: Resume (focused), Home, Screen layout (two-screen games, M4), Game display (M1 polish, see open question 3), Controllers, a separator, Close game in the danger colour. The header shows the art, title, this session's play time and the total. The footer shows volume (adjustable with left and right when focused), battery and time.
3. Resume, B or HOME: the panel slides out (`durationBase`, `easingExit`) while the shell thaws the unit and calls `Resume()`; the overlay is unmapped when the slide ends.
4. Home: the shell sends `show_home`; once the `foreground` event confirms home, it unmaps the overlay. The game stays paused, first in the recent row, focused.
5. A on the suspended tile resumes it directly: the shell sends `show_game`, and on the `foreground` event thaws the unit and calls `Resume()`. No launch animation, the compositor cross-fade only. A game is never hidden while running.

### Close a game

From the overlay (Close game) or the game options sheet on the suspended tile:

1. Confirm dialog: art, "Close <title>?", "Progress since the game's last save will be lost.", buttons Cancel (focused) and Close.
2. Close: from the overlay, the shell first sends `show_home` and unmaps the overlay on the `foreground` event; then it stops the game. Home shows with the recent row focused where the closed game was.

### Switch games

A on another game while one is suspended opens the confirm dialog: "Close <title>?", "To play <title>", the same warning, Cancel (focused) and "Close and play". Confirming stops the suspended game, then starts the new one as in [Start a game](#start-a-game). One game runs at a time.

### Quick settings

HOME held 600 ms opens a panel from the right over any screen, the game included; outside a game, the device's quick button does too. In a game the quick button cannot reach the shell yet: only `guide` is delivered while a game has focus, and routing a second button is unverified in [ADR 0011](../adr/0011-input-focus-in-the-compositor.md). The panel shows time and date, volume, brightness, interface sounds, battery with estimated time left, connected controllers, Sleep, Power off. B, HOME or the quick button closes it. In a game, the game is paused while the panel is open, as with the overlay.

### First boot (M5)

Four steps, a progress indicator at the bottom, B goes back one step:

1. **Welcome**: language list, the current system language focused with a check mark. Each language is written in itself.
2. **Your controller**: "Press the confirm button" with its glyph, a face-button diagram; the button lights up when pressed and the line "Controller 1 ready" appears. Continues on A.
3. **Date and time**: time zone list (the one matching the language first), then the clock set with up and down. No network, so no automatic time.
4. **Your games**: how to import from a USB drive, with a button that opens the same help as the empty library. "Start" ends on home.

### Settings

A navigation column (`settingsNavWidth`) and a content column. Sections: Display, Sound, Controllers, Games, Storage, Language and region, System. Up and down move within a column; right enters content. B returns to the navigation column; left does too, except on a row whose value left adjusts. B from the navigation column returns home.

Rows: label on the left, value on the right. Value rows cycle with left and right (the value shows ‹ › when focused); toggles switch with A; sliders move with left and right in 5 % steps; rows that open a page show a chevron. A row's description, if any, shows under the list while it is focused. Changes apply immediately: there is no Save.

## The game picture

The game fills the output at the largest scale that fits, centred, keeping its aspect ratio, with sharp pixels. The bars that remain are filled with the game's own picture, blurred and darkened to 40 %, so the screen reads as one image rather than a small picture in black. The game's toplevel covers the whole output, so the bars are part of the game host's own frame: `hearth-emu` draws the fill, and the settings below reach it through a channel still to specify (open question 3 in [README.md](README.md#open-questions)). Until then the bars are black.

Two settings, in Settings > Display > Games and in the overlay's "Game display", in plain words: "Image sharpness" (Sharp, Soft) and "Fill the screen" (stretches to the full output; off by default).

## Notices

Top centre of the primary output, a pill with an icon and one sentence; they stack downward, newest on top, at most three. They never take focus.

A failure notice is shown only for an exit the shell did not request: a game the player closed or cancelled, even one systemd had to kill after `TimeoutStopSec`, ends silently.

| Event | Text | Duration |
|---|---|---|
| Game crashed | "<title> stopped unexpectedly. Your last save is safe." (relies on `hearth-emu` writing saves atomically, unverified) | 6 s |
| Display connection lost (status 6) | "<title> was closed when the display restarted. Its save was kept." | 6 s |
| Content unreadable | "<title> can't be read. The file may be damaged." | 6 s |
| Display failure | "<title> couldn't display its picture." | 6 s |
| Start failed | "<title> couldn't start." | 6 s |
| Volume | slider with value, top right instead of centre | 1.5 s after the last change |
| Controller connected or lost | "Controller 2 connected" / "Controller 2 disconnected" | 3 s |

Volume keys change the volume in 5 % steps on every screen, in game included. Notice durations are timers of the Rust state.

## Power key

A short press of the power key ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml) gives it to the shell) puts the console to sleep through logind. During a game the shell first maps the overlay and pauses the game as for HOME, then sleeps; on waking the overlay is shown with Resume focused. A long press powers off (logind). Sleep on every device is unverified.

## States and transitions

The state machine in `hearth-shell` implements this table. "Notice" means the notice above is shown on arrival.

| From | Event | To | Effects |
|---|---|---|---|
| Home Recent | A on a game, nothing suspended | Launching | start game |
| Home Recent | A on the suspended game | Playing | `show_game`; on `foreground`: thaw, `Resume()` |
| Home Recent | A on another game, one suspended | Confirm (switch) | |
| Home Recent | A on the Library tile or button | Home Library | |
| Home Recent | A on Settings | Settings | |
| Home Recent | A on Controllers | Settings, Controllers section | |
| Home Recent | A on Power | Power sheet (Sleep, Restart, Power off) | |
| Home Library | A on a game | as Home Recent | |
| Home Library | B or HOME | Home Recent (B: Library tile focused; HOME: first tile) | |
| Home (any) | ≡ on a game | Game options | |
| Game options | B | the screen it opened from | |
| Game options | HOME | Home Recent, first tile | |
| Game options | Close game | Confirm (close) | |
| Confirm (switch) | Close and play | Launching | stop suspended game, then start |
| Confirm (close), from home | Close | Home Recent | stop game |
| Confirm (close), from overlay | Close | Home Recent | `show_home`; on `foreground`: unmap overlay, stop game |
| Confirm, from home | Cancel or B | the screen it opened from | |
| Confirm, from home | HOME | Home Recent, first tile | |
| Confirm, from overlay | Cancel or B | Overlay | |
| Confirm, from overlay | HOME | Playing | thaw, `Resume()`, unmap overlay |
| Launching | game mapped | Playing, or Overlay if HOME was pressed | `show_game`; for Overlay: map overlay, pause |
| Launching | 1.5 s elapsed | Launching (spinner) | |
| Launching (spinner) | B or HOME | Home Recent | stop game |
| Launching | game exited or failed to start | Home Recent | notice |
| Playing | HOME released before 600 ms | Overlay, Resume focused | map overlay; `Pause()`; `FreezeUnit` (after 2 s at most) |
| Playing | HOME held 600 ms | Quick settings | map overlay; `Pause()`; `FreezeUnit` |
| Playing | power key, short press | Overlay, then sleep | map overlay; pause; logind `Suspend` |
| Playing | game exited without a request | Home Recent | notice |
| Overlay | Resume, B, HOME | Playing | thaw, `Resume()`, unmap overlay after the slide |
| Overlay | Home | Home Recent, game suspended and focused | `show_home`; on `foreground`: unmap overlay |
| Overlay | Close game | Confirm (close), over the overlay | |
| Overlay | quick, or HOME held 600 ms | Quick settings over the paused game | |
| Quick settings, from the overlay | B, HOME, quick | Overlay | |
| Quick settings, from Playing | B, HOME, quick | Playing | thaw, `Resume()`, unmap overlay |
| Quick settings, other | B, HOME, quick | the screen it opened from | |
| Home, sheets and dialogs over home, Settings | HOME held 600 ms, or quick | Quick settings | |
| Home or Settings | HOME | Home Recent, first tile focused | |
| Home or Settings | power key, short press | asleep; same screen on waking | logind `Suspend` |
| Settings | B from navigation | Home Recent | |
| First boot | HOME | Quick settings, without Sleep | |

After a shell restart the state is rebuilt from what the compositor resends on bind (`game_mapped`, `foreground`), the unit's `FreezerState` and the engine's `org.hearth.Game1` `State` ([engine units](../../protocols/engine-manifest.md#after-a-shell-restart)):

| Game mapped | Foreground | Unit and engine | Recovered state | Effects |
|---|---|---|---|---|
| no | home | running | Launching, timers restarted | |
| yes | game | running, `State` running | Playing | |
| yes | game | frozen, or `State` paused | Overlay, Resume focused | map overlay; `FreezeUnit` if not frozen |
| yes | home | frozen, or `State` paused | Home Recent, game suspended and focused | `FreezeUnit` if not frozen |
| yes | home | running | Home Recent, game suspended and focused | `Pause()`, `FreezeUnit` |
