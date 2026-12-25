# Content and settings

Game options, sort and filter, game details, updates and add-ons, profiles, import, removal, settings and their pages. Home, library, launch and quick access are in [experience.md](experience.md). Each screen names its [template](templates.md); strings are the English source text; `<title>` is a game title, `<n>` a number. Units are decimal (1 GB = 10^9 bytes) with one decimal under 100 unless it is zero ("1.4 GB", "2 GB", "384 KB"). Durations are written in hours and minutes with a space around the unit, the minutes after an hour in two digits: "12 h 40 min", "1 h 02 min", and "47 min" under an hour. This is the only duration format in the interface. In a string, ">" between names of a settings path ("Settings > Display") is written "›" between no-break spaces. Dates are relative up to a week ("Today", "Yesterday", "Monday"), then "3 November", with the year only when it is not the current one. Where a date stands on its own, as on the [companion](multi-screen.md#secondary-output-home-in-the-foreground), it is written in full with the weekday: "Monday 21 December".

Play time, last played, "Never played", the favourite and the save of a game are the current profile's wherever they show; games, the date each was added, import and settings are the console's ([ADR 0029](../adr/0029-player-profiles.md)).

Shared rules:

- **Settings pages.** A row ending with `caret-right` opens a page that replaces the content column; the navigation column stays, its section marked as selected, and the page starts with its name in heading type at `contentTop`, its rows from `contentTop` + `headingLine` + `space4`. B returns to the row that opened it. HOME goes home and its hold opens quick access from every screen in this document ([navigation.md](navigation.md#ways-back-and-exceptions)), the controller test included (HOME is not tested; see [Controller test](#controller-test)).
- **Read-only rows** (a label and a value) are not focusable. A column whose rows are all read-only keeps focus in the navigation column; right and A do nothing there, as for [A on a section without a focusable row](navigation.md#within-a-screen).
- **Unavailable rows** are hidden or greyed by the rule of [Unavailable elements](navigation.md#within-a-screen).
- **Lists** longer than the column scroll as in [navigation.md](navigation.md#within-a-screen); no scrollbar in T3 and T4, except the import list, which shows the [ScrollIndicator](design-system.md#components). A list that scrolls under the hint bar (the import list) has a `hintFade` fade above it; one that scrolls under a panel's hints (sort and filter) has a `panelFade` fade above them. A panel scrolls by whole rows ([Panel](design-system.md#components)).

## Game options

T5 Panel from the left (`overlayPanelWidth`), opened with ≡ on a game tile in the recent row or the library grid; not on the Library tile. The screen under it stays visible; its hint bar is hidden and the panel's hints show inside the panel, bottom left.

Header: art (`panelArt`), title in heading type, then two caption lines (`captionLine` high, `textSecondary`), play time first: "Played <duration>" and "Last played: <date>" ("Played 31 h 05 min", "Last played: 28 November"), or the single line "Never played". No platform.

Entries are navigation entries with icons from the [icon table](design-system.md#icons), top to bottom:

| Game state | Entries | Milestone |
|---|---|---|
| Suspended (paused) | Resume `play` · Favourite `star` · Game details `info` with `caret-right` · Buttons `game-controller` with `caret-right` · Close game `x`, after a `space4` gap | One game (Resume, Close game); Library and import (others) |
| Not running, nothing suspended | Play `play` · Favourite `star` · Game details `info` with `caret-right` · Buttons `game-controller` with `caret-right` · Remove game `trash`, after a `space4` gap | One game (Play); Library and import (others) |
| Not running, another game suspended | Play `play` · Favourite `star` · Game details `info` with `caret-right` · Buttons `game-controller` with `caret-right` · Remove game `trash`, after a `space4` gap | as above |

- **Resume** and **Play** do what A does on the tile ([experience.md](experience.md#journeys)). With two profiles or more, Play first asks ["Who's playing?"](experience.md#whos-playing), in a dialog beside the panel, and B there returns to the panel with Play focused; Resume never asks. While another game is suspended, Play then opens the switch dialog, which stands there too.
- **Favourite**: a toggle row; A switches it (hint "Add to favourites" or "Remove from favourites"), the panel stays open, the Favourites tab appears or disappears behind it. The row is [hidden](navigation.md#within-a-screen) while the console holds 12 games or fewer, since the Favourites tab cannot show then. Stored in the library database, for the current profile. Milestone: Library and import.
- **Game details** and **Buttons**, the rows with `caret-right`, open [Game details](#game-details) and [Buttons of a game](#buttons-of-a-game); B there returns to this panel with the row focused. Buttons is [hidden](navigation.md#within-a-screen) for a game whose engine places no buttons.
- **Close game** opens the close dialog of [experience.md](experience.md#close-a-game) over the panel; Cancel returns to the panel.
- **Remove game** opens [Remove a game](#remove-a-game) over the panel. It is [hidden](navigation.md#within-a-screen) while the game is suspended or closing: a running game is closed first.

### Games beyond the console

A console can lack what every game of a system needs, such as a feature of its graphics chip ([ADR 0048](../adr/0048-what-a-machine-can-run.md)). Such a game stays on the console and in every list, with its saves, for a drive or another console may have brought it. Its panel shows the caption "Can't run on this console" in place of the play time, and no Play. A on its tile shows the notice "This console can't run this game" ([feedback.md](feedback.md)). Nothing names the feature, and nothing is said while the console does not know.

### Focus and hints

Focus starts on the first entry every time (Resume, Play, or Game details without either). Resume clears the stack to Home ([Clearing](navigation.md#navigation-stack)); Play closes the panel first: a launch shows its spinner on the tile underneath. Hints: B Back, A Choose. Back: B closes the panel and returns focus to the tile; ≡ closes it too, as the button that opened it. HOME closes it and goes to home's recent row; held, quick access over the panel ([navigation.md](navigation.md#ways-back-and-exceptions)).

## Sort and filter

T5 Panel from the left, opened with Y in the library (screen action "Sort and filter"). Milestone: Library and import. Each section header repeats the chosen value of its rows ("Sort by · Last played"); a `panelFade` fade shows under the panel header while the list scrolls and another above the panel's hints. Every choice is a single choice, drawn as everywhere ([Row](design-system.md#components)): the chosen row shows `check` on the right. The one exception is "Never played", a toggle row. No rule lines: a SectionHeader or a `space4` gap separates groups. The panel opens unscrolled, with focus on its first row ("Last played") every time it opens. Y closes it, as the button that opened it.

| Section | Rows | Control | Default |
|---|---|---|---|
| Sort by | Last played · Name · Play time | One choice; A chooses | Last played |
| Filter | Never played | Toggle row; A switches (hint "Turn on" or "Turn off") | Off |
| Original platform | All · then one row per platform that has at least one game, in alphabetical order | One choice | All |
| — | Reset (last, after the sections) | A restores the defaults; shown only when a value differs from its default | — |

- The original platform section exists only when the library holds games of two platforms or more. It is the last section and the only place outside game details where platform names appear ([experience.md](experience.md#principles)). Names are the plain product names of the system table, translated where the product had a regional name (unverified: list of names and the regional rule, such as "Mega Drive" or "Genesis", needs a decision).
- Changes apply at once; the grid updates behind the panel without moving the focused game if it is still shown, otherwise focus goes to the first tile.
- The count "<n> games shown" is a caption line at the end of the list, after the last section and Reset.
- The status bar count reads "<n> of <total> games" while a filter is active, "<total> games" otherwise.
- The sort persists across restarts (shell settings). Filters reset when the player leaves the library.
- Jump (L2, R2): by letter or by page, as in the [button grammar](navigation.md#button-grammar).
- **No result**: the grid area shows "No games match these filters." in body type, left-aligned at the grid's first column. Nothing is focusable: the hint bar shows B only, and Y, drawn in the library header, reopens sort and filter.

Hints: B Back, A Choose. Back: B closes the panel. HOME closes it and goes home; held, quick access over the panel.

## Game details

T3 List without a navigation column. Status bar title: "Game details". Opened from game options. Milestone: Library and import.

Two columns. The left column runs from `marginX` to the horizontal centre and holds, top to bottom, a header block (the title in title type, on the lines that the rest leaves above `contentBottom`, one to three, laid out in its own direction, the text starting at the same x as the row text, `marginX` + `rowPadding`; under it, in `textSecondary`, "Runs slower than it should on this console" for a game that the console did not keep up with the last times it was played, [ADR 0048](../adr/0048-what-a-machine-can-run.md)), the information rows (read-only, not focusable, `space2` over and under their text), then the manage rows. Each row is as high as its text asks ([Room for text](design-system.md#room-for-text)). On the right, the game's art is shown large in its own aspect ratio, radius `radiusLarge`, against the right margin, its top at `contentTop`, as large as fits from x = W / 2 + `space5` to W − `marginX` and down to `contentBottom`; a game without art gets the plain tile of [GameTile](design-system.md#components) at the same size. There is no Play row: Play is in [game options](#game-options).

**Information** rows:

| Row | Value | Absent when |
|---|---|---|
| Version | The version, as the game gives it ([Updates and add-ons of a game](#updates-and-add-ons-of-a-game)) | not known, which it is only for Windows games |
| Original platform | The platform name, as in the filter | the version shows |
| Play time | "31 h 05 min" | "Never played" instead |
| Last played | relative date and time | never played |
| Added | date | never |
| Size | size of the game on the console | never |
| Save | "Written <date> · <size>" | "No save yet" |

"Save" is the game's own save, kept by profile and game id; save states do not exist before beta.

**Manage rows** (navigation entries with icons; focus starts on the first): Updates `plus` with `caret-right`, which opens [Updates and add-ons of a game](#updates-and-add-ons-of-a-game) (absent when nothing was added and there is no previous version) · Remove game `trash` ([hidden](navigation.md#within-a-screen) while the game is suspended or [closing](navigation.md#end-of-a-game)). With no manage row the page has nothing focusable and B returns to game options. Favourite is set only in [game options](#game-options). Remove opens [Remove a game](#remove-a-game); after removal, the dialog, this page and the game options panel close together, focus following [stable focus](navigation.md#navigation-stack) on the grid or row.

Hints: B Back; A Choose on a manage row. Back: B returns to game options with the row focused.

## Updates and add-ons of a game

T3 List without a navigation column, status bar title "Updates and add-ons", opened from [Game details](#game-details) and laid out as it is: on the left the title, on one line, the rows, then the list; on the right, the art. Milestone: Developer mode and polish. An update or an add-on goes into its game, which keeps its tile, its saves and its play time ([ADR 0055](../adr/0055-updates-and-add-ons-of-imported-games.md)); [Import](#which-game-it-is-for) adds it.

- **Rows**, without icons, under "Previous version", focus on the first: "Go back to it", its value that version, when known, and "Delete it", its value the size this frees. All three are [hidden](navigation.md#within-a-screen) without a previous version, and while the game is open, [closing](navigation.md#end-of-a-game) or changing. The page then has nothing focusable.
- **List**, under "Added to the game": one line for each update or add-on, the oldest first, with its name, and its version and the day it was added as value. No line is focusable. Past the rows, up and down scroll it by line, with a [ScrollIndicator](design-system.md#components).
- **Go back** asks first, in a T6 dialog: the art, "Go back to the previous version?", subtitle the title and the version, body "What was added last is taken out of the game. Your save is kept, but if you played since then, it may only open once it is added again." With two profiles or more, the second sentence is "Every player's save is kept, but one made since then may only open once it is added again." Buttons Cancel (focused), Go back. The dialog and the page close, and the details show. What was taken out can be imported again. No notice on success; on failure: notice "<title> couldn't go back to its previous version", 6 s.
- **Delete** asks first too: the art, "Delete the previous version?", subtitle the title, body "The game stays as it is, but you can't go back any more. This frees <size>." Buttons Cancel (focused), Delete. The dialog closes, and the page with it when it has nothing left to show. On failure: notice "The previous version of <title> couldn't be deleted", 6 s.
- **While a game changes**, it cannot be opened, as while a program is installed over the one it replaces.
- Hints: B Back, A Choose on a row.

## Profiles

T2 Grid of one row, status bar title "Profiles". Opened by [Home's profile button](experience.md#home). Milestone: Profiles, keyboard and touch. A profile holds one player's saves, favourites, play time and last played ([ADR 0029](../adr/0029-player-profiles.md)); it has no password.

- **Row**: one [ProfileTile](design-system.md#components) per profile, oldest first, an order that never changes, the current one marked; then the tile "Add a profile", [hidden](navigation.md#within-a-screen) at eight profiles or more. A fresh entry focuses the current profile. Left and right move, stopping at the ends.
- **A on a profile** makes it the current one and clears the stack to Home, its first slot focused: Home, the library and the games' pages then show that player's history. On the current profile, A only returns to Home, the same way, with an open game left suspended and first.
- **A change of profile takes effect once no game's unit is left**, never before, so an open or [closing](navigation.md#end-of-a-game) game always belongs to the current profile. Until then Profiles stays, and the chosen tile shows the [Spinner](design-system.md#components) after 1 s, as a [launch](experience.md#start-a-game) does. The player can go on meanwhile: a change that takes effect once Profiles is off the stack leaves the place on screen, and Home takes its fresh focus, except under what is about one of its games ([game options](#game-options) and what opens from them, ["Who's playing?"](experience.md#whos-playing)), where the focus stays on that game. A later choice of profile replaces one that waits; choosing the current profile only drops it.
- **With a game open**, A on another profile first opens a T6 dialog: the game's art, "Close <title>?", "To switch to <name>" with that profile's avatar, "Progress since the game's last save will be lost." (another text while a save has failed, [feedback.md](feedback.md#storage)), buttons Cancel (focused) and "Close and switch". "Close and switch" stops the game as [Close](experience.md#close-a-game) does and returns to Profiles, where the change waits for the game to end. When the stop fails, the change is dropped: the current profile and the place stay, the game suspended again, with the notice "<title> couldn't be closed" ([End of a game](navigation.md#end-of-a-game)).
- **Y**, the screen's one action, "Edit", opens the focused profile's [page](#profile-page). It does nothing on "Add a profile", and shows no hint there.
- **A on "Add a profile"** opens the [pictures](#pictures).
- An import continues across a change of profile: the games it copies are everyone's.

Hints: B Back, Y Edit, A Choose on a profile; B Back, A Open on "Add a profile". Back: B returns to Home with the profile button focused.

A change that the library cannot store leaves everything as it was, with a failure notice, 6 s: "The profile couldn't be added", "The profile couldn't be changed" or "The profile couldn't be deleted".

### Profile page

T3 List without a navigation column, status bar title "Profile", laid out as [Game details](#game-details): on the left, the profile's name in title type, one line, then the rows; on the right, from x = W / 2 + `space5`, its avatar, `profileAvatar` wide, its top at `contentTop`. Rows are navigation entries with icons; focus starts on the first.

- **Name** `pencil-simple`, the name as its value, `caret-right`: opens [text entry](keyboard.md#text-entry) with the title "Name", the name shown as its starting text, one character at least and 16 at most. The text becomes the name; B, or the name as it was, changes nothing. A name the player wrote is never translated; a [default one](#pictures) follows the interface language. Two profiles may share a name.
- **Picture** `user`, `caret-right`: opens the [pictures](#pictures).
- **Delete profile** `trash`: opens [Delete a profile](#delete-a-profile). [Hidden](navigation.md#within-a-screen) for the last profile, and for the current one while a game is starting, open or [closing](navigation.md#end-of-a-game).

Hints: B Back, A Choose. Back: B returns to Profiles with the profile focused.

### Pictures

T2 Grid, status bar title "Choose a picture": the avatars of [assets.md](assets.md#avatars) as [Avatar](design-system.md#components) discs without a caption (the name of the tab and the place in it are the accessible name).

- **Tabs** (L1, R1): one per collection, "Cubes", "People", "Cuddly", "Birds and cats", "Round animals", "Emoji", "Prints", always all shown. They stop at the ends. A change of tab focuses its first picture.
- **Grid**: columns and sizes follow the library's formula with `avatarTile` and `avatarGap`: at Standard, 9 columns on 16:10 and 10 on 16:9. The largest collections, 40 pictures, fit in view on 16:9 and scroll on 16:10 and at the larger interface sizes, by whole rows: the focused picture is always in full view, with a row of context on each side where there is one.
- **Loading**: a picture is read in the background, at the size it shows, and the tabs next to the one that shows are read ahead. Until a picture is read, its disc is plain.

Hints: B Back, A Choose.

- **From a profile's page**: the tab of the current picture opens, focus on that picture, which has the mark; the first picture of the first tab when the profile has none that this version knows. A applies the picture and returns to the page with Picture focused. B changes nothing.
- **From "Add a profile"**: focus starts on the first picture of the first tab and none has the mark, so a new profile always has the picture that its player chose. A creates the profile: the picture takes the mark, and once the library has stored the profile, text entry opens on its name, over Profiles with the new profile focused. Done names it; B, or the name as it was, keeps the default one, so no step requires typing. The current profile stays. Its default name is "Profile <n>", n being the lowest number from 1 that no profile's default name uses: the library keeps the number, and the shell writes the name in the interface language, so it follows a change of language ([ADR 0029](../adr/0029-player-profiles.md)). When the library cannot store the profile, the pictures stay, to try again. A player who left the pictures before the profile was stored gets no text entry. B adds nothing and returns to "Add a profile".

### Delete a profile

T6 Dialog over the profile's page: its avatar, "Delete <name>?", "Its saves and play history will be deleted. This can't be undone.", buttons Cancel (focused) and Delete, since nothing brings them back, unlike [Remove game](#remove-a-game). Delete closes the dialog and the page: Profiles shows, with focus on the next profile, otherwise the previous one, never on "Add a profile". When the profile was the current one, the oldest one left becomes the current one and takes the mark ([ADR 0029](../adr/0029-player-profiles.md)). Games stay on the console. No notice on success. B or Cancel returns to the page with "Delete profile" focused.

## Buttons of a game

T9 Controller. Status bar title: "Buttons". Opened from game options. Milestone: Library and import. What the buttons of the player's controller do in one game ([ADR 0034](../adr/0034-button-layouts-of-games.md)).

The page starts from the controller in the player's hands, as the Switch, the PlayStation 5 and the Xbox do: the player presses a button they can see, and chooses what it does. The controller last used is [drawn](assets.md) in the middle, Xbox's for an unknown one, without the signs on its face buttons.

| Element | Text | Control | Description |
|---|---|---|---|
| Button layout, above the controller | Same as Settings (default) · Original layout · Matching labels · Custom, once the player has made one | Left and right | One line for the layout shown: "The choice of Buttons in games, in Settings." · "Each button is where the game's own controller had it." · "A is on the button marked A, when your controller has one." · "The buttons you chose for this game." |
| One callout for each button of the controller, on its side of the drawing and joined to it by a line. Left: select, L2, L1, L3. Right: start, R2, R1, the face buttons from the top one round to the bottom one, R3 | The [glyph](interaction.md#button-glyphs) of the button and what it does in the game, by the mark on the game's own controller: "A", "Start", "Cross"; "–" in `textTertiary` when it does nothing | A opens the list below | The glyph, then "on your controller is A in this game." or "on your controller does nothing in this game." |

The D-pad has a callout too, "Directions", which never takes focus: the directions of the game stay on the D-pad and the left stick. The four face buttons share one line and the ring around them. The focused button is lit on the drawing, and its line is white.

Up and down move along a side, left and right cross to the callout of the same rank on the other, or its last one; the directions do not count. Up from the first callout goes to the layout, and down from there to the first at the left.

**The list**, a T6 dialog as wide as `choiceWidth`: the glyph of the button, then "acts in this game as", and the buttons of the game's own console, each with the glyph of the one that does it now. It opens on what the button does now, marked "Current", or on the first. The focused row says what choosing it does: "Trades with", as the two buttons trade places so that every button of the console stays within reach, or "Taken from" when the button did nothing. A chooses, B changes nothing. The layout becomes Custom, made from the places on screen, in place of the Custom layout made before, if any.

The layout applies at once, to the paused game too, and is kept by game id in the settings file of the console. Custom is kept while another layout is chosen, and holds one place for each button, the same on every controller, while the others follow the marks of each. When the buttons an engine gives a console change, a Custom layout made before no longer fits and the game goes back to Same as Settings.

Hints: Y Reset, unless the layout is Same as Settings, which it goes back to; B Back; Adjust on the layout, A Choose on a button. Back: B returns to game options with the row focused.

## Add

T4 Stage. Milestone: Developer mode and polish. Every place a game can come from, in one list ([ADR 0051](../adr/0051-one-place-to-add-games-and-apps.md)). A row shows once something is behind it, so the page grows with the milestones.

Entry point: Home > Add (system row). Title "Add", body "Choose where your games come from." Focus is on "USB drive" when a drive holds new games and none is being copied from, otherwise on the first row, then on the row that opened the page above it.

| Row | Shown | Value | Opens |
|---|---|---|---|
| Transfers, icon `download-simple` `caret-right` | While the list holds a transfer | The share of all the transfers that is done ("42 %") | [Transfers](#transfers) |
| USB drive, icon `usb` `caret-right` | Always | "<n> new games" once the drives are read, those that cannot be read aside, "<n> to install" when they hold no new game but [recipes](#recipes-on-a-drive) of programs that the console lacks, otherwise "No new games"; nothing without a readable drive, nor while a copy runs | [Import](#import), in the state the drives lead to |

Hints: B Back, A Choose. When the copy ends while the page shows, the row Transfers goes, and the focus on it moves to USB drive.

## Transfers

T4 Stage. Milestone: Developer mode and polish. What is being brought to the console. An import of several games is one transfer.

Title "Transfers", body "Keep the USB drive connected until the end. You can go back home and play while games are copied." Control group: one row per transfer. Its cover at the start (`rowArt`, as in Import's Choose), its title ("<n> games" when it brings several) with its size at the right; under them, in caption type, a line "USB drive “<label>”" ("USB drive" without a label; the label elided when it does not fit), then a line "<percent> %", and "About <duration>" at the right under the rule of Import's Copy. A on it opens Import's Copy, where it is stopped.

Hints: B Back, A Choose. When the last transfer ends, the list closes and Add shows; its end is told as that of any copy ([Drive events](#drive-events-notice-layer)). Under an import opened from the list, only the list goes: the import stays to show its end, and leads back to Add.

### A download

A transfer that comes over a network, from a recipe, or that [needs its questions answered](#a-game-that-asks-questions) has a row of the same shape. The title and the size stay; the second line names its origin, and the third tells its state, on as many lines as it takes:

| State | Third line | Entries of its options |
|---|---|---|
| For its turn | "Waiting" | Remove |
| For its origin | "Waiting for the network"; for a drive, "Needs the drive it was asked from" in `warning` | Remove |
| Copying | "<percent> %", and "About <duration>" at the right | Pause (for a network it can go on from), Remove |
| Paused | "Paused · <percent> %" | Resume, Remove |
| Installing | "Installing" | Remove |
| Needs the player, in `warning` | "Needs other files", or "Needs the drive it was asked from" | Continue, Remove |
| Failed, in `warning` | "Damaged file", "Not enough space", "Needs a newer Hearth", "The drive can't be read" or "Couldn't be prepared" | Try again, Remove |

- **Options.** A on the row opens a T5 Panel from the left, under the cover, the title, the origin and the size, with these entries: Pause `pause`, Resume and Continue `play`, Try again `arrow-clockwise`, Remove `trash`. Focus is on the first one. An action closes the panel; an entry that no longer applies leaves it, by stable focus. The panel closes when its transfer ends.
- **Continue** on a transfer that needs other files opens [the page of its recipe](#the-page-of-a-recipe) when a connected drive has it. A transfer that needs its drive, or waits for it, goes on by itself once the drive is back, or another with the same recipe file.
- **Remove** takes the transfer off the list at once while nothing was received. Otherwise it asks first, in a T6 dialog: "Stop adding <title>?", "What was downloaded is deleted.", buttons Cancel (focused), Remove.
- **Body.** The sentence about the USB drive shows only while a transfer copies from one. Otherwise the body is "You can go back home and play while games are added."
- **Room.** What does not fit, with what the others and a running import have still to write, is refused where it is asked, with the text of [Import](#import)'s Choose.
- **Notices**, Info with the `download-simple` icon, 6 s, none while the list is on screen: "<title> was added". The two that need the player are Warnings: "<title> needs you to continue" and "<title> couldn't be added". A start, a pause or a wait for the network gives none.
- **Power.** Only a copy from a drive is a [write in progress](navigation.md#system-events). A download is interrupted by a sleep, a restart or a power off, and goes on afterwards.

### A game that asks questions

A game whose installer cannot do without the player leaves its import and joins the list ([ADR 0056](../adr/0056-a-pointer-moved-by-the-controller.md)). Its row and its options are those of a download, its origin the drive it came from, with these states:

| State | Third line | Entries of its options |
|---|---|---|
| It waits for an answer, in `warning` | "This game asks questions before it installs" | Answer, Remove |
| It failed without a window, in `warning` | "Couldn't be installed" | Open, Remove |
| Either, without its drive, in `warning` | "Needs the drive it was asked from" | Remove |
| It starts, before its first window | "Opening" | None: A does nothing |
| It is open, behind home | "Paused" | Resume |
| It goes on without a window, or it has ended and its game is being kept | "Installing" | None: A does nothing |

- **Answer and Open** ask first, in a T6 dialog over the options: "Install <title>?", "It starts again from the beginning. Keep the USB drive connected. The left stick moves a pointer, and the menu, when you hold HOME, has a keyboard.", then a line for each button that acts on the pointer, after its glyph: the confirm button "Click, or drag while held", the left face button "Right click". With a game or an app open, it adds "<title> closes first." and what closing it loses; with another installation open, "The installation of <title> stops first." Buttons Cancel (focused), Install.
- **Opening.** The list stays, with the state "Opening". The window comes to the front once it shows, unless the player has left the list: it is then paused behind home, with the notice "<title> needs you to continue".
- **While it is open** it is in front as a game is. HOME goes home and pauses it, and "Resume" goes back to it. [Quick access](experience.md#quick-access) names it, has the keyboard, and "Stop installing" in place of "Close game", from the state "Opening" on, which asks: "Stop installing <title>?", "The game won't be installed. Its questions can be answered again later." The same dialog, with its own button, opens before another game starts in its place.
- **Between two windows,** a second after the last one closed, home shows, and the next window comes to the front by itself, unless the player pressed a button meanwhile: it is then paused behind home, with the same notice as above.
- **At its end** the game joins the library, [where new games go](#games-drives) when it was opened, with the notice "<title> was added". Closed, by the player or by itself, its entry goes back to what it was; when it ended well without a game to keep, it becomes "Couldn't be installed". Without the USB drive it closes at once, with the notice "USB drive removed"; without the drive for games where it goes, with "<title> was closed because its drive was removed".
- **Power.** It is not a write in progress: a sleep pauses it, a restart or a power off closes it.

## Import

T4 Stage for the steps, notice for drive events. Milestone: Library and import. The drive is mounted read-only by udisks2; Hearth never writes to it. Three steps (Choose, Copy, Done) carry the step indicator.

Entry points: Home > Add > USB drive, a transfer from a drive in [Transfers](#transfers), Settings > Games > Import games, and first boot's "Import <n> games". Each opens the state the drives lead to: the copy while one runs; otherwise, with a drive mounted, Reading, which the result of the scan replaces at once when it has ended (Choose when games were found), or Several drives; with no drive, No drive.

### Drive events (notice layer)

| Event | Text | Duration |
|---|---|---|
| Drive inserted, games found | "USB drive connected · <n> games to import" ("· no new games" when all are on the console) | 6 s |
| Drive inserted, no new game but [recipes](#recipes-on-a-drive) of programs that the console lacks | "USB drive connected · <title>", "USB drive connected · <n> to install" for several | 6 s |
| Drive inserted, nothing importable and no update; not shown over an app that [reads the drives](../adr/0041-recipes.md#the-drives-an-app-reads) | "USB drive connected · no games found" | 6 s |
| Drive inserted, update newer than the running version found | "Version <v> is on the USB drive, ready to install from Settings > System" ([update](lifecycle.md#update)) | 6 s |
| Drive inserted, update that its signature does not match | "The update on this USB drive is damaged" (Warning class, `warning` icon) | 6 s |
| The drive of a running copy removed, Import off the stack | "USB drive removed · <n> of <total> games imported" | 6 s |
| Copy finished, Import off the stack | "<n> games imported" (followed by "· <k> not imported" when some failed) | 6 s |

All but the damaged update are Info notices with the `download-simple` icon ([feedback.md](feedback.md#notice-rules)). Outside Import, whatever is on screen, a drive opens nothing: it shows its notice, and the player goes to Home > Add or Settings; the last step of the [first boot](lifecycle.md#first-boot) shows a button in place of the notice of a drive with new games. On Import's No drive, a drive that mounts replaces the state with Reading, or Several drives when more than one is mounted, without a notice. A drive holding games and an update shows two notices. The scan starts when the drive is mounted, so the count is known when the notice shows; unreadable drives are [feedback.md](feedback.md#usb-drives)'s. During a game these follow the notice rules of feedback.md.

### States

The states "No drive", "Unreadable drive" and "Nothing found" are empty states: the `download-simple` icon (`emptyStateIcon`, `textSecondary`) above the title. "Drive removed" and "Storage full" are failures and show the icon of their subject in the same place: `usb` and `hard-drive`.

| State | Title | Body | Control group | Hints |
|---|---|---|---|---|
| No drive | "Import games" | "Copy your games onto a USB drive, then plug it into the console." | Button "How to prepare the drive" | B Back, A Open |
| Reading | "Reading the USB drive" | "Keep the USB drive connected." | Progress bar, "<n> files checked" | B Back |
| Unreadable drive | "This USB drive can't be read" | "Prepare it on a computer as described in the help, then copy your games again." | Button "How to prepare the drive" | B Back, A Open |
| Nothing found | "No games found" | "Hearth looks for games anywhere on the drive." | Button "How to prepare the drive" | B Back, A Open |
| Several drives | "Choose a USB drive" | "Several USB drives are connected." | One row per drive: the `usb` icon, its label (or "USB drive" without one), value its size | B Back, A Choose |
| Choose (step 1) | "<n> new games" (or "No new games") | "On the USB drive “<label>”. Choose the games to import." ("Choose the games to import from the USB drive." without a label) then "Free space after import: <size>", where new games go; what goes into a game counts at the place of that game | Button "Import <k> games · <size>" (focused), then section "On the drive": one row per game, its cover at the start (`rowArt`, cropped square, radius `radiusSmall`; a game without a cover gets the plain tile of [GameTile](design-system.md#components), without the title the row already shows), then the title, size and a toggle right; games already on the console last, toggle off, value "Already on the console". A new game [beyond the console](#games-beyond-the-console) has its toggle off too, value "Can't run on this console", and can still be included. A on a game row includes or excludes it. While the selection does not fit, the body adds, in `warning` with the `warning` icon, "Not enough space: <size> needed, <size> free. Exclude some games, or remove games from the console." (without ", or remove games from the console" when the row below does not show), the button is greyed ([Unavailable elements](navigation.md#within-a-screen): A on it shows the notice "Not enough space for these games") and a row "Manage storage" `caret-right` follows it, unless the console holds no game ([Unavailable elements](navigation.md#within-a-screen)); the button is enabled, and the row goes, once the selection fits. With no game selected the button reads "Import games" and is greyed too, with the reason line "No game is included" and the notice "Include a game to import it" | B Back, A Import <k> games, Choose on Manage storage or a recipe, or Include / Exclude on a game row |
| Copy (step 2) | "Importing games" | "Keep the USB drive connected until the end. You can go back home and play while games are copied." ("Keep both drives connected until the end. …" when the games go to a [drive](#games-drives)) | The game being copied: its cover (`panelArt`, or a plain tile as in Choose), then its title (heading) and "Game <i> of <k>" beside it; progress bar for the whole import, then one line: "<percent> % · <size> of <size>" at the start and, after 5 s of copying, "About <duration>" at the end, from the measured rate (for example "42 % · 540 MB of 1.3 GB", "About 2 min"); button "Stop importing" | B Back, A Stop importing |
| Done (step 3) | "<n> games imported" (or "No games imported") | "They are at the front of home. You can unplug the USB drive." ("It is at the front of home. …" with one, "You can unplug the USB drive." with none; "Keep the USB drive connected for the games that wait for you." when any does) | Button "OK" (focused); row "Waiting for you in Transfers" with "<n> games" when any [asks questions](#a-game-that-asks-questions); row "Already on the console" with "<n> games" when any; section "Not imported": one row per file, its file name left (ellipsis in the middle), the reason right; no row is focusable, and a list longer than the screen scrolls ([Read-only lists](navigation.md#within-a-screen)) | B OK; L2 R2 Page when the list is longer than the screen |
| Drive removed | "The USB drive was removed" | "<n> of <k> games were imported. Plug the drive back in to import the rest." | Button "OK" | B OK |
| Storage full | "Storage is full" ("The drive for games is full" when the games go to [one](#games-drives)) | "<n> of <k> games were imported.", then "Remove games to make room." when the row shows | Row "Manage storage" `caret-right` (focused; [hidden](navigation.md#within-a-screen) when the console holds no game), then button "OK" | B OK, A Choose on the row |

- **Titles** of raw files are cleaned file names (experience.md rule) until the library knows better; a `.hearth` package gives its own title and art. Other games take as cover a PNG or JPEG image with the same name next to them, and otherwise get the plain tile ([ADR 0021](../adr/0021-game-visuals.md)).
- **Already on the console**: before copying, a candidate whose name and size match a game imported earlier is marked "Already on the console" (unverified heuristic, [ADR 0018](../adr/0018-game-library.md)); during the copy the game id (SHA-256) decides. A game found identical after copying is discarded and counted in "Already on the console", not as a failure. Two identical files on one drive are listed once.
- **Copy**: one game at a time, written to a temporary file, verified, then moved into the library; the game appears in the library and on home as soon as it is moved, with its art. A game never appears half-copied.
- **Installers**: the installer of a Windows game is a game like any other in the list, by the name of its file without the words that say it installs, and its size is that of its files. It is run, unattended and without a window, where another game would be copied, with the same progress bar, and the game takes the name its installer gives it ([ADR 0054](../adr/0054-installers-of-windows-games.md)). One that stays blocked, or that fails, joins the list of transfers, where the player [answers its questions](#a-game-that-asks-questions), and the import goes on.
- **Updates and add-ons** of a Windows game on the console go into it: their rows say so, and the player can correct them ([Which game it is for](#which-game-it-is-for)). They are imported after the new games, in the order of their names.
- **Reasons** for "Not imported", the only place where a file name is shown (exception to [review-checklist](review-checklist.md) item 27: the player must find the file on the drive):

| Cause | Reason text |
|---|---|
| Package fails its integrity check, or file truncated | "Damaged file" |
| Package made by a newer Hearth | "Needs a newer Hearth" |
| Not recognised as a game | "Not a recognised game" |
| Nintendo 3DS game its console's keys still protect | "Encrypted game" |
| Installer of a Windows game that leaves no game | "Couldn't be installed" |
| Read error on the drive | "Couldn't be read" |
| Storage filled during the copy | "Not enough space" |
| The console's storage cannot be written | "Couldn't be copied" |
| Update or add-on that does not go with its game | "Doesn't go with <title>", or "Its game isn't on the console" when it was removed meanwhile |
| Update that follows one of the same import that failed | "Goes after one that wasn't added" |
| Update of a game that is open | "Close <title> first" |
| Installer that leaves no game, and whose name says it adds to one | "Choose which game it's for" |

- **Stop importing** never stops at once: it opens a T6 dialog, "Stop importing?", "Games already copied stay on the console.", buttons Cancel (focused), Stop. Stop discards the game being copied, and Done replaces Copy.
- **Drive removed before the copy**: when it is the drive the state reads (Reading, Unreadable drive, Nothing found, Choose), the import closes to the screen it was opened from, with the notice "USB drive removed" ([feedback.md](feedback.md#usb-drives)). On Several drives the state stays and the list updates, focus by stable focus; when one drive remains, Reading replaces the state for that drive.
- **Drive removed mid-copy**: the partial file is deleted; games already moved stay. For a game of several files, the files already copied are kept, and importing it again goes on from them ([ADR 0031](../adr/0031-games-of-several-files.md)). Plugging the drive back in returns to Choose once it is read, where the imported games are now "Already on the console"; a drive without games shows its notice instead. A drive that was connected before the shell started gives no notice.
- **Leaving during the copy**: B returns to the screen Import was opened from; the copy continues at low I/O priority and ends with a notice. Opening Import again shows the copy. A game started meanwhile is not slowed perceptibly (unverified, needs measurement on a hardware twin).
- **Back**: the states replace one another on the stack, so B from every state returns to the screen Import was opened from (Add, Transfers, Settings > Games, or Home after first boot); a copy in progress continues. Once a copy has ended on screen, home shows next with the focus on the first game imported, if any. HOME goes home, and a copy continues there too; held, it opens quick access.
- **Storage full, then Manage storage.** When the player comes back from Manage storage with enough space for the games not imported and the import's drive still mounted (`read-drive-mounted`), Choose replaces Storage full, with those games selected. A drive removed meanwhile shows Drive removed instead.
- **Manage storage** is a row wherever it appears. From Import it opens the "Games on the console" page of [Storage](#storage), the same page as in Settings, shown without the Settings navigation column; B returns to Import; removing the import's drive closes it, and the import follows its own drive-removed rule ([Events of a node](navigation.md#navigation-stack)).
- **Power during the copy.** The copy is a [write in progress](navigation.md#system-events): the power key shows the notice "Wait until the import finishes", the sleep timer does not fire, a closed lid lets the copy end before the console sleeps, and the critical battery dialog offers only "OK", never "Stop importing", while the copy continues. At UPower's action level the console powers off ([feedback.md](feedback.md#critical-battery)) and the copy ends as when the drive is removed mid-copy (above).

### Which game it is for

An update, an add-on or a newer version of a Windows game goes into the game of the console that its name points to ([ADR 0055](../adr/0055-updates-and-add-ons-of-imported-games.md#which-game-it-is-for)). It is a guess, which the player can correct.

- **In Choose**, its row has the cover of that game, unless it brings its own, its name, and "For <title>" in place of its size, on one line, a long title elided.
- **≡** on a game found that may go into one of the console, hint "Choose its game", opens the list of those it may go into. An installer may go into any game that an installer left, a folder into any that came as a folder. T4 Stage without the step indicator: title "Which game is it for?", body "Choose the game that “<name>” updates or adds to.", then a single choice: "A new game" first, then the games by title. Focus starts on the present choice; A chooses and returns to the row.
- **In Copy**, the cover is that of the game it goes into.
- **In Done**, the title counts what went into a game among the games imported. When nothing else was, it is "<n> games updated", and the body "You can unplug the drive." The notices of a copy that ends off the screen follow: "<n> games updated", with "· <k> not imported" when some failed.
- **A game that is open** is left as it was, with the reason "Close <title> first".

### Recipes on a drive

A drive can also hold [recipes](../adr/0041-recipes.md), each of which installs a game or an app. In Choose they come after the games, under the section "Games and apps to install": one row per recipe, its cover at the start as for a game, its title, a value and `caret-right`. The value is the size of its downloads, "Being added" while it is in the list of [transfers](#transfers), or "Already on the console". A on the row opens [the page of a recipe](#the-page-of-a-recipe).

A drive with recipes and no game shows Choose too, without the button and the section of the games, and without the step indicator: its title is "Games and apps to install", its body "On the USB drive “<label>”. Choose what to add to the console." ("Choose what to add to the console from the USB drive." without a label), and the first recipe has the focus.

The notice of a drive that brings programs the console lacks and no new game reads "USB drive connected · <title>" for one, "USB drive connected · <n> to install" for several. The row USB drive of [Add](#add) then has the value "<n> to install".

### The page of a recipe

T4 Stage. Developer mode and polish. What a recipe installs, and the files that the player supplies for it.

Title: the title of the program, on three lines at most. Body: "Game · version <v>" or "App · version <v>", then, on the lines under it, "The console has a newer version." when it does; "Uses the network."; for an app, "Can read everything on the USB drives you connect."; "Receives the name of your profile." when the recipe passes it on. Under them, in `warning` with the `warning` icon, what the program said when it refused the files chosen before, until the console restarts.

Control group: the button "Install · <size>", focused, or "Update · <size>" for a newer version than the one on the console; then the section "Your files", one row per file of the recipe: its label, what is chosen as the list of its files names it, and `caret-right`. Without a choice the value is "To choose", "None" for a file that can be left out, or "Not found" when neither the drive nor the console has one. `space4` under the last row, in caption type in `textSecondary`, one line each, shown whole once the last row has the focus: "Licence: <licence>", or "Several licences"; who built the program when its project did not, "Built by <name>, not by the project that makes it." or "Changed and built by <name>, not by the project that makes it."; "Some of its parts are published by <names>." A file that the program already has, or that is the only one offered, is chosen at first.

The button is greyed ([Unavailable elements](navigation.md#within-a-screen)) while something keeps the program from being installed. The reason shows under it and is the notice of A on it, the first of:

| Reason | Text |
|---|---|
| What the console has is being read, or the program was just asked for | "The USB drive is being read" |
| That cannot be read | "The USB drive can't be read" |
| The program is in the list of transfers, not held back | "Already in the transfers" |
| The console has, or had, an app of the same id and the recipe is of a game, or the other way | "It can't replace what the console has under the same name" |
| The drive lacks a download of the recipe | "The USB drive lacks the file <name>" |
| A file that is needed is not chosen | "A file is missing: <label>" |
| The console has this version, with these files | "Already on the console" |
| The program is open | "Close it before you replace it" |
| It does not fit, with what the transfers have still to write, but for one held back that it takes the place of | "Not enough space on the console" |

- **Install** asks for the program: it joins the list of [transfers](#transfers), in place of one held back for the same program, and the page closes on what opened it. When the console has another version of the program, or kept its saves, a T6 dialog asks first: "Install <title>?" or "Update <title>?", then "It takes the place of the version on the console. It will have its saves." ("This version is older than the one on the console, and takes its place. …"; "The console kept its saves from before. What this drive installs will have them." when the program was removed; "data" instead of "saves" for an app), buttons Cancel (focused), Install or Update.
- **A file's row** opens the list of what matches it, a T4 page with the label as its title and "Choose what <title> will use." as its body: one row per file: its name, with the drive under it; "The one already used" for the one that the program has; the title of its game for one of the library, followed by the name of the file when that game has several; "On the console" under both; "None" last, for a file that can be left out; a check on the one chosen, which has the focus. A chooses and goes back. With nothing to list, A on the file's row shows the notice "There is no such file on the USB drive or the console".
- **While the program is installed** over another version, its game or app cannot be opened: the notice "<title> is being updated" says so. It can while the transfer waits for its turn or its drive. A transfer waits, in its turn, for the program it replaces to be closed.

Hints: B Back, A Install or Update on the button, Choose on a row.

### Import help

T4 Stage, title "Prepare a USB drive", opened by "How to prepare the drive" here, from Settings > Games and from first boot. The only screen that names file types. Body "Hearth takes .hearth packages, whole folders or installers of Windows games, and game files: <extension list>. To show a cover, put a PNG or JPEG image with the same name next to a game." The extension list is generated from the systems the console supports ([technical-needs.md](technical-needs.md#supported-file-types)), so it grows with each milestone that adds a system; it is in the body, the shorter column, to leave it room at every screen and interface size. Control group: three numbered rows of body text.

1. "On a computer, format the drive as exFAT or FAT32." (unverified: the list depends on the filesystems the image's udisks2 and kernel mount; NTFS and ext4 likely.)
2. "Copy your games anywhere on the drive."
3. "Plug the drive into the console."

Hints: B Back.

## Remove a game

T6 Dialog over the panel or page that opened it. Milestone: Library and import.

- Art, title "Remove <title>?", subtitle the size on the console.
- Body: "The game will be deleted from the console. Its save is kept and comes back if you add the game again." With two profiles or more, the second sentence is "Every player's save is kept and comes back if you add the game again." For an app: "The app will be deleted from the console. Its data is kept and comes back if you install the app again.", or "Every player's data is kept and comes back if you install the app again."
- Buttons: Cancel (focused), Remove.
- Remove deletes the game's files and its library entry, not its saves (kept by profile and game id), nor any profile's history of it. The dialog, the game details page and the game options panel close together; the tile disappears and focus follows [stable focus](navigation.md#navigation-stack) on the grid or row. Opened from Settings > Storage, only the dialog closes and the list follows stable focus. No notice on success; on failure: notice "<title> couldn't be removed", 6 s.
- Not offered for a game whose [drive](#games-drives) is not connected, nor for a suspended or [closing](navigation.md#end-of-a-game) game: game options and game details have no Remove entry for it, and Settings > Storage greys its row ([Storage](#storage)).
- Back: B or Cancel returns to the panel or page with "Remove game" focused.

Saves of removed games are listed in [Storage](#storage) ("Saves without a game") and can be deleted there.

## Settings

T3 List, status bar title "Settings". Navigation and value rules are in [experience.md](experience.md#settings). The navigation column lists the sections with their icons: Display `monitor`, Sound `speaker-high`, Controllers `game-controller`, Network `network`, Games `squares-four`, Storage `hard-drive`, Language and region `globe`, System `gear-six`. Every value applies immediately, except the Screen row, which applies once its value has rested ([display modes](multi-screen.md#display-modes)). Brightness is not here: it is set in [quick access](experience.md#quick-access). Owner is the component that stores the value; "shell" means the shell's single settings struct ([AGENTS.md](../../AGENTS.md) rule 7). Rows marked † appear only when the condition in their description holds.

### Display

| Row | Control and values | Default | Description under the row | Milestone | Owner |
|---|---|---|---|---|---|
| Interface size | Standard, Large, Larger | Standard | "Makes text and controls larger on all screens." | One game | shell (`uiScale`) |
| Reduced motion | Toggle | Off | "Replaces movement with short fades." | One game | shell |
| Screen off after | 1 min, 2 min, 5 min, 10 min, 30 min, Never | 5 min | "The screen dims, then turns off when the console isn't used. Any button wakes it." | One game | shell, [lifecycle.md](lifecycle.md#idle) |
| Sleep after on this screen † | 1 min, 3 min, 5 min, 10 min, 30 min, Never | 10 min | "The console goes to sleep when it isn't used. A paused game stays paused." (applies while the console's own screen shows the picture; hidden where the device cannot sleep or has no built-in panel) | One game | shell, lifecycle.md |
| Sleep after on a TV † | 1 h, 2 h, 3 h, 6 h, 12 h, Never | 1 h | The same (applies while an external display shows the picture; hidden where the device cannot sleep; named "Sleep after" on a device with no built-in panel) | One game | shell, lifecycle.md |
| Screen † | External, This screen, Both | External for a display never seen | "Chooses which screens are on while an external display is connected." (hidden unless `screen-choice`: an external display is connected, the device has a built-in panel and its lid is not closed); the same setting as the quick access Screen row, applied to the external display in use and remembered per display ([multi-screen.md](multi-screen.md#display-modes)) | Breadth and dual screen | shell |
| *Game picture* (section) | | | | | |
| Picture | Sharp, Soft, Original screen | Sharp | "Sharp keeps every pixel crisp. Soft smooths the picture. Original screen shows each game as it looked on its console's own screen." | One game | shell; applied by the game host ([technical-needs.md](technical-needs.md#picture-settings)) |
| Fill the screen | Toggle | Off | "Stretches the picture to the whole screen." | One game | as above |
| Around the picture † | Black bars, Blurred picture | Black bars | "What fills the screen around the picture when its shape differs from the screen's." (hidden while "Fill the screen" is on) | One game | as above |
| Screen arrangement † `caret-right` | Page, [multi-screen.md](multi-screen.md#arrangement) | — | shown on a device with no built-in panel and two or more outputs | Breadth and dual screen | shell |

The three "Game picture" settings are global; the picture itself is described in [experience.md](experience.md#the-game-picture).

### Sound

| Row | Control and values | Default | Description | Milestone | Owner |
|---|---|---|---|---|---|
| Audio output † | One value per output: "Speakers", "Headphones", "TV", "USB headphones", or the device name | the output in use | "Sound plays through this output. Headphones are chosen when plugged in." (shown with two outputs or more) | Library and import | WirePlumber |
| Volume | 0 to 100 in 5 % steps | the output's | None; the same setting as the quick access Volume row, "Muted" while the sound is off; hidden without a sound output | One game | WirePlumber |
| Interface sounds | Toggle | On | "Sounds when you move and choose in menus. Games are not affected." | One game | shell |
| Pair headphones † `caret-right` | Page, [feedback.md](feedback.md#bluetooth-pairing), for headphones and speakers; greyed while Bluetooth is off, as "Pair a controller" is | — | "Connects wireless headphones or a speaker by Bluetooth." (hidden without a Bluetooth adapter) | Network and wireless | BlueZ |
| *Headphones* (section) † | One row per headphones or speaker paired by Bluetooth, by name: icon `headphones`, its name, value "Connected" or "Not connected", `caret-right`; opens [its page](#headphones-page) | — | shown while Bluetooth is on and any is paired; the last rows, since the list grows | Network and wireless | BlueZ |

### Controllers

| Row | Control and values | Default | Description | Milestone | Owner |
|---|---|---|---|---|---|
| *Connected* (section) | One row per connected controller that is not among the paired devices: "Controller <n>", value its name and battery ("8BitDo Pro 2 · 80 %"), `caret-right`; opens the [controller page](#controller-page) | — | "Test its buttons." | One game | InputPlumber (name, player order), UPower (battery) |
| No controller | Read-only text "No controller connected." | — | — | One game | — |
| *All controllers* (section) | Heads the rows that follow, down to the paired devices, while *Connected* shows | — | — | One game | — |
| Button layout `caret-right` | Page | — | "Which button does what in menus." | One game | — |
| Confirm button | Follow the controller, Bottom button | Follow the controller | "A Nintendo controller confirms with A, on the right. Bottom button confirms at the same place on every controller." | Library and import | shell; compositor ([ADR 0044](../adr/0044-confirm-follows-the-controller.md)) |
| Buttons in games | Original layout, Matching labels | Original layout | "Original layout keeps each button where the game's own controller had it. Matching labels puts A on the button marked A, when your controller has one." | Library and import | shell; compositor ([technical-needs.md](technical-needs.md#buttons-games-see)) |
| Vibration | Toggle | On | "Lets games make controllers vibrate." | Library and import, unverified ([technical-needs.md](technical-needs.md#rumble)) | shell; compositor; game host |
| Turn off the keyboard when folded † | Toggle | On | "The keyboard stays off while it is folded back behind the screen." (hidden without a built-in keyboard, and on a machine that does not tell when it is folded) | To build | shell; compositor ([ADR 0058](../adr/0058-home-by-touch.md)) |
| Change player order † | Opens [Change player order](#change-player-order); shown with two controllers or more | — | "Choose which controller is player 1, 2 and so on." | Library and import; in the image, unverified ([technical-needs.md](technical-needs.md#player-order-request)) | compositor |
| Pair a controller † `caret-right` | Page, [feedback.md](feedback.md#bluetooth-pairing); greyed while airplane mode keeps Bluetooth off, with the reason line "Bluetooth is off in airplane mode", which A shows as a notice | — | "Connects a wireless controller or keyboard by Bluetooth." (hidden without a Bluetooth adapter) | Network and wireless | BlueZ |
| *Paired devices* (section) † | One row per controller or keyboard paired by Bluetooth, by name: the icon of its type, its name, value "Controller <n>" while it plays, "Connected" or "Not connected", `caret-right`; opens its [page](#controller-page) | — | shown while Bluetooth is on and any is paired; the last rows, since the list grows | Network and wireless | BlueZ |

**Confirm button** is about menus only ([interaction.md](interaction.md#confirm-button)). It shows whatever is connected, and applies from the next press.

**Buttons in games** is about games only: menus keep their buttons whatever it says, and so do their glyphs. It applies at once, to the paused game too, on every controller according to its own marks. A controller that has none of the marks of the game's console, or whose family is unknown, keeps the original layout with either value. A console's button whose mark no controller has takes the place its [engine manifest](../../protocols/engine-manifest.md#buttons) gives it: C and Z of a six-button controller go to R and L. The D-pad, the sticks and HOME never move.

See [Controller pages](#controller-pages) for the controller page, the controller test and button layout.

### Network section

Milestone: Network and wireless. Owner of every value: NetworkManager ([technical-needs.md](technical-needs.md#network)). Shown only while the console has a Wi-Fi adapter, a Bluetooth adapter or a network port (`wifi-adapter`, `bluetooth-adapter`, `network-port`), so a console with none has no Network section. Pages, strings and failures are in [Network](#network). Airplane mode comes first because it changes the rows under it, and the networks last so that nothing sits under a list that grows.

| Row | Control and values | Default | Description |
|---|---|---|---|
| Airplane mode † | Toggle, see [Airplane mode](#airplane-mode) | Off | "Turns off Wi-Fi, and Bluetooth unless your controller needs it." While it leaves Bluetooth on: "Bluetooth stays on for your controller." (hidden without a radio) |
| Bluetooth † | Toggle | — | "Wireless controllers and headphones use Bluetooth." (shown in airplane mode, with a Bluetooth adapter; outside of it, Bluetooth is always on) |
| Wired connection † | Toggle | On | "Connects when a network cable is plugged in." While connected: "Connected by cable." (hidden without a network port) |
| Wi-Fi † | Toggle | Off | "The console works without a network." (hidden without a Wi-Fi adapter) |
| *Networks* (section) † | One row per network, see [The network list](#the-network-list) | — | shown while Wi-Fi is on |
| Other network † | A opens the [text entry](#text-typed-to-join) for the name of a network that does not show its name | — | "Joins a network that doesn't show its name." (shown while Wi-Fi is on; the last row) |

### Games

| Row | Control | Description | Milestone | Owner |
|---|---|---|---|---|
| Import games `caret-right` | Opens [Import](#import) | "Copy games from a USB drive." | Library and import | shell |
| How to prepare a USB drive `caret-right` | Opens [Import help](#import-help) | — | Library and import | shell |

### Storage section

See [Storage](#storage). Milestone: Library and import.

### Language and region

| Row | Control and values | Default | Description | Milestone | Owner |
|---|---|---|---|---|---|
| Language `caret-right` | The current language, in itself. Page: one row per shipped translation, each written in itself, `check` on the right of the current one | the first-boot choice | — | Library and import | system locale, set by the shell through localed `SetLocale` ([technical-needs.md](technical-needs.md#interface-language)) |
| Keyboard layout | QWERTY, AZERTY, QWERTZ: the [arrangement of the letters](keyboard.md) of the on-screen keyboard, the same setting as its Arrangement key | from the language | "Where the letters are on the on-screen keyboard." | Profiles, keyboard and touch | shell |
| Time zone `caret-right` | "<city> (UTC±hh:mm)", or "UTC" alone. Page: a list of regions, with UTC, which has no place, as the last one, then a list of the region's cities with their current offset ("Paris · UTC+1"), sorted by name; B from the cities returns to the regions with the region focused. The same structure as in [first boot](lifecycle.md#first-boot) | the first-boot choice; UTC if none was made | — | Library and import | systemd-timedated `SetTimezone` |
| Date and time `caret-right` | Page: the rows "Date" and "Time" only, edited as in [first boot step 3](lifecycle.md#first-boot) | — | "Set here by hand, or by the network while the console is connected." | Library and import; for the network's time, Network and wireless | systemd-timedated `SetTime`; systemd-timesyncd |
| Time format | 24-hour, 12-hour | from the language | — | Library and import | shell |

**Time from the network** (Network and wireless). While the console is connected and its clock follows the network's time (`network-time`), the rows "Date" and "Time" of the Date and time page, and of the first boot, keep their values and are [greyed](navigation.md#within-a-screen), with the description "The network sets the clock", which A shows as a notice. When the connection ends they can be edited again, at once. A field being edited when the network's time arrives closes and keeps nothing. There is no setting for it: Settings > Network decides whether the console has a network, and the time zone stays the player's choice. The clock changes without a notice.

Each page in this section returns to its row with B. A list page (language, time zone regions and cities) opens with focus on the current value; choosing a language or a city applies it and returns to its row in this section. L2 and R2 jump by letter in the city lists, and in the language list when it is longer than one screen ([button grammar](navigation.md#button-grammar)). The interface changes language at once, without a restart.

### System

| Row | Control | Description | Milestone | Owner |
|---|---|---|---|---|
| *Software* (section) | | | | |
| System update `caret-right` | Opens [the stage of the update](lifecycle.md#update), on the step it is at | "Update online or from a USB drive." | Installable and updatable, then Network and wireless | systemd-sysupdate |
| Look for updates | Toggle, on a console with the hardware for a network | On. "Tells you when an update is online. Nothing is downloaded until you choose to." | Network and wireless | shell ([lifecycle.md](lifecycle.md#update)) |
| About `caret-right` | [About](#about) | — | One game | — |
| Factory reset `caret-right` | Page, [lifecycle.md](lifecycle.md#factory-reset) | "Erases games, profiles, saves and settings." | Installable and updatable | `/var` reset |

## Controller pages

Pages of Settings > Controllers. T3.

### Controller page

Opened from the row of a controller or of a paired keyboard. Heading, in heading type: the device's name for a paired one, or else "Controller <n>". Rows, focus on the first:

- "Test buttons" `caret-right` (shown while the controller is connected): opens the [controller test](#controller-test).
- "Forget this device" (shown for a paired device): opens [Forget a device](#forget-a-device).

B returns to the row. The page closes with its row: that of a paired device when the device is forgotten or Bluetooth turns off, any other when the controller goes. The row follows a controller that is paired while its page is open. While a game is open, "Test buttons" is [unavailable](navigation.md#within-a-screen): greyed, with the reason line "Close <title> to test buttons", which A shows as a notice; while the game is [closing](navigation.md#end-of-a-game), the line is "<title> is closing". "Forget this device" comes with "Network and wireless".

### Controller test

Opened from "Test buttons". Heading "Test buttons", in heading type; under it, in caption type, the controller: "Controller <n> · <name> · <battery>" ("Controller 2 · 8BitDo Pro 2 · 80 %"). Content, top to bottom, start-aligned in the content column:

- A wrapping line of [ButtonGlyph](design-system.md#components) images, one for every button: D-pad up, down, left and right; A, B, X, Y; L, R, L3, R3; menu; view. Each is shown at rest in `bgElevated` with `textSecondary`, and lit (`focusFill`) while held.
- Rows "L2" and "R2", each with a ProgressBar without percentage, `controlTrack` wide, and the value in percent in a `sliderValueWidth` box, right-aligned, in tabular figures.
- Rows "Left stick" and "Right stick", with the values "X <n> · Y <n>" in tabular figures.

The four rows share the height left above the description when it is short of `rowHeight` each. Description: "Press the buttons and move the sticks."

- Only events of this controller change the page; other controllers keep navigating.
- B leaves (pressing it proves it works) and returns to the controller page. It is the button that goes back on this controller ([interaction.md](interaction.md#confirm-button)), whichever the hint of the last used one shows. The hints are "HOME Hold for menu" and "B Back", in that order (primary action last). This is the one screen where HOME has a hint, because B may be the button under test. For a controller whose B does not work, HOME is the second way out: a press goes home, a hold opens quick access, so the page never traps a controller. The hint names the hold because a player who presses HOME learns the press at once. Every other button only lights its glyph.
- Controller disconnected while open: the test closes, and the controller page with it unless the device is paired ([opener gone](navigation.md#navigation-stack)), and the notice of [feedback.md](feedback.md#controllers) shows.
- When the compositor cannot read the controller, the test closes with the notice "The controller's buttons can't be tested right now".
- Uses the [raw input of one controller](technical-needs.md#raw-input-of-one-controller). The compositor grants raw input only while no game is open ([ADR 0023](../adr/0023-controllers-in-the-shell-protocol.md)): with a game open, the controller page stays reachable and its "Test buttons" row is greyed ([controller page](#controller-page)).

### Headphones page

Opened from a paired headphones row in Settings > Sound. Heading: the device's name. One row, focused: "Forget this device", which opens [Forget a device](#forget-a-device). B returns to the row. Milestone: Network and wireless.

### Forget a device

T6 Dialog over the controller page or the headphones page. Milestone: Network and wireless. Title "Forget <name>?", body "It will need to be paired again to be used.", buttons "Cancel" (focused) and "Forget". Forget removes the pairing and the trust (BlueZ `RemoveDevice`) on every adapter, closes the dialog and the device page, and returns to the list with focus by [stable focus](navigation.md#navigation-stack). B or Cancel returns to the page with the row focused.

### Change player order

T4 Stage. Opened from the row "Change player order". Title "Change player order". Body: "Press this button on the controller for player 1.", with the glyph of the button that confirms under it, as in [first boot](lifecycle.md#first-boot), then the same for player 2, and so on for each connected controller. The control group lists "Player 1", "Player 2" and so on, one row per connected controller. Each row starts with its [player dot](design-system.md#sizes), assigned or not, and the name of the controller that takes the slot replaces its text once A is pressed on it. A keyboard takes none. A from each controller assigns it the next number. When every controller is assigned, the stage closes itself and returns to the row. Hints: B Back, A Assign. B goes back to the row and keeps the previous order. A controller that connects meanwhile adds a row, one that goes takes its own away, and with fewer than two left the stage closes. Player numbers are otherwise those of [feedback.md](feedback.md#controllers).

### Button layout

Heading "Button layout". Content: each button's [ButtonGlyph](design-system.md#components) with its meaning, as read-only rows:

| Glyph | Meaning |
|---|---|
| A | "Choose" |
| B | "Back" |
| Y | "Screen action, such as sort and filter" |
| Menu | "Options of the selected game" |
| Home | "Home. Hold for the menu" |
| L, R | "Previous and next tab" |
| L2, R2 | "Jump by letter or by page in the library" |

Unverified: this page restates [interaction.md](interaction.md#button-glyphs), and must change with it.

Hints: B Back.

## Network

Settings > Network and what it opens. Milestone: Network and wireless. The network is optional ([ADR 0020](../adr/0020-offline-first-and-player-engines.md)): only this section and what the player does in it speak of a network, and nothing tells the player that one is missing or lost ([feedback.md](feedback.md#network)). Networks belong to the console, not to a player. A factory reset forgets them.

### Airplane mode

One switch turns off every radio of the console, for a plane or a hospital. It is in Settings > Network on every console with a radio, and in [quick access](experience.md#quick-access) of one with a battery, the only kind that is taken there ([principle 6](experience.md#principles)). Milestone: Network and wireless.

- **On.** Wi-Fi and Bluetooth turn off at once, without a question. A radio plugged in later turns off too. A wired connection stays, as nothing of it is in the air.
- **The controller in use comes first.** Bluetooth stays on when the controller used last, or every controller, needs it: a switch never takes away the means to undo it. When no controller is left in airplane mode, Bluetooth turns back on, so that the player's own can come back ([no controller](feedback.md#no-controller)).
- **Each radio can come back alone**, as planes allow: the Wi-Fi and Bluetooth rows work in airplane mode, which stays on. While the controller in use needs Bluetooth, its row is greyed, with the reason line and the notice "The controller you're using needs Bluetooth".
- **Off.** Bluetooth turns on, and so does Wi-Fi if airplane mode turned it off.
- **It lasts** across sleep and restarts, until the player turns it off. Status: an `airplane` icon in the [status area](experience.md#home).

### The network list

One row per network, under the header "Networks":

| Part | Content |
|---|---|
| Leading icon | The signal in three steps: `wifi-low` (under 34 %), `wifi-medium` (34 to 66 %), `wifi-high` (67 % and over); `wifi-none` for a known network that is not in range. A step changes only once the signal is 5 points past its limit, so the icon does not flicker |
| Label | The network's name as it reports it, without the characters that nothing shows, elided before the value; a name with nothing to see shows as its bytes in hexadecimal |
| Value | "Connected", "Connecting…" (the console joins a known network by itself), "Known" (joined before), "Out of range" (known, not in range), or nothing (never joined) |
| Lock | `lock-simple` at `chevronSize`, for a network that asks for a password. Its place stays empty on an open one, so the values align |
| Chevron | `caret-right` on a known network, whose row opens [its page](#network-page) |

- **Order.** Set when the section opens: the network in use, the networks in range from the strongest signal to the weakest, then the known ones out of range by name. After that no row moves or goes: a network found later is added after the last one, a change of signal or of connection changes the row in place, and a network no longer found keeps its row, with `wifi-none` (value "Out of range" if it is known). While "Other network" has focus, a network found waits until the focus leaves it. The next opening sorts again. When Wi-Fi has just been turned on, the first search sets the order.
- **Searching.** While no network has been found since the section opened or Wi-Fi was turned on, a [Spinner](design-system.md#components) and "Searching…" in `textTertiary` take the place of the list; after 10 s without any, the known networks are listed, each out of range, or "No Wi-Fi network in range." when the console knows none. The search goes on. The console searches on opening, then every 15 s while the section shows Wi-Fi networks and no [join](#joining-a-network) is in progress.
- **What is listed.** The access points that share a name and a kind of protection are one row, with the strongest signal. A network that does not show its name has no row until "Other network" finds it.
- **A** opens the page of a known network, asks for the password of a new secured one, and joins a new open one at once.
- **Networks the console cannot use** are [greyed](navigation.md#within-a-screen), sorted with the others, with their reason at the value's place; A shows the notice:

  | Network | Reason line | Notice |
  |---|---|---|
  | Asks for a user account (companies, schools) | "Needs a user account" | "The console can't join a network that needs a user account" |
  | Its protection is no longer safe | "Protection too old" | "The console can't join a network whose protection is too old" |

- **Toggles.** Turning Wi-Fi off disconnects at once, without a question, and hides the list; the known networks are kept. Turned on again, the console joins the known networks in range by itself. A device with a switch or a key that turns its radios off greys the Wi-Fi row while they are off, with the reason line "Turned off by a switch on this device" and the same sentence as notice. Turning the wired connection on or off asks nothing either; with both, the cable is used.
- **Hardware removed** (a USB adapter): its rows go, with the pages and dialogs opened from them ([opener gone](navigation.md#navigation-stack)); without any network hardware the section goes too, and stable focus applies in the navigation column.

### Text typed to join

The shell's text entry screen (Profiles, keyboard and touch) opens over the screen that asks and ends with the text or, on B, with nothing, which ends the join.

| Asked for | Title | Kind | Length | Starting text |
|---|---|---|---|---|
| Password of a network | "Password for <name>" | Password, with its show key | 8 to 63 characters | Empty |
| The same, after a wrong one | "Wrong password for <name>" | Password, with its show key | 8 to 63 characters | The password just typed; empty when a saved one was refused |
| Name, from "Other network" | "Network name" | Plain | 1 to 32 bytes | Empty |
| The same, after a name not found | "Network name" | Plain | 1 to 32 bytes | The name just typed |

A typed password is kept in memory until the join ends and is never logged.

### Joining a network

T6 Dialog over the section or the network's page, opened by A on a new open network, by the end of the text entry and by "Connect". One button, "Cancel" (focused).

The strongest access point of a network tells how it is joined. If it takes only WPA3, the network is joined over WPA3 and never over WPA2 afterwards, a new password included, until the player forgets it; a weaker access point that offers only WPA2 changes nothing. With only WPA2 in range, the join fails as Less protected.

| State | Title | Body |
|---|---|---|
| Joining | "Connecting to <name>" | A [Spinner](design-system.md#components) |
| Looking for the name typed in "Other network" | "Looking for <name>" | A Spinner |

| Result | What happens |
|---|---|
| Connected | The dialog and the network's page close; the network's row is focused and reads "Connected", and the Wi-Fi icon shows on Home and in quick access. No notice. The network becomes a known one, joined by itself from then on |
| The name typed is found, and asks for a password | The text entry replaces the dialog, for its password. An open one is joined at once |
| Wrong password | The text entry replaces the dialog, with the title "Wrong password for <name>" and the text typed |
| Any other failure, or 60 s without a result | The dialog "Couldn't connect to <name>" replaces it: a body from the table below, buttons "Try again" (focused) and "Cancel" |

| Failure | Body |
|---|---|
| Out of range | "The network is out of range or turned off." |
| The name typed is not found | "No network with this name was found. Check the name and that the network is turned on." Try again opens the text entry on the name |
| Less protected | "Only a less protected network with this name is in range. If the router was replaced, forget this network, then connect again." |
| No address | "The network accepted the console, then didn't answer. Restarting the router may help." |
| Other | "The network refused the connection or stopped answering." |

- **Try again** joins again with the same password.
- **The join ends with its dialog.** Cancel, B, HOME and sleep all cancel it: nothing of it goes on behind another screen or a game. Quick access over the dialog cancels nothing.
- **A failed or cancelled join leaves no trace.** A new network does not become known, and a known one keeps its saved password until another one has worked, but is not joined by itself again before the next start or the next join. The console stays disconnected from the network it used before the join, which it joins again by itself when it is in range.
- **Connected without use.** A network that lets the console in and leads nowhere, or that waits for a sign-in on a web page (hotels), reads "Connected": Hearth does not test what a network reaches.
- Sound: `error` when a join fails, a wrong password included; none on success.

### Network page

Opened from a known network's row. T3. Heading: the network's name. Rows, focus on the first:

- "Connect", which opens [Joining a network](#joining-a-network); or, while connected to it, "Disconnect", which closes the page: the row reads "Known", and the console does not join this network by itself until the player connects to it again. Another known network in range may then be joined. Description of Disconnect: "The console stays off this network until you connect again."
- "Forget this network", which opens the dialog below.

When the connection starts or ends while the page shows, the first row changes in place and keeps the focus it had. B returns to the network's row.

**Forget** is a T6 Dialog: title "Forget <name>?", body "The console will need its password to join it again." (an open network: "The console won't join it by itself any more."), buttons "Cancel" (focused) and "Forget". Forget disconnects, deletes the network and its password, and closes the dialog and the page. The network's row stays, as a new network's; one that was out of range goes, and focus follows [stable focus](navigation.md#navigation-stack).

## Storage

Settings > Storage. T3. Milestone: Library and import. The values describe the console's data partition, but for those of [the drives for games](#games-drives); no path is shown.

| Row | Value | Action |
|---|---|---|
| Games on the console `caret-right` | "<size> · <n> games" | Page: every game on the console's own storage, largest first, title left, size right; A opens [Remove a game](#remove-a-game), except on the suspended game, whose row is [greyed](navigation.md#within-a-screen) with the reason line "Close <title> first", or "<title> is closing" while it [closes](navigation.md#end-of-a-game) (A shows the line as a notice); description "Games, largest first. Choose one to remove it." Removing the last game closes the page ([opener gone](navigation.md#navigation-stack)). With no game the row is read-only, value "0 games", without `caret-right` ([Unavailable elements](navigation.md#within-a-screen)) |
| Saves | size, of every profile | read-only |
| Saves without a game `caret-right` † | "<n> saves · <size>" (hidden when none, [Unavailable elements](navigation.md#within-a-screen)) | Page: one row per save, whichever profile it belongs to, the game's last known title ("Unknown game" when it is lost) and size; with two profiles or more, a second line in caption type, `textSecondary`, names the save's profile, its avatar `captionLine` wide `space2` before the name. A opens a T6 dialog "Delete the save of <title>?" ("Delete the save of an unknown game?"), with the profile's avatar and name as its subtitle under the same condition, "It can't be recovered.", Cancel (focused), Delete, which deletes that profile's save only; on failure, the row comes back with the notice "The save couldn't be deleted", 6 s. Deleting the last save closes the page ([opener gone](navigation.md#navigation-stack)) |
| System and other data | size | read-only: everything else on the partition (settings, logs, caches) |
| Free space | size | read-only |
| New games go to † | "This console" or the name of a drive (hidden with no drive for games connected) | Left and right change it: the console, then each drive for games that is connected. Developer mode and polish |
| (usage bar) | "<used> used of <total>" and a [ProgressBar](design-system.md#components) without percentage for used space, under the last row, so the first row sits at the same y as the first navigation row | — |

- While sizes are measured, values read "Calculating…"; the bar appears with the first measurement. The page never blocks.
- **Almost full** (threshold in [feedback.md](feedback.md#storage)): a line in label type, in `warning`, with the `warning` icon, under the bar, "Storage is almost full. Remove games you no longer play." Full: "Storage is full. Games can't save until you make room." ([feedback.md](feedback.md#storage) has what a game does when its save cannot be written).
- Back and HOME as in the shared rules.

### Games drives

Milestone: Developer mode and polish ([ADR 0057](../adr/0057-games-on-a-second-drive.md)). Under the rows above, two groups with a header, each hidden when it is empty. A drive is named by its model, "Unnamed drive" without one.

| Header | Row | Value | Action |
|---|---|---|---|
| Drives for games | each drive that the console prepared, connected or not `caret-right` | "<size> free", "Not connected" or "Can't be read" | The page of the drive; read-only for a drive inside the console that holds no game |
| Keep games on another drive | each other whole drive, inside the console or not, but the one the console runs from | size, or "Preparing…" | The dialog below; description "Erases the drive, then keeps games on it. Saves stay on the console." Greyed during a [write in progress](navigation.md#system-events), whose notice A shows |

**Erase** is a T6 Dialog: title "Erase <drive> to keep games on it?", its size as the subtitle, body "Everything on it will be erased.", after "It holds games that this console doesn't know." when it does, buttons Cancel (focused) and Erase. The drive takes a while: it is a write in progress, its row reads "Preparing…", and the end is a notice, "The drive is ready, and new games go to it" or "The drive couldn't be prepared for games". New games go to it from then on. The dialog closes if the drive is removed.

**The page of a drive** is titled with its name. Its first row is "Eject" while the drive is connected and can be removed, or "Forget this drive" while it is not connected; its games follow, largest first, with their sizes.

- **A game** opens [Remove a game](#remove-a-game), as on the page of the console's games. While the drive is not connected the games are greyed, and the description says "Connect the drive to play its games.", or "This drive can't be read. To use it again, forget it, then erase it."
- **Eject** makes the drive safe to remove, then the notice "The drive can be removed now", or "The drive couldn't be ejected". While a game of it is open, A shows the notice "Close <title> first"; while an import copies to it, that of the write in progress.
- **Forget this drive** opens a T6 Dialog: title "Forget <drive>?", its size as the subtitle, body "Its games will be removed from this console. Their saves are kept.", buttons Cancel (focused) and Forget, which closes the dialog and the page. The dialog closes if the drive is connected again.

**A game whose drive is not connected** stays on home and in the library, its art under the scrim with the `hard-drive` icon. A on it shows the notice "Connect the drive <name> to play this game". It has no Remove entry.

**A drive that goes while its game is open** closes the game, with the notice "<title> was closed because its drive was removed". A question about a game of it (to remove it, to close another game for it, who plays it) closes. An import that copies to it ends, as Done, with the title "The drive for games was removed" and the body "<n> of <k> games were imported. Connect it again to import the rest." Neither costs a save: saves are on the console.

## About

Settings > System > About. T3.

| Row | Value | Source |
|---|---|---|
| Version | "Hearth <version>" | `os-release` `IMAGE_VERSION` |
| Released | date | image build date |
| Processor | model name | `/proc/cpuinfo` |
| Graphics | renderer name | OpenGL renderer of the shell's context (unverified: readable names on every driver) |
| Memory | "16 GB" | `/proc/meminfo`, rounded to a marketed size |
| Storage | total size of the system disk | udisks2 |

Section "Legal information":

- **Legal notices** `caret-right`: a text page with Hearth's copyright, warranty disclaimer and the statement that product names belong to their owners and that Hearth is not affiliated with them. Text to be written by the project owner (unverified).
- **Open-source licences** `caret-right` (description "The licence text of each open-source component of the console."): a list of every component of the image, name left, licence identifier right ("Qt · LGPL-3.0-only"), alphabetical; L2 and R2 jump by letter ([button grammar](navigation.md#button-grammar)). A opens the component's licence text.

Paragraphs (descriptions, body text, text pages such as legal notices and a licence) are in body type and at most `readingWidth` wide, from the start of the content column; rows are not limited. Up and down scroll by one line with the [navigation repeat](interaction.md#navigation-repeat), L2 and R2 by a page ([button grammar](navigation.md#button-grammar)); the scroll uses the spring tokens. Hints: B Back, the L2 and R2 glyphs "Page" (together one hint).

The licence list names components, emulator cores included, by their project names. This is a legal obligation and one of the deliberate exceptions to checklist item 26 ([experience.md](experience.md#principles)); it is reachable only from About.

Back: from a text page to its row; from the list to the About row; from About to the System section.
