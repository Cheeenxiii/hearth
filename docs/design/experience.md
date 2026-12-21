# Experience

## Principles

1. **The player forgets the games are emulated.** A game in Hearth behaves like a native game on a console or a PC. The interface never names a platform, a format or an emulation concept: no system names, codes or logos on tiles, in the overlay or in notices; none of the words ROM, core, BIOS, emulator, save state, shader, dump, or region applied to a game. The import help is the one place that names the file types Hearth accepts, because the player prepares those files. The original platform appears in two places only: the game's details and the library's platform filter. Saving is the game's own; closing a game is closing a game. Deliberate exceptions, where technical names appear because they belong to the player or the law:
   - the import summary shows the names of the files it could not import, which are the player's own files ([content.md](content.md#import));
   - the open-source licence list names each emulator core, a legal requirement ([content.md](content.md#about));
   - controller names and display names are shown as the devices report them, which includes Bluetooth pairing ([feedback.md](feedback.md#bluetooth-pairing), [feedback.md](feedback.md#displays), [content.md](content.md#controllers)).
2. **Content first.** Game art carries the colour; the interface is a warm, dark frame around it.
3. **One obvious action.** Every screen has one focused element, and A does the expected thing to it.
4. **Nothing waits for the user to understand the system.** No loading screen without progress, no error code, no dialog that asks a technical question.
5. **Console, not desktop** ([AGENTS.md](../../AGENTS.md)): no cursor, no window, no black frame, and HOME always answers (during first boot it opens quick settings, so the console can always be powered off). The exceptions: HOME does not answer during [boot](lifecycle.md#boot), on the [failure screen](lifecycle.md#unrecoverable-failure) or while the system [shuts down](lifecycle.md#power-off-and-restart); the screen is black while [asleep](lifecycle.md#sleep-and-wake) and during a forced power off.

## Screens

Interface strings quoted here are the English source text; translations live with the shell's other strings.

| Screen | Purpose | Shell state |
|---|---|---|
| Home, recent row | Resume or start a recent game; reach the library and system | `Home { view: Recent }` |
| Home, library | All games, as a grid | `Home { view: Library }` |
| Game options | Actions on one game | T5 Panel over Home |
| Confirm | Destructive or exclusive choice | dialog over the current screen |
| Launching | From the chosen tile to the game's first frame | `Launching { game }` |
| Playing | The game, nothing else | `Playing` |
| Overlay | Menu over a paused game, opened with HOME | `Overlay { entry }` |
| Quick settings | Volume, brightness, battery, controllers, power | panel over any screen |
| Settings | Everything that persists | `Settings { section, entry }` |
| First boot | Language, controller, date and time, first games | `FirstBoot { step }` (M5) |

Notices (volume, errors, controllers) never take focus; see [Notices](#notices).

## Home

From top to bottom, on every output size:

- **Status bar**: connected controllers on the left (one numbered dot each, in player order); battery and time on the right. Battery is hidden on devices without one.
- **Hero**: the focused game's title in display type, with one line of context under it: the total play time ("Played 12 h 40 min"), preceded by the date of the last session when the game is not suspended ("Yesterday · Played 12 h 40 min"). It never repeats "Paused": the tile's badge says it. The background is the [tint background](design-system.md#components): the focused game's key colour at `tintOpacity`, cross-fading in `durationSlow` when focus moves.
- **Recent row**: the suspended game first, with a "Paused" badge, then recently played games by last play date, at most 11, then the Library tile with the game count. The focused tile grows (`homeTile` to `homeTileFocused`), bottom-aligned; the row scrolls so the focused tile stays fully visible with at least one tile's edge visible on the side it can scroll to.
- **System row**: round buttons, centred: Library, Import (from M3), Controllers, Settings, Power. The focused button shows its label beneath.
- **Hint bar**, bottom right.

A game without art gets a flat tile in its key colour with its title in heading type ([GameTile](design-system.md#components)). A game never shows its file name: its title comes from its package or the catalog, and otherwise from the file name without its extension, cleaned as [ADR 0018](../adr/0018-game-library.md) specifies (separators turned into spaces, bracketed and parenthesised tags such as `(USA)` and `[!]` removed, a trailing article such as `, The` put back in front).

## Library

A grid under the status bar, which shows "Library" and the game count instead of controllers.

- **Tabs** (L1, R1): All, Favourites, Recently added, Two screens. A tab with no game is hidden; when only "All" remains, the tab bar is hidden. Tabs are collections, never platforms.
- **Sort and filter** (Y): a T5 Panel; its sections and values are in [content.md](content.md#sort-and-filter).
- **Grid**: tiles of `libraryTile`, `libraryGapX` apart horizontally and `libraryGapY` vertically, which leaves room for the title (label type, one line, ellipsis) and a caption ("Played 4 h 12 min" or "Never played"). Columns: as many as fit between the `marginX` margins (6 on 16:9 and 16:10). Focused tile: ring only, no growth, so the grid never moves under the focus.
- **Jump** (L2, R2): by letter or by page, depending on the sort ([content.md](content.md#sort-and-filter)). The letter shows for 600 ms next to the scrollbar.
- **Empty**: text and one button, no icon: "No games yet", one sentence on importing, the button "How to prepare the drive" opening a help page.

## Journeys

### Start a game

1. A on a tile that is not the suspended game. If a game is suspended, the confirm dialog opens first (see [Switch games](#switch-games)).
2. `Launching`: the tile scales to the centre (`launchTile`, `durationLaunch`, `easingEnter`) over the tint background, title beneath. The game unit starts at the same time.
3. When the game maps its first toplevel (`game_mapped`), the shell sends `show_game`; the compositor cross-fades home to game.
4. Before 1.5 s, B does nothing and HOME is held: if pressed, the overlay opens as soon as the game maps, so a quick launch is never cancelled by a stray press and HOME still answers. If 1.5 s pass without a mapped game, a [Spinner](design-system.md#components) fades in under the title, and B or HOME cancels: the game is stopped and home returns.
5. If the game exits before mapping, the shell returns home with the matching notice ([Notices](#notices)).

Target: under 1.5 s from A to the game's first frame on a supported device, so the spinner is the exception.

### Pause and resume (HOME)

1. HOME during play: the shell maps the overlay, then pauses the game as [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) orders it (`Pause()`, then `FreezeUnit`, after 2 s at most), so HOME answers at once. The compositor dims the game; the panel slides in from the left (`durationBase`, `easingEnter`).
2. Overlay entries, top to bottom: Resume (focused), Home, Screen layout (two-screen games, M4), Controllers, a separator, Close game in the danger colour. The header shows the art, title, this session's play time and the total. The footer shows volume (adjustable with left and right when focused), battery and time.
3. Resume, B or HOME: the panel slides out (`durationBase`, `easingExit`) while the shell thaws the unit and calls `Resume()`; the overlay is unmapped when the slide ends.
4. Home: the shell sends `show_home`; once the `foreground` event confirms home, it unmaps the overlay. The game stays paused, first in the recent row, focused.
5. A on the suspended tile resumes it directly: the shell sends `show_game`, and on the `foreground` event thaws the unit and calls `Resume()`. No launch animation, the compositor cross-fade only. A game is never hidden while running.

### Close a game

From the overlay (Close game) or the game options panel on the suspended tile:

1. Confirm dialog: art, "Close <title>?", "Progress since the game's last save will be lost.", buttons Cancel (focused) and Close.
2. Close: from the overlay, the shell first sends `show_home` and unmaps the overlay on the `foreground` event; then it stops the game. Home shows with the recent row focused where the closed game was.

### Switch games

A on another game while one is suspended opens the confirm dialog: "Close <title>?", "To play <title>", the same warning, Cancel (focused) and "Close and play". Confirming stops the suspended game, then starts the new one as in [Start a game](#start-a-game). One game runs at a time.

### Quick settings

HOME held 600 ms opens a panel from the right over any screen, the game included; the device's quick button does too, in a game included ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md); unverified until the image runs the Steam Deck controller twin). The panel shows time and date, volume, brightness, interface sounds, battery with estimated time left, connected controllers, Sleep, Power off. B, HOME or the quick button closes it. In a game, the game is paused while the panel is open, as with the overlay.

### First boot (M5)

Five steps on a T4 Stage, the first at the first screen after an installation or a factory reset; B goes back one step and HOME opens quick settings without Sleep. Specified in [lifecycle.md](lifecycle.md#first-boot).

### Settings

A navigation column (`settingsNavWidth`) and a content column. Sections: Display, Sound, Controllers, Games, Storage, Language and region, System. Up and down move within a column; right enters content. B returns to the navigation column; left does too, except on a row whose value left adjusts. B from the navigation column returns home.

Rows: label on the left, value on the right. Value rows cycle with left and right (the value shows `chevron_left` and `chevron_right` when focused); toggles switch with A; sliders move with left and right in 5 % steps; rows that open a page show a `chevron_right`. A row's description, if any, shows under the list while it is focused. Changes apply immediately: there is no Save.

## The game picture

The game fills the output at the largest scale that fits, centred, keeping its aspect ratio. The bars that remain are black by default.

One global setting group, Settings > Display > "Game picture" ([content.md](content.md#display)), in plain words: "Sharpness" (Sharp, Soft), "Around the picture" (Black bars, Blurred picture) and "Fill the screen" (stretches to the full output; off by default). The overlay has no entry for them.

"Blurred picture" fills the bars with the game's own frame, blurred and darkened. The game's toplevel covers the whole output, so the bars are part of the game host's own frame: `hearth-emu` draws the fill from the game's frame, and the shell passes the settings when it starts the game and, for an open game, through properties of its D-Bus interface ([ADR 0016](../adr/0016-game-host-draws-around-the-picture.md)). The compositor draws no blur; under the overlay it only dims the game.

## Notices

Notices are drawn on the notice layer, top centre of the primary output, and never take focus. Anatomy, stacking, durations and sounds are specified in [feedback.md](feedback.md#notice-rules). Notices for game exits and the shell's other game events:

A failure notice is shown only for an exit the shell did not request: a game the player closed or cancelled, even one systemd had to kill after `TimeoutStopSec`, ends silently.

| Event | Text | Duration |
|---|---|---|
| Game crashed | "<title> stopped unexpectedly. Your last save is safe." (a save is durable within 5 s of the game writing it, [ADR 0013](../adr/0013-game-saves.md)) | 6 s |
| Display connection lost (status 6) | "<title> was closed when the display restarted. Its save was kept." | 6 s |
| Save failed at the end of the game (status 7) | "<title> was closed because its progress couldn't be saved. Storage may be full." | 6 s |
| Content unreadable | "<title> can't be read. The file may be damaged." | 6 s |
| Display failure | "<title> couldn't display its picture." | 6 s |
| Start failed | "<title> couldn't start." | 6 s |

Volume and controller notices are in [feedback.md](feedback.md#volume-and-brightness).

## Power key

A short press of the power key puts the console to sleep, a long press powers off; during a game the shell first pauses it as for HOME. Specified in [lifecycle.md](lifecycle.md#sleep-and-wake).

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
| Home Recent | A on Power | Power menu, a T6 Dialog (Sleep, Restart, Power off) | |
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
| Home, panels and dialogs over home, Settings | HOME held 600 ms, or quick | Quick settings | |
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
