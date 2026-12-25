# Experience

## Principles

1. **The player forgets the games are emulated.** A game in Hearth behaves like a native game on a console or a PC. The interface never names a platform, a format or an emulation concept: no system names, codes or logos on tiles, in quick access or in notices; none of the words ROM, core, BIOS, emulator, save state, shader, dump, or region applied to a game. The import help is the one place that names the file types Hearth accepts, because the player prepares those files. The original platform appears in two places only: the game's details and the library's platform filter. Saving is the game's own; closing a game is closing a game. Deliberate exceptions, where technical names appear because they belong to the player or the law:
   - the import summary shows the names of the files it could not import, which are the player's own files ([content.md](content.md#import));
   - the open-source licence list names each emulator core, a legal requirement ([content.md](content.md#about));
   - controller names, display names and [network names](content.md#the-network-list) are shown as the devices report them, which includes Bluetooth pairing ([feedback.md](feedback.md#bluetooth-pairing), [feedback.md](feedback.md#displays), [content.md](content.md#controllers)).
2. **Content first.** Game art carries the colour; the interface is a neutral, dark frame around it. The one other colour is a player's own [avatar](design-system.md#components).
3. **One obvious action.** Every screen has at most one focused element, and A does the expected thing to it ([Focus on entry](navigation.md#focus-on-entry)).
4. **Nothing waits for the user to understand the system.** No loading screen without progress, no error code, no dialog that asks a technical question.
5. **Console, not desktop** ([AGENTS.md](../../AGENTS.md)): no cursor, no window (one exception, an [installer that asks questions](../adr/0056-a-pointer-moved-by-the-controller.md), opened by the player as a last resort), no black frame, and HOME always answers: a press goes home, a hold opens [quick access](#quick-access) (during first boot and the installer, which have no home, only the hold acts, and the menu has no Sleep, so the console can always be powered off); its exceptions are listed in [navigation.md](navigation.md#exceptions-to-home). The screen is black while [asleep](lifecycle.md#sleep-and-wake) and during a forced power off.
6. **One place per setting.** Every setting can be changed in exactly one place in the interface. Any other place may only link to it, with a row that opens that page, and never shows its own control. The hardware keys (volume, brightness, power) are not places of the interface. The setup steps of [first boot](lifecycle.md#first-boot) and of the [installer](lifecycle.md#installation) set a value once, as the initial setup flow, and are not a second place. A status (battery, time, Wi-Fi and airplane mode in the status area) is not a setting. Four settings have two places that show the same value: the volume and the display mode, because each is a quick action as well as a setting ([ADR 0026](../adr/0026-display-switching-without-dialogs.md)), [airplane mode](content.md#airplane-mode), which a player turns on in a hurry, over a game, as a plane leaves, and the arrangement of the on-screen keyboard, because a player who meets the wrong letters changes them there, and one who prepares the console looks for it in Settings. The places:

   | Setting | Its one place |
   |---|---|
   | Volume | Quick access and Settings > Sound, the same setting |
   | Brightness | Quick access |
   | Display mode (External, This screen, Both) | Quick access (Screen) and Settings > Display (Screen), the same setting |
   | Audio output, interface sounds | Settings > Sound |
   | Theme, the current profile's; interface size, reduced motion, screen off, sleep after, game picture, screen arrangement | Settings > Display |
   | Language, time zone, date and time, time format | Settings > Language and region |
   | Controllers: pairing, player order, test, button layout, vibration | Settings > Controllers |
   | Arrangement of the on-screen keyboard | Its key on the keyboard and Settings > Language and region (Keyboard layout), the same setting |
   | Wi-Fi, known networks, wired connection | Settings > Network |
   | Power actions (sleep, restart, power off) | The power menu (Sleep, Restart, Power off), opened from Home's power button, from quick access, which also has Sleep, and by holding the power key, whose short press sleeps; dialogs that ask for one in context (critical battery, installer, end of an update or reset) keep their own buttons |
   | Layout of an open two-screen game | Quick access (Layout) |
   | Favourite, the current profile's | [Page of the game](content.md#game-page) |
   | Profiles: the current one, name, picture, adding, removing | [Profiles](content.md#profiles), opened from Home's profile button. Starting a game as another player also makes that profile the current one ([Who's playing?](#whos-playing)) |
   | Sort | Sort and filter panel |

7. **The controller is enough.** Every journey, from first boot to factory reset, completes with a controller alone: no step needs a keyboard, a mouse, a touch screen or another device, and no journey asks for text before the on-screen keyboard exists (Profiles, keyboard and touch), a Wi-Fi password included; it serves the controller as well as touch. A keyboard, where one is connected, is an alternative for the same actions and never the only way. A program that Hearth starts outside its own interface, such as a game or a third-party client, is launched only once its controller path is known. Touch opens a game or an app from home ([Touch](interaction.md#touch)), beside the controller and never in its place. Three exceptions, all outside the interface, are the whole list; other documents refer to it:
   - (a) Preparing a USB drive on a computer: games, a system update, the installer.
   - (b) The firmware, before Hearth's first frame, including choosing the boot device for the installer, which uses the device's own key, taken from its manufacturer's documentation ([lifecycle.md](lifecycle.md#installation)).
   - (c) The power key where no controller can answer: powering the console on, waking it where controller wake is unavailable ([lifecycle.md](lifecycle.md#sleep-and-wake)), the failure screen with no paired controller, the last-resort boot sentence and a forced power off.
   With no device that can drive the interface, the shell shows the [no-controller state](feedback.md#no-controller), so a console with none says what to do.

## Screens

Interface strings quoted here are the English source text; translations live with the shell's other strings.

| Screen | Purpose | Shell state |
|---|---|---|
| Home, recent row | Resume or start a game; reach the library, the page Add and settings | `Home { view: Recent }` |
| Home, library | All games, as a grid, past 12 games | `Home { view: Library }` |
| Page of a game | One game: its facts, and what can be done with it | T11 Item |
| Profiles, and a profile's page | Choose the player whose home shows; add, edit and delete profiles | T2 Grid, T3 List (Profiles, keyboard and touch) |
| Who's playing? | The player of the game about to start, with two profiles or more | T6 Dialog over the current screen (Profiles, keyboard and touch) |
| Confirm | Destructive or exclusive choice | dialog over the current screen |
| Launching | From A on a tile to the game's first frame; its cover at the centre, home black behind it | `Launching { game }` |
| Playing | The game, nothing else | `Playing` |
| Quick access | [Quick access](#quick-access), the one menu of the console, opened with a hold of HOME or `quick` over any screen | `QuickAccess { entry }`: a T5 Panel over any screen; the game under it goes on |
| Settings | Everything that persists | `Settings` |
| First boot | Language, controller, date and time, interface size, first profile, first games | `FirstBoot` |

Notices (errors, controllers, battery) never take focus; see [Notices](#notices).

## Home

From top to bottom, on every output but a [small screen](templates.md#small-screens), which arranges the same elements in its own way:

- **Status area**, top right, left to right: the airplane icon, in [airplane mode](content.md#airplane-mode) only (Network and wireless), the Wi-Fi icon, shown only while the console is connected by Wi-Fi (Network and wireless; [feedback.md](feedback.md#network)), then the battery (hidden on devices without one) and the time. Home and [quick access](#quick-access) are the only places that show them: every other screen leaves that corner empty, as the Settings of the Switch do ([capture](https://press-start.com.au/news/nintendo/2017/02/27/heres-all-the-settings-on-the-nintendo-switch/)), since HOME shows them from anywhere. A low battery is announced on every screen by its [notice](feedback.md#battery). No date appears on Home.
- **Profile button** (Profiles, keyboard and touch), top left: the current profile's [avatar](design-system.md#components), a round button always shown, also with one profile. Its disc is `profileButton` wide, its left edge at `marginX` and its top at `marginTop`: it fills the height of the status bar, so its centre is on the line of the time, and at every size and interface size it stays inside the margins and clear of the title of the focused tile, which starts right under it at the largest interface size. It is a container of its own above the recent row: up from any slot of the recent row focuses it, down goes back to the slot left, and B goes to the recent row, with the hint "Back"; left, right and up meet an edge. While it is focused, the focus ring surrounds it and the profile's name shows beside it, `space3` from the ring, centred on its line, in label type, `textPrimary`, one line, fading in `durationFast`. A opens [Profiles](content.md#profiles), with the hint "Open"; ≡ and Y do nothing.
- **Title of the focused tile**: a small title, one line in label type (ellipsis at the tile's width), left-aligned with the focused tile and `space3` above its focus ring; it shows only while a game tile or the Library tile, which reads "Library", has focus, and is hidden on a tile without art, which shows its title inside, on empty slots, on the system row and on the profile button. It follows the focus and cross-fades in `durationFast`. There is no hero and no context line: the current profile's play time and last played are on the [page of the game](content.md#game-page) (≡ on the game). It never repeats "Paused": the tile's badge says it.
- **Background**: `bgBase`, with the picture of the current profile's [theme](content.md#themes) over it when it has one. It fades with the view, and no other screen has it.
- **Recent row**: every game and app when the console holds 12 or fewer, with no Library tile; past 12, the 12 most recent, then the Library tile with their number, which opens the [library](#library). Order: the suspended game first, with a "Paused" badge, then by most recent activity: the later of the current profile's last play and the time the game was added, so a game just imported comes first for every player ([ADR 0029](../adr/0029-player-profiles.md)). The games of one import are all added at the time it started: they come by title, after a game played since. Every tile is `homeTile` and the focused one shows the focus ring only, so the row never moves under the focus; the row scrolls so the focused tile stays fully visible with at least one tile's edge visible on the side it can scroll to.
- **Empty slots**: the row always has 12 slots. Slots without a game are drawn empty ([EmptySlot](design-system.md#components)) after the last game, so the row keeps its place and length with 0, 3 or 12 games. Focus rests on an empty slot as on a tile, with the same focus ring, and moves through the empty slots to the row's end, the row scrolling with it; nothing acts there: A and ≡ do nothing, with no hint and no feedback sound (as observed on the Switch by the project owner), and no title shows. With no game, focus starts on the first slot ([Focus on entry](navigation.md#focus-on-entry)); a removed game leaves focus where [stable focus](navigation.md#navigation-stack) puts it, on a slot when no game follows.
- **System row**: round buttons, Add ([content.md](content.md#add)), Settings and Power, which opens the [power menu](lifecycle.md#power-menu), together in one group centred horizontally: one `bgRaised` pill, its ends concentric with the round buttons, with `space3` of padding around them. The focused button shows its label beneath the shape. The library has no button: the Library tile is its one way in.
- **Bottom left**, at `marginX` from the left and `marginBottom` from the bottom: the connected controllers (one `game-controller` icon, then one numbered dot each, in player order) and, while `screen-choice` holds, the icon of the current display mode ([multi-screen.md](multi-screen.md#display-modes)), `space5` after the controllers. Neither takes focus.
- **Hint bar**, bottom right.

The row follows the Switch, whose HOME Menu shows the games in one row up to 12 and, past 12, adds an entry at its end that opens a grid of all of them ([Nintendo Everything](https://nintendoeverything.com/?p=474051), [My Nintendo News](https://mynintendonews.com/2017/03/10/switch-home-menu-changes-when-you-own-more-than-12-games/)). Empty slots fill a Switch row with fewer than 12 games ([GBAtemp](https://gbatemp.net/threads/i-have-three-blank-squares-when-i-scroll-right-on-my-switch.534390/)). Focus rests on the empty slots, which show nothing and do nothing, and starts on the first one with no software: observed on a Switch by the project owner. The order of the row is not in these sources: unverified.

A game without art gets a plain grey tile with its title ([GameTile](design-system.md#components)). A game never shows its file name: its title comes from its package or the catalog, and otherwise from the file name without its extension, cleaned as [ADR 0018](../adr/0018-game-library.md) specifies (separators turned into spaces, bracketed and parenthesised tags such as `(USA)` and `[!]` removed, a trailing article such as `, The` put back in front).

## Library

A grid of every game, under the status bar, which shows "Library" and the number of games of the tab, or of apps on theirs. It exists only past 12 games and apps, opened by the Library tile ([Home](#home)); when a removal leaves 12 or fewer, it closes ([opener gone](navigation.md#navigation-stack)).

- **Tabs** (L1, R1): All, Favourites, Recently added (the 12 games added last, the newest first) and Two screens (the games made for a console with two screens). Apps have a tab of their own, "Apps", the last one, and "All" reads "Games" beside it ([ADR 0041](../adr/0041-recipes.md#apps)). A tab that holds nothing is hidden, whatever the filters leave of the others; when only one remains, the tab bar is hidden. A tab change focuses the first tile of the new tab. Tabs are collections, never platforms. Favourites, play time and last played are the current profile's, here and in the sort and the filter.
- **Sort and filter** (Y): a T5 Panel; its sections and values are in [content.md](content.md#sort-and-filter). Recently added and Apps have an order of their own: Y does nothing there, and shows no screen action.
- **Grid**: tiles of `libraryTile`, `libraryGap` apart, the same between rows as between columns. A tile shows its art alone, or its title without art. The title of the focused game is at the bottom left, at `marginX`, on the line of the hints: label type, one line, with an ellipsis `space5` before the hints, `space5` before the play time in `textTertiary` ("Played 4 h 12 min" or "Never played"). So the games stay close to each other. The grid is left-aligned at `marginX`, like the title and the tabs. Columns n = floor((W − 2 × `marginX` + `libraryGap`) / (`libraryTile` + `libraryGap`)), which is 7 on 16:9 and 6 on 16:10; the tile width fills the row: (W − 2 × `marginX` − (n − 1) × `libraryGap`) / n, so `libraryTile` is the minimum width (about 228.6 on 16:9, 240 on 16:10). The header (title, tabs and screen action) is opaque `bgBase` down to `space4` above the first visible row, then a `space4` fade, so nothing of a scrolled row shows between the tabs and the grid. The hint zone below `contentBottom` is opaque `bgBase`, with a `hintFade` fade above it; a [ScrollIndicator](design-system.md#components) shows when the grid overflows. The focused tile grows in its slot, with its ring, and nothing around it moves.
- **Jump** (L2, R2): by letter when the sort of the tab is by name, by page otherwise, so with the default sort (last played) no letter shows ([content.md](content.md#sort-and-filter)). The library's hints are "Options" (menu button), "Back" and "Play", which is the hint limit of three; the jump is not hinted, and its indicator appears when it is used. A title is sorted and jumped to without its accents, and those that start with no letter come first, under "#". The letter shows for 600 ms, centred on the grid, over a `bgBase` scrim at 40 % that covers the grid.
- **Opening**: a fresh entry shows the first tab with focus on the first tile in the current sort; returning from a panel or the page of a game restores the tile that opened it ([navigation.md](navigation.md#focus-on-entry)).

## Journeys

### Start a game

1. A on a tile that is not the suspended game, or Play on [its page](content.md#game-page). With two profiles or more, ["Who's playing?"](#whos-playing) opens first. Then, if a game is suspended, the confirm dialog opens (see [Switch games](#switch-games)).
2. `Launching`: the game's cover leaves its tile for the centre of the screen, and home, or the library, goes black behind it ([Motion](design-system.md#motion)). A launch from a layer (Play on the page of the game, a profile in "Who's playing?", "Close and play" in the switch dialog) closes the layers first; from the page, the cover leaves from there. The screen underneath stays as it was, for the way back; on home the row shows no suspended game and no "Paused" badge, because a suspended game is closed before another launches ([Switch games](#switch-games)). The game unit starts at the same time, and nothing waits for the cover. With reduced motion, the cover fades in at the centre.
3. When the game maps its first toplevel (`game_mapped`), the shell sends `show_game`; the compositor cross-fades the screen to the game, and the cover, which grows as it fades, opens on it. The stack is cleared to Home at that moment (Playing), so Home shows the game first when the player returns. The row keeps its order until then: the game takes the first place, focused, once it hides home, never during the cross-fade.
4. Before the spinner shows, B does nothing, so a quick launch is never cancelled by a stray press. If 1 s passes without a mapped game, a [Spinner](design-system.md#components) appears on the cover, and B cancels: the game is stopped and the cover goes back to its tile, focused on the screen that launched it. A hold of HOME, or `quick`, opens quick access over that screen, before the spinner or after, and the launch continues; if the menu is still open when the game maps, the game starts under it and the menu stays open over Playing, gaining its game entries with focus unchanged. While the spinner shows, the only hint is B Cancel.
5. A press of HOME during a launch changes nothing on screen: the launch goes on, and the game stays behind Home. When it maps, the shell pauses it at once instead of showing it, and Home shows it first and focused, with its badge; from a launch in the library, Home shows at that moment ([HOME](navigation.md#home)).
6. If the game exits or fails to start before mapping, the shell returns to the screen that launched it, the tile focused, with the matching notice ([Notices](#notices)).

Target: under 1 s from A to the game's first frame on a supported device, so the spinner is the exception.

### Who's playing?

Milestone: Profiles, keyboard and touch. Playing a game that is not suspended asks who plays when the console has two profiles or more; with one profile it never asks, and Resume never does, since an open game always belongs to the current profile.

- **Dialog.** A T6 Dialog over the screen, or over the [page of the game](content.md#game-page) when Play there opened it: the game's art, title "Who's playing?", the game's title as its subtitle, then the [ProfileTile](design-system.md#components)s of every profile in one row, in the order of [Profiles](content.md#profiles), the current one focused and marked, or the one chosen while a [change of profile](content.md#profiles) waits. No buttons and no "Add a profile". Left and right move, stopping at the ends. Hints: B Cancel, A Choose.
- **A** starts the game as the focused profile ([Start a game](#start-a-game)): that profile becomes the current one, then the game starts with its saves. With another game suspended, A opens the [switch dialog](#switch-games) over this one instead, and nothing changes before "Close and play", which closes both layers. While a game's unit has not ended, the launch waits for it, and the profile changes only then ([Profiles](content.md#profiles)). Cancel or B there comes back here, the chosen profile focused.
- **B** cancels: nothing starts, nothing closes, and the current profile stays. The focus is back on the game's tile, or on Play on the page. The dialog closes the same way by itself when its game, which was closing, turns out to be still open ([End of a game](navigation.md#end-of-a-game)): the game is suspended again, and A resumes it.
- **The launch** keeps the screen as it was, by the rule that nothing moves during one: the profile button shows the new profile as soon as it is the current one, and the order of the row or the grid, the Favourites tab and the play times follow when the launch ends. After a launch that is cancelled or fails, the profile chosen stays the current one, or becomes it once the game that was closing has ended, as a choice in [Profiles](content.md#profiles) does; a change dropped because that game could not be closed leaves the profile as it was. The launch over, focus is on the game's tile, or on what the screen's fresh rule names when that profile's row or tab does not show the game (a library tab that is gone gives way to "All").

### Quick access

**Quick access** is the panel that holding HOME opens: the state `QuickAccess` in the shell, and the node "Quick access" in the graph. On a [small screen](templates.md#small-screens) it is a sheet from the bottom, with the same entries.

A hold of HOME, once it has lasted 500 ms, opens quick access on every screen but those listed in [Exceptions to quick access](navigation.md#exceptions-to-quick-access): in a game, on home, in the library, in Settings, over a panel or a dialog, during first boot and in the installer. The device's quick button (`quick`) opens the same menu, on press ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md); unverified until the image runs the Steam Deck controller twin). There is no second menu. A second hold, `quick` or B closes it; a short press of HOME goes home from it, as from everywhere ([HOME](navigation.md#home), [ADR 0038](../adr/0038-home-goes-home.md)). It is a T5 Panel from the right (`overlayPanelWidth`) on the primary output; its header shows the status bar's right group, the same one (the airplane icon in airplane mode, the Wi-Fi icon when connected, the battery, the time), at the same place, covering it on Home, so nothing is shown twice and nothing vanishes; the rest of the status bar stays, dimmed. Back and HOME on each screen are specified in [navigation.md](navigation.md#ways-back-and-exceptions).

1. **Opening.** The shell maps the panel, which fades in as it travels from the right ([design-system.md](design-system.md#motion)), and does nothing else: a game under it goes on, picture and sound ([ADR 0038](../adr/0038-home-goes-home.md)), so the volume is set by ear and closing the menu breaks nothing. The controllers go to the menu: the game sees every button released, and receives nothing until the menu closes. What is under the panel stays visible, lightly dimmed by the compositor (`scrimLight`).
2. **Contents**, top to bottom:

   | Part | Content | Shown |
   |---|---|---|
   | Header | The status bar's right group, the same one: the airplane icon (in airplane mode only), the Wi-Fi icon (only while connected), the battery (hidden on devices without one) and the time, right-aligned at `marginX` from the panel's right edge, the status bar's own right inset, so the group sits exactly where Home's status bar shows it ([StatusBar](design-system.md#components)); no date | Always |
   | Game block | The open game's art (`panelArt`), title, then two caption lines (`captionLine` high, `textSecondary`): "Played 12 h 40 min" and "Session 47 min" | A game is open (playing or suspended) |
   | Volume | Level row, icon `speaker-high` (`speaker-x` when muted), left and right in 5 % steps | Always |
   | Screen | A value row, icon `monitor` in every mode, whose value shows as text: left and right cycle External, This screen, Both, with no repeat while held; the value applies once it has rested for 1 s ([multi-screen.md](multi-screen.md#display-modes)) | `screen-choice`: an external display is connected, the device has a built-in panel and its lid is not closed |
   | Brightness | Level row, icon `sun`, left and right in 5 % steps, on the built-in panel | An enabled built-in panel has a backlight |
   | Airplane mode, icon `airplane` | A toggle row ([Airplane mode](content.md#airplane-mode)): A turns it on or off, and the menu stays open | The console has a battery and a radio, is installed and its first boot is done |
   | Layout, icon `columns` | A value row: left and right cycle the layouts of [multi-screen.md](multi-screen.md#one-output) | Both screens of an open two-screen game share one output |
   | Keyboard, icon `keyboard` | Opens the [keyboard over the program](keyboard.md#over-a-program) | A PC game, or a game or an app from a recipe, is in front, and its keyboard is not open |
   | Change disc, icon `disc` | Opens the list of the game's discs ([Change disc](#change-disc)) | The game in front comes on several discs |
   | Close game, icon `x` | Opens the close dialog of [Close a game](#close-a-game) | A game is open |
   | Sleep, icon `moon` | Requests sleep ([lifecycle.md](lifecycle.md#sleep-and-wake)) | Where the device can sleep, and not while a write is in progress |
   | Power, icon `power` | Opens the power menu, a T6 Dialog ([lifecycle.md](lifecycle.md#power-menu)) | Not while a write is in progress ([System events](navigation.md#system-events)) |

   The game block sits under the header, above the entries. The entries form three groups, `space4` apart, with no headers: the levels, the screen and airplane mode, then Keyboard, Change disc and Close game, then Sleep and Power, so that the menu opens on what a player adjusts without leaving the game, and the two ways to stop the console sit together at the end. No entry goes back to the game, since closing the menu does, nor home, since a press of HOME does. A group with no entry leaves no gap. Its bottom row holds, right-aligned, the hints of the focused element, derived as everywhere ([navigation.md](navigation.md#button-grammar)): B Back, then A Choose on an entry, A Turn on or Turn off on Airplane mode, or the D-pad Adjust on a value or level row. **Overflow.** The header (with the game block) and the bottom row are fixed, and only the entries scroll between them. The [Panel](design-system.md#components) fade rule applies: a fade in `bgOverlay` under the header, opaque at its bottom edge and transparent `panelFade` below it, and the focused entry stays at least `panelFade` + `space4` above the bottom row.

   Focus starts on Volume every time, where A does nothing, so that a stray A neither leaves the game nor puts the console to sleep. The volume is in Settings > Sound too ([principle 6](#principles)), and Brightness is the only control of its value in the interface; the hardware keys also change both and show the [level indicator](feedback.md#volume-and-brightness), which is hidden while this menu is open. The Screen row is the quick place of the display mode; the same setting is in Settings > Display ([principle 6](#principles)). During first boot and in the installer the menu has the entries Volume, Screen (with `screen-choice`), Brightness and Power, with no game block ([lifecycle.md](lifecycle.md#first-boot), [lifecycle.md](lifecycle.md#installation)).
3. **Closing.** B, a hold of HOME or `quick`: the panel fades out as it goes back to the right ([design-system.md](design-system.md#motion)) and the window is unmapped once it has faded; the controllers go back to the game then. A game suspended behind another screen stays suspended.
4. **HOME.** A press goes home, as from everywhere. The stack is cleared to Home. With a game in the foreground the shell pauses it as [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) orders it (`Pause()`, then `FreezeUnit`, after 2 s at most), then sends `show_home`; once the `foreground` event confirms home, it unmaps the menu. The game stays paused, first in the recent row, focused. With no game open, or over another screen, the menu closes onto home's recent row, whose first slot is focused ([navigation.md](navigation.md#focus-on-entry)).
5. A on the suspended tile resumes it: the shell sends `show_game`, and on the `foreground` event thaws the unit and calls `Resume()`. The cover leaves its tile as for a launch, over the compositor's cross-fade, which is not delayed. A game is never hidden while running.

### Change disc

A game that comes on several discs asks for the next one at some point, as on its own console, and waits for the player to put it in. Quick access over that game has the entry Change disc, which opens a T6 Dialog over the menu, titled "Change disc", with a row for each disc: "Disc 1", "Disc 2", and so on, under the number that the disc has in its name when the set lacks some ([ADR 0031](../adr/0031-games-of-several-files.md)). The disc in the drive has a check and the focus.

1. A on another disc closes the dialog and the menu, and the game goes on. The lid opens, stays open for 3 seconds and closes on the disc chosen ([`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml)), which the game notices as it did a player changing discs.
2. A on the disc in the drive, or B, goes back to the menu. After a change that failed, A on that disc puts it in again.
3. When the disc cannot be read, the one before it goes back in the drive and a notice says "The disc couldn't be changed" ([Notices](#notices)).

The game starts the next time with the disc that was in the drive last. Hearth never changes the disc by itself: nothing tells which one a game waits for.

### Close a game

From quick access (Close game) or the page of the suspended game:

1. Confirm dialog: art, "Close <title>?", "Progress since the game's last save will be lost." (another text while a save has failed, [feedback.md](feedback.md#storage)), buttons Cancel (focused) and Close game.
2. Close game: from quick access, the shell first pauses the game and sends `show_home` if the game is in the foreground, and unmaps the menu on the `foreground` event; then it stops the game. Home's recent row shows with its first tile focused ([navigation.md](navigation.md#focus-on-entry)). When the game was not in the foreground, the screen under the menu stays. From the page of the game, the screen under the page stays. On "Close failed: the game is still open" ([notices](#notices)) the dialog closes as for a success, and the game stays suspended and first.

### Switch games

A on another game while one is suspended opens the confirm dialog: the art of the suspended game, "Close <title>?", "To play <title>" with the art of the other game, the same warning, Cancel (focused) and "Close and play". Confirming stops the suspended game and, once it has ended, makes the profile chosen the current one, then starts the new game as in [Start a game](#start-a-game). One game runs at a time. With two profiles or more, this dialog comes after ["Who's playing?"](#whos-playing), so that backing out of either costs nothing.

### First boot

Milestone: Developer mode and polish. Six steps on a T4 Stage, the first at the first screen after an installation or a factory reset; B goes back one step (nothing on Language, the first) and holding HOME opens quick access, with no Sleep entry. Specified in [lifecycle.md](lifecycle.md#first-boot).

### Settings

The sections are tabs on the line of the title, each an icon ([content.md](content.md#settings)), the open one with its name; under them, the rows of the open section at the left, and at the right what the focused row is about: its picture, its name and its explanation ([T3 List](templates.md#templates)). Sections: Display, Sound, Controllers, Network (only with network hardware), Games, Storage, Language and region, System. L and R go to the section before and after from anywhere in Settings, a page opened from a row included, except the controller test, player order, pairing, the update and the factory reset; they stop at the first and the last. The tabs never take the focus: up and down move among the rows, and B on a row returns to Home with the Settings button focused. Left and right only adjust a value; elsewhere they give boundary feedback. Settings opens on the first section (Display), on its first row; a section opened again within the same visit restores its last row ([navigation.md](navigation.md#focus-on-entry)).

The picture shows what a setting changes or what a row names: the last game played with the picture, the bars and the fill of the [game picture](#the-game-picture) as chosen, the controller with the button that confirms, the letters of the keyboard, the time, how full the storage is, the cover of a game to remove, the icon of a device or a network. A setting with nothing to show has its name and explanation alone.

Rows: label on the left, value on the right. Value rows cycle with left and right (the value shows `caret-left` and `caret-right` when focused); toggles switch with A; sliders move with left and right in 5 % steps; rows that open a page end with a `caret-right` ([Row](design-system.md#components)). Changes apply immediately, except the Screen row, which applies once its value has rested ([display modes](multi-screen.md#display-modes)): there is no Save.

## The game picture

The game fills the output at the largest scale that fits, centred, keeping its aspect ratio. The bars that remain are black by default.

One global setting group, Settings > Display > "Game picture" ([content.md](content.md#display)), in plain words: "Picture" (Sharp, Soft, Original screen), "Fill the screen" (stretches to the full output; off by default) and, while the picture does not fill it, "Around the picture" (Black bars, Blurred picture).

"Blurred picture" fills the bars with the game's own frame, blurred and darkened. The game's toplevel covers the whole output, so the bars are part of the game host's own frame: `hearth-emu` draws the fill from the game's frame, and the shell passes the settings when it starts the game and, for an open game, through properties of its D-Bus interface ([ADR 0016](../adr/0016-game-host-draws-around-the-picture.md)). The compositor draws no blur; under quick access it only dims the game.

## Notices

Notices are drawn on the notice layer, top right of the primary output, and never take focus. Anatomy, stacking, durations and sounds are specified in [feedback.md](feedback.md#notice-rules). Notices for game exits, also those found when the shell restarts, and the shell's other game events:

A failure notice is shown only for an exit the shell did not request: a game the player closed or cancelled, even one systemd had to kill after `TimeoutStopSec`, ends silently, unless its save could not be written. A shell that restarts does not know what the player had asked of the one before, and tells every end it finds.

| Event | Text | Duration |
|---|---|---|
| Game crashed, or the supervisor lost it | "<title> stopped unexpectedly, and your last save is safe" (a save is durable within 5 s of the game writing it, [ADR 0013](../adr/0013-game-saves.md)) | 6 s |
| The same, while its saves were failing | "<title> stopped unexpectedly, and its latest progress couldn't be saved" | 6 s |
| Crashed while no shell ran, so whether it saved is not known | "<title> stopped unexpectedly" | 6 s |
| Closed by the player, its save not written | "<title> closed without saving its latest progress" | 6 s |
| Display connection lost (status 6) | "<title> was closed when the display restarted, and its save was kept" | 6 s |
| Save failed at the end of the game (status 7) | "<title> was closed because its progress couldn't be saved, perhaps because storage is full" | 6 s |
| Content unreadable | "<title> can't be read and may be damaged" | 6 s |
| Display failure, or the game's picture gone with its unit still running 5 s later, or home in front unasked: the shell closed it | "<title> couldn't display its picture" | 6 s |
| Start failed | "<title> couldn't start" | 6 s |
| Pause or resume failed: the game stopped answering and the shell closed it | "<title> stopped responding and was closed" | 6 s |
| Close failed: the game is still open | "<title> couldn't be closed" | 6 s |
| The disc chosen cannot be read, or the game does not take it | "The disc couldn't be changed" | 6 s |

Volume, battery and controller notices are in [feedback.md](feedback.md).

## Power key

A short press of the power key puts the console to sleep, or opens the power menu where sleep is unavailable and during first boot and the installer, or, while a write is in progress, only shows a notice. Held for 3 s, it opens the power menu everywhere, over a game too. It is a system event, with the same rule on every screen ([navigation.md](navigation.md#system-events)); specified in [lifecycle.md](lifecycle.md#sleep-and-wake).

## States and transitions

This table is the target of the state machine in `hearth-shell`, which implements it in part: the shell's tests list the nodes of the [navigation graph](navigation.md#navigation-graph) it has (`IMPLEMENTED`) and what those still lack (`GAPS`), and hold them to the graph (`crates/hearth-shell/src/state/conformance.rs`). "Notice" means the notice above is shown on arrival.

| From | Event | To | Effects |
|---|---|---|---|
| Home Recent | A on a game, nothing suspended, one profile | Launching | start game |
| Home Recent | A on a game that is not suspended, two profiles or more | Who's playing, the current profile focused, or the one chosen while a change of profile waits | |
| Home Recent | A on the suspended game | Playing | `show_game`; on `foreground`: thaw, `Resume()` |
| Home Recent | A on another game, one suspended, one profile | Confirm (switch) | |
| Home Recent | A on the profile button | Profiles, the current profile focused | |
| Home Recent | A on the Library tile (past 12 games) | Home Library | |
| Home Recent | A on Add | Add ([content.md](content.md#add)) | |
| Add | A on USB drive | the Import state the drives lead to ([content.md](content.md#import)) | |
| Add | A on Transfers | Transfers | |
| Transfers | A on a transfer | Import: Copy | |
| Transfers | the last transfer ends | Add | |
| Home Recent | A on Settings | Settings | |
| Home Library | A on a game | as Home Recent | |
| Home Library | B | Home Recent, the Library tile that opened it focused | |
| Home Library, and layers over it | a removal leaves 12 games or fewer | Home Recent, stable focus | |
| Home (any) | ≡ on a game | Page of the game | |
| Page of a game | B | the screen it opened from | |
| Page of a game | Close | Confirm (close) | |
| Page of a game | Resume | as A on the suspended game: Playing, without asking who plays | |
| Page of a game | Play | as A on the game's tile, the page closed when the launch starts | |
| Who's playing | A on a profile, nothing suspended | Launching | make the profile current, start game |
| Who's playing | A on a profile, another game suspended | Confirm (switch) | |
| Who's playing | B | the screen or panel it opened from | |
| Who's playing, about a game that is closing | the stop fails | the screen or panel it opened from | the game is suspended again; notice |
| Profiles | A on the current profile | Home Recent, the stack cleared, its first slot focused | drop a change of profile that waits; an open game stays suspended |
| Profiles | A on another profile, no game open | Profiles, until the change of profile takes effect | make the profile current, once a closing game has ended |
| Profiles | A on another profile, a game open | Confirm (switch profile) | |
| Confirm (switch profile) | Close and switch | Profiles, the profile focused, its spinner after 1 s | stop suspended game; once it has ended, make the profile current |
| Profiles, and pages, dialogs and quick access over it | the change of profile takes effect | Home Recent, the stack cleared, its first slot focused; an open quick access stays over it | swallow an A within 500 ms |
| Any other place but a launch | the change of profile takes effect | the same place; Home takes its fresh focus, except under Who's playing, the page of a game and what opens from it, where focus stays on the game; the page shows the new profile's play time and last play | swallow an A within 500 ms when it changes what A does |
| Confirm (switch profile) | Cancel or B | Profiles, the profile focused | |
| Profiles | Y on a profile | Profile page | |
| Profiles | A on "Add a profile", then on a picture | Text entry on the new profile's name | create the profile |
| Text entry on a profile's name | Done, or B | Profiles after adding, its page otherwise; the same element focused | Done stores the name |
| Delete profile | Delete | Profiles, stable focus among the profiles | delete the profile, its saves and its history |
| Profiles | B | Home Recent, the profile button focused | |
| Confirm (switch) | Close and play | Launching | stop suspended game; once it has ended, make the profile chosen in Who's playing current, then start |
| Confirm (close), from the page of the game | Close game | the screen under the page, the closed game's tile focused (stable id) | stop game |
| Confirm (close), from quick access | Close game | Home Recent when the game is in the foreground, otherwise the screen under the menu | `Pause()`, `FreezeUnit` and `show_home` if the game is in the foreground; on `foreground`: unmap menu, stop game |
| Confirm, from home | Cancel or B | the screen or the dialog it opened from | |
| Confirm, from quick access | Cancel or B | Quick access | |
| Confirm, from quick access over a game | HOME held or `quick` | Playing | unmap menu |
| Launching, with or without its spinner | HOME | unchanged; the game will stay behind Home | |
| Launching, with or without its spinner | game mapped | Playing, the stack cleared to Home | `show_game` |
| Launching, with or without its spinner, after HOME | game mapped | Home Recent, the stack cleared; the game suspended and focused | `Pause()`, `FreezeUnit` |
| Launching | 1 s elapsed | Launching (spinner on the cover) | |
| Launching (spinner) | B | the screen that launched it, tile focused | stop game |
| Launching, with or without its spinner | HOME held or `quick` | Quick access over that screen | map menu; the launch continues |
| Launching, quick access open | game mapped | Quick access over Playing, with the game's entries; focus unchanged. After a HOME during the launch: over Home Recent, the game suspended | `show_game`; after a HOME, `Pause()`, `FreezeUnit` |
| Launching, with or without its spinner | game exited or failed to start | the screen that launched it, tile focused | notice |
| Playing | HOME | Home Recent, the game suspended and focused | `Pause()`, `FreezeUnit` (after 2 s at most); `show_home` |
| Playing | HOME held or `quick` | Quick access, Volume focused; the game goes on | map menu |
| Playing | game exited without a request | Home Recent, the stack cleared, no game suspended | swallow an A within 500 ms; notice when it is a failure |
| Playing | pause or resume failed, picture gone while the unit runs, supervisor lost the game, or home in front unasked | as above | `show_home` unless home is in front; stop the game, after 5 s when its picture is gone; swallow an A within 500 ms; notice ([End of a game](navigation.md#end-of-a-game)) |
| Quick access, over a game, and dialogs over it | the game ends in one of the ways above | Quick access over Home Recent, without the game's entries; the list of its discs and the close and controller lost dialogs closed | as above |
| Any place with a game suspended behind it | that game exits by itself, or fails | the same place, stable focus; the close, switch and switch profile dialogs closed without acting ([End of a game](navigation.md#end-of-a-game)) | stop game when it failed; notice when it is a failure |
| Any other place, after Close or "Close and switch" on a suspended game | the stop failed | the same place; the game suspended again and first; a change of profile that waited is dropped | `Pause()`, `FreezeUnit`; notice |
| Launching, while it waits for a closing game ("Close and play", or Play after Close) | the stop of the suspended game failed | the screen that launched it, tile focused, the current profile unchanged | notice; nothing starts |
| Quick access, over a game | B, HOME held, `quick` | Playing | unmap menu after the slide |
| Quick access | HOME | Home Recent, the stack cleared; an open game suspended and focused | with a game in the foreground: `Pause()`, `FreezeUnit`, `show_home`; on `foreground`: unmap menu |
| Quick access | Keyboard | [Keyboard over a program](keyboard.md#over-a-program), over Playing | unmap menu after the slide, map keyboard |
| Keyboard over a program | B | Playing | unmap keyboard after the slide |
| Quick access | Change disc | The list of the game's discs, over the menu | |
| List of discs | A on another disc, or on the one in the drive after a change that failed | Playing | unmap menu, put the disc in the drive |
| List of discs | A on the disc in the drive, or B | Quick access | |
| List of discs | HOME held or `quick` | Playing | unmap menu |
| Quick access | Close game | Confirm (close), over the menu | |
| Quick access | Sleep | Asleep, after logind answers; the menu stays until then ([Sleep and wake](lifecycle.md#sleep-and-wake)) | request sleep |
| Quick access | Power | Power menu, a T6 Dialog (Sleep, Restart, Power off), over the menu, which stays on Power drawn unfocused | |
| Quick access, over another screen | B, HOME held, `quick` | the screen it opened from | unmap menu |
| Home Recent | HOME | the first slot of the recent row focused, with boundary feedback when it is already | |
| Library, Settings, and panels and dialogs over any screen | HOME | Home Recent, the stack cleared, nothing chosen | |
| Home, Library, Settings, First boot, and panels and dialogs over them | HOME held or `quick` | Quick access over the screen | map menu |
| Any screen or layer, Playing included | power key, short press or held | as [System events](navigation.md#system-events) states | |
| Any screen or layer, Playing and Launching included | logind `PrepareForSleep(true)` | as [System events](navigation.md#system-events) | pause the game or stop the launch; release the delay inhibitor ([lifecycle.md](lifecycle.md#sleep-and-wake)) |
| Settings | B from a row | Home Recent, Settings button focused | |
| First boot | HOME held or `quick` | Quick access, without Sleep | |
| Any screen, or Playing | no gamepad and no keyboard remain (never within 5 s of the first screen or of waking) | No-controller state, over the screen | over a game: `Pause()`, `FreezeUnit` |
| Controller lost | no gamepad and no keyboard remain | No-controller state, replacing the dialog | |
| No-controller state | a gamepad or keyboard connects | the place as it was, focus as it was | unmap the state; over a game: thaw, `Resume()` |

[Quick access](#quick-access) in the table is the state `QuickAccess`; "HOME" is a press released before 500 ms. The menu opens above a panel or a dialog, and closing it returns to them, except over a dialog that can open over the menu itself ([Exceptions to quick access](navigation.md#exceptions-to-quick-access)).

After a shell restart the state is rebuilt from what the compositor resends on bind (`game_mapped`, `foreground`), the unit's `FreezerState` and the engine's `org.hearth.Game1` `State` ([engine units](../../protocols/engine-manifest.md#after-a-shell-restart)):

| Game mapped | Foreground | Unit and engine | Recovered state | Effects |
|---|---|---|---|---|
| no | home | running | Launching, timers restarted | |
| yes | game | running, `State` running | Playing | |
| yes | game | frozen, or `State` paused | Playing | thaw, `Resume()` |
| yes | home | frozen, or `State` paused | Home Recent, game suspended and focused | `FreezeUnit` if not frozen |
| yes | home | running | Home Recent, game suspended and focused | `Pause()`, `FreezeUnit` |
