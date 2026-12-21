# Content and settings

Game options, sort and filter, game details, import, removal, settings and their pages. Home, library, launch, overlay and quick settings are in [experience.md](experience.md). Each screen names its [template](templates.md); strings are the English source text; `<title>` is a game title, `<n>` a number. Units are decimal (1 GB = 10^9 bytes) with one decimal under 100 ("1.4 GB", "384 KB"). Durations follow experience.md ("12 h 40 min"). Dates are relative up to a week ("Today", "Yesterday", "Monday"), then "3 November", with the year only when it is not the current one.

Shared rules:

- **Settings pages.** A row with a chevron (`chevron_right`) opens a page that replaces the content column; the navigation column stays, its section marked as selected, and the page starts with its name in heading type. B returns to the row that opened it. HOME goes to the recent row, first tile, from every screen in this document, except the controller test, where the rule is the same (HOME is not tested).
- **Read-only rows** (a label and a value) are not focusable. A column whose rows are all read-only keeps focus in the navigation column; right does nothing there and plays the boundary sound.
- **Unavailable rows are hidden**, never disabled ([templates.md](templates.md#rules)): a row exists only when its value or action applies on this device (no brightness without a backlight, no audio output choice with a single output).
- **Lists** longer than the column scroll as in [interaction.md](interaction.md#focus); no scrollbar in T3 and T4.

## Game options

T5 Panel from the right (`quickPanelWidth`), opened with ≡ on a game tile in the recent row or the library grid; not on the Library tile. The screen under it stays visible; its hint bar is replaced by the panel's.

Header: art (`dialogArt`), title in heading type, "Played <duration>" or "Never played", then "Last played <date>" when played. No platform.

Entries, top to bottom:

| Game state | Entries | Milestone |
|---|---|---|
| Suspended (paused) | Resume · Favourite · Game details › · separator · Close game (danger) | M1 (Resume, Close game); M3 (others) |
| Not running, nothing suspended | Play · Favourite · Game details › · separator · Remove game (danger) | M1 (Play); M3 (others) |
| Not running, another game suspended | Play · Favourite · Game details › · separator · Remove game (danger) | as above |

- **Resume** and **Play** do what A does on the tile ([experience.md](experience.md#journeys)); Play on a game while another is suspended opens the switch dialog.
- **Favourite**: a toggle row; A switches it, the panel stays open, the Favourites tab appears or disappears behind it. Stored in the library database. M3.
- **Game details** opens [Game details](#game-details); B there returns to this panel with the row focused.
- **Close game** opens the close dialog of [experience.md](experience.md#close-a-game) over the panel; Cancel returns to the panel.
- **Remove game** opens [Remove a game](#remove-a-game) over the panel. It is absent while the game is suspended: a running game is closed first.

Hints: B Close, A Choose. Back: B closes the panel and returns focus to the tile. HOME: closes the panel, then the recent row, first tile. HOME held or the quick button: quick settings over the panel ([experience.md](experience.md#states-and-transitions)).

## Sort and filter

T5 Panel from the right, opened with Y in the library (screen action "Sort and filter"). M3.

| Section | Rows | Control | Default |
|---|---|---|---|
| Sort by | Last played · Name · Play time | One choice; check mark on the chosen row; A chooses | Last played |
| Filter | Never played | Toggle | Off |
| Original platform | All · then one row per platform that has at least one game, in alphabetical order | One choice; check mark | All |
| — | Reset (after a separator) | A restores the defaults; shown only when a value differs from its default | — |

- The original platform section exists only when the library holds games of two platforms or more. It is the last section and the only place outside game details where platform names appear ([experience.md](experience.md#principles)). Names are the plain product names of the system table, translated where the product had a regional name (unverified: list of names and the regional rule, such as "Mega Drive" or "Genesis", needs a decision).
- Changes apply at once; the grid updates behind the panel without moving the focused game if it is still shown, otherwise focus goes to the first tile.
- Footer: "<n> games shown".
- The status bar count reads "<n> of <total> games" while a filter is active, "<total> games" otherwise.
- The sort persists across restarts (shell settings). Filters reset when the player leaves the library.
- Jump (L2, R2) moves by letter when sorted by name, by page otherwise.
- **No result**: the grid area shows "No games match these filters." in body type, left-aligned at the grid's first column, and the hint bar shows Y Sort and filter.

Hints: B Close, A Choose. Back: B closes the panel. HOME: closes it, then the recent row, first tile; filters are reset.

## Game details

T3 List. Status bar title: "Game details". Opened from game options. M3.

Navigation column: **Information**, **Manage**.

**Information** (read-only rows; focus stays in the navigation column). The content column starts with T3's content header line: the art (`dialogArt`) and the title in title type, laid out in the title's own direction:

| Row | Value | Absent when |
|---|---|---|
| Original platform | The platform name, as in the filter | never |
| Play time | "31 h 05 min" | "Never played" instead |
| Last played | relative date and time | never played |
| Added | date | never |
| Size | size of the game on the console | never |
| Save | "Written <date> · <size>" | "No save yet" |

"Save" is the game's own save, kept by game id; save states do not exist before beta.

**Manage**: Favourite (toggle), Remove game (danger row, absent while the game is suspended). Remove opens [Remove a game](#remove-a-game); after removal, B leads back to the screen under the panel, focus following [stable focus](interaction.md#focus).

Hints: B Back; A Choose on the Manage rows. Back: content column to navigation column; navigation column to game options. HOME: recent row, first tile.

## Import

T4 Stage for the steps, notice for drive events. Status bar: controllers (T4). M3. The drive is mounted read-only by udisks2; Hearth never writes to it. Three steps (Choose, Copy, Done) carry the step indicator.

Entry points: Home > Import (system row), Settings > Games > Import games. Inserting a drive never opens a screen by itself: it shows one notice.

### Drive events (notice layer)

| Event | Text | Duration |
|---|---|---|
| Drive inserted, games found | "USB drive connected: <n> games to import from Home" | 6 s |
| Drive inserted, nothing importable | "USB drive connected. No games found on it." | 6 s |
| Drive inserted, update newer than the running version found | "Version <v> is on the USB drive. Install it from Settings > System." ([update](lifecycle.md#update)) | 6 s |
| Drive removed during a copy, import not on screen | "USB drive removed · <n> of <total> games imported" | 6 s |
| Copy finished, import not on screen | "<n> games imported" (followed by "· <k> not imported" when some failed) | 6 s |

All are Info notices with the `usb` icon ([feedback.md](feedback.md#notice-rules)). Whatever is on screen, a drive opens nothing: the player goes to Home > Import or Settings. A drive holding games and an update shows two notices. The scan starts when the drive is mounted, so the count is known when the notice shows; unreadable drives are [feedback.md](feedback.md#usb-drives)'s. During a game these follow the notice rules of feedback.md.

### States

| State | Title | Body | Control group | Hints |
|---|---|---|---|---|
| No drive | "Import games" | "Copy your games onto a USB drive, then plug it into the console." | Button "How to prepare the drive" | B Back, A Open |
| Reading | "Reading the USB drive" | "Leave the drive plugged in." | Progress bar, "<n> files checked" | B Back |
| Unreadable drive | "This USB drive can't be read" | "Prepare it on a computer as described in the help, then copy your games again." | Button "How to prepare the drive" | B Back, A Open |
| Nothing found | "No games found" | "Hearth looks for games anywhere on the drive." | Button "How to prepare the drive" | B Back, A Open |
| Several drives | "Choose a USB drive" | "Several USB drives are connected." | One row per drive: its label (or "USB drive" without one), value its size | B Back, A Choose |
| Choose (step 1) | "<n> new games" | "On the USB drive “<label>”. Choose the games to copy to the console." then "Free space after import: <size>" | Button "Import <k> games · <size>" (focused), then section "On the drive": one row per game, title left, size and a toggle right; games already on the console last, toggle off, value "Already on the console" | B Back, A Import / A Choose |
| Not enough space | as Choose | Body adds, in `warning` with the `warning` icon: "Not enough space: <size> needed, <size> free. Turn off some games, or remove games from the console." | The button is replaced by a row "Manage storage" › | B Back, A Open |
| Copy (step 2) | "Importing games" | "Leave the drive plugged in until the end. You can go back home and play while games are copied." | Title of the game being copied (heading), "Game <i> of <k>", progress bar for the whole import, "<size> of <size>" and, after 5 s of copying, "About <duration>" from the measured rate; button "Stop importing" | B Home, A Stop |
| Done (step 3) | "<n> games imported" (or "No games imported") | "They are in your library. You can unplug the USB drive." | Button "Go to library" (focused); row "Already on the console" with "<n> games" when any; section "Not imported": one row per file, its file name left (ellipsis in the middle), the reason right | B Home, A Open |
| Drive removed | "The USB drive was removed" | "<n> of <k> games were imported. Plug the drive back in to import the rest." | Button "Go to library" | B Home, A Open |
| Storage full | "Storage is full" | "<n> of <k> games were imported. Remove games to make room." | Buttons "Manage storage", "Go to library" | B Home, A Open |

- **Titles** of raw files are cleaned file names (experience.md rule) until the library knows better; a `.hearth` package gives its own title and art. Raw files get a generated tile.
- **Already on the console**: before copying, a candidate whose name and size match a game imported earlier is marked "Already on the console" (unverified heuristic, [technical-needs.md](technical-needs.md#duplicate-detection-before-copying)); during the copy the game id (SHA-256) decides. A game found identical after copying is discarded and counted in "Already on the console", not as a failure. Two identical files on one drive are listed once.
- **Copy**: one game at a time, written to a temporary file, verified, then moved into the library; the game appears in the library and on home as soon as it is moved, with its art. A game never appears half-copied.
- **Reasons** for "Not imported", the only place where a file name is shown (exception to [review-checklist](review-checklist.md) item 27: the player must find the file on the drive):

| Cause | Reason text |
|---|---|
| Package fails its integrity check, or file truncated | "Damaged file" |
| Package made by a newer Hearth | "Needs a newer Hearth" |
| Not recognised as a game | "Not a recognised game" |
| Read error on the drive | "Couldn't be read" |
| Storage filled during the copy | "Not enough space" |

- **Stop importing** opens a T6 dialog: "Stop importing?", "Games already copied stay in your library.", buttons Cancel (focused), Stop. Stop discards the game being copied and shows Done.
- **Drive removed mid-copy**: the partial file is deleted; games already moved stay. Plugging the drive back in returns to Choose, where the imported games are now "Already on the console".
- **Leaving during the copy**: B and HOME go home; the copy continues at low I/O priority and ends with a notice. Opening Import again shows the copy. A game started meanwhile is not slowed perceptibly (unverified, needs measurement on the M3 twin).
- **Back**: B from No drive, Reading, Choose and the error states returns to the screen Import was opened from; B from Copy, Done and Drive removed goes home. HOME always goes to the recent row, first tile.

### Import help

T4 Stage, title "Prepare a USB drive", opened by "How to prepare the drive" here, from the empty library and from first boot. The only screen that names file types. Control group: three numbered rows of body text.

1. "On a computer, format the drive as exFAT or FAT32." (unverified: the list depends on the filesystems the image's udisks2 and kernel mount; NTFS and ext4 likely.)
2. "Copy your games anywhere on the drive: .hearth packages, or game files (<extension list>)." The extension list is generated from the systems the console supports ([technical-needs.md](technical-needs.md#supported-file-types)), so it grows with M4.
3. "Plug the drive into the console and choose Import."

Hints: B Back.

## Remove a game

T6 Dialog over the panel or page that opened it. M3.

- Art, title "Remove <title>?", subtitle the size on the console.
- Body: "The game will be deleted from the console. Its save is kept and comes back if you import the game again."
- Buttons: Cancel (focused), Remove (label in `danger`).
- Remove deletes the game file and its library entry, not its save (saves are keyed by game id). The dialog and the panel close; the tile disappears and focus follows [stable focus](interaction.md#focus). No notice on success; on failure: notice "<title> couldn't be removed." 6 s.
- Not offered for a suspended game.
- Back: B or Cancel returns to the panel or page with "Remove game" focused. HOME: recent row, first tile.

Saves of removed games are listed in [Storage](#storage) ("Saves without a game") and can be deleted there.

## Settings

T3 List, status bar title "Settings". Navigation and value rules are in [experience.md](experience.md#settings). Every value applies immediately. Owner is the component that stores the value; "shell" means the shell's single settings struct ([AGENTS.md](../../AGENTS.md) rule 7). Rows marked † appear only when the condition in their description holds.

### Display

| Row | Control and values | Default | Description under the row | Milestone | Owner |
|---|---|---|---|---|---|
| Brightness † | Slider, 5 to 100 %, 5 % steps | current panel value | — (shown only with a backlight) | M1 | logind `SetBrightness`; value kept by the shell for boot |
| Interface size | Standard, Large, Larger | Standard | "Makes text and controls larger on every screen." | M1 | shell (`uiScale`) |
| Screen off after | 1 min, 2 min, 5 min, 10 min, 30 min, Never | 5 min | "The screen dims, then turns off when the console isn't used. Any button wakes it." | M1 | shell, [lifecycle.md](lifecycle.md#idle) |
| Sleep after † | 10 min, 30 min, 1 h, Never | 30 min | "The console goes to sleep when it isn't used. A paused game stays paused." (hidden where the device cannot sleep) | M1 | shell, lifecycle.md |
| *Game picture* (section) | | | | | |
| Sharpness | Sharp, Soft | Sharp | "Sharp keeps every pixel crisp. Soft smooths the picture." | M1 polish | shell; applied by the game host ([technical-needs.md](technical-needs.md#picture-settings)) |
| Around the picture | Black bars, Blurred picture | Black bars | "What fills the screen around the picture when its shape differs from the screen's." | M1 polish | as above |
| Fill the screen | Toggle | Off | "Stretches the picture to the whole screen." | M1 polish | as above |
| *Screens* (section) † | | | | | |
| Screen arrangement › | Page, [multi-screen.md](multi-screen.md#arrangement) | — | shown with two outputs | M4 | compositor |

The three "Game picture" settings are global. The overlay has no entry for them; the picture itself is described in [experience.md](experience.md#the-game-picture).

### Sound

| Row | Control and values | Default | Description | Milestone | Owner |
|---|---|---|---|---|---|
| Volume | Slider 0 to 100, 5 steps, value shown | 50 | — | M1 | PipeWire default sink (WirePlumber keeps it) |
| Audio output † | One value per output: "Speakers", "Headphones", "TV", "USB headphones", or the device name | the output in use | "Sound plays through this output. Headphones are chosen when plugged in." (shown with two outputs or more) | M3 | WirePlumber |
| Interface sounds | Toggle | On | "Sounds when you move and choose in menus. Games are not affected." | M1 | shell |

### Controllers

| Row | Control and values | Default | Description | Milestone | Owner |
|---|---|---|---|---|---|
| *Connected* (section) | One row per controller: "Controller <n>", value its name and battery ("8BitDo Pro 2 · 80 %"), › | — | "Test its buttons." | M1 | InputPlumber (name, player order), UPower (battery) |
| No controller | Read-only text "No controller connected." | — | — | M1 | — |
| Button layout › | Page | — | "Which button does what in menus." | M1 | — |
| Vibration | Toggle | On | "Lets games make controllers vibrate." | M3, unverified ([technical-needs.md](technical-needs.md#rumble)) | shell; game host |
| Change player order † | Opens [Change player order](#change-player-order); shown with two controllers or more | — | "Choose which controller is player 1, 2 and so on." | M3, unverified ([technical-needs.md](technical-needs.md#player-order-request)) | compositor |
| Pair a controller › | Page, [feedback.md](feedback.md#bluetooth-pairing) | — | — | M5 | BlueZ |

See [Controller pages](#controller-pages) for the controller page and button layout.

### Games

| Row | Control | Description | Milestone | Owner |
|---|---|---|---|---|
| Import games › | Opens [Import](#import) | "Copy games from a USB drive." | M3 | shell |
| How to prepare a USB drive › | Opens [Import help](#import-help) | — | M3 | shell |

### Storage section

See [Storage](#storage). M3.

### Language and region

| Row | Control and values | Default | Description | Milestone | Owner |
|---|---|---|---|---|---|
| Language › | Page: one row per shipped translation, each written in itself, check mark on the current one | English until first boot exists (M5), then the first-boot choice | — | M3 | system locale, set by the shell through localed `SetLocale` ([technical-needs.md](technical-needs.md#interface-language)) |
| Time zone › | Page: regions, then cities with their current offset ("Paris · UTC+1"), the cities of the current language first | UTC until first boot exists | — | M3 | systemd-timedated `SetTimezone` |
| Date and time › | Page: the date and time editor specified in [first boot step 3](lifecycle.md#first-boot) | — | "The console has no network, so the clock is set here." | M3 | systemd-timedated `SetTime` |
| Time format | 24-hour, 12-hour | from the language | — | M3 | shell |

Each page in this section returns to its row with B; choosing a row in a list page (language, time zone) applies it and returns. The interface changes language at once, without a restart.

### System

| Row | Control | Description | Milestone | Owner |
|---|---|---|---|---|
| *Accessibility* (section) | | | | |
| Interface size › | Opens [Display](#display) at its "Interface size" row; the setting lives only there | — | M1 | shell |
| Reduced motion | Toggle, off | "Replaces slides and zooms with short fades." | M1 | shell |
| *Software* (section) | | | | |
| System update › | Page, [lifecycle.md](lifecycle.md#update); value "Version <version>"; row "Install version <new>" when a drive holds one | "Update from a USB drive." | M2 | systemd-sysupdate |
| Install on this device › † | Page, [lifecycle.md](lifecycle.md#installation) | shown when running from a USB drive | M2 | `hearth-install@` |
| About › | [About](#about) | — | M1 | — |
| *Reset* (section) | | | | |
| Factory reset › | Page, [lifecycle.md](lifecycle.md#factory-reset), danger row | "Deletes games, saves and settings." | M2 | `/var` reset |

## Controller pages

Pages of Settings > Controllers. T3. M1.

### Controller page

Opened from a controller row. Heading "Controller <n> · Test buttons". Content, top to bottom, start-aligned in the content column:

- A wrapping line of [ButtonGlyph](design-system.md#components) images, one for every button: D-pad up, down, left and right; A, B, X, Y; L, R, L3, R3; menu; view. Each is shown at rest in `bgElevated` with `textSecondary`, and lit (`focusFill`) while held.
- Rows "L2" and "R2", each with a ProgressBar without percentage and the value in percent.
- Rows "Left stick" and "Right stick", with the values "X <n> · Y <n>" in tabular figures.
- A line with the controller's name and battery.

Description: "Press buttons and move the sticks: each value changes when the controller reports it."

- Only events of this controller change the page; other controllers keep navigating.
- B leaves (pressing it proves it works) and returns to the controller row. HOME goes home. Every other button only lights its glyph.
- Controller disconnected while open: the page returns to Settings > Controllers, and the notice of [feedback.md](feedback.md#controllers) shows.
- Needs [raw input of one controller](technical-needs.md#raw-input-of-one-controller); until then the page is not shipped.

Hints: B Back.

### Change player order

T4 Stage, status bar: controllers. Opened from the row "Change player order". Title "Change player order". Body: "Press A on the controller for player 1", then "Press A on the controller for player 2", and so on for each connected controller. The control group lists "Player 1", "Player 2" and so on, each with the name of the controller that took the slot once it has pressed A. After the last controller, the stage closes and returns to the row. Hints: B Back. B goes back to the row and keeps the previous order. Player numbers are otherwise those of [feedback.md](feedback.md#controllers).

### Button layout

Heading "Button layout". Content: each button's [ButtonGlyph](design-system.md#components) with its meaning, as read-only rows:

| Glyph | Meaning |
|---|---|
| A | "Choose" |
| B | "Back" |
| Y | "Screen action, such as sort and filter" |
| Menu | "Options of the selected game" |
| Home | "Press: game menu and home. Hold: quick settings." |
| L, R | "Previous and next tab" |
| L2, R2 | "Jump by letter or page in the library" |

Unverified: this page restates [interaction.md](interaction.md#button-glyphs), and must change with open question 1 of [README.md](README.md#open-questions) (the glyph set for the controller family).

Hints: B Back.

## Storage

Settings > Storage. T3. M3. All values describe the console's data partition; no path is shown.

| Row | Value | Action |
|---|---|---|
| (header line) | "<used> used of <total>", then a [ProgressBar](design-system.md#components) without percentage for used space | — |
| Games › | "<size> · <n> games" | Page: every game, largest first, title left, size right; A opens [Remove a game](#remove-a-game); description "Games, largest first. Choose one to remove it." |
| Saves | size | read-only |
| Saves without a game › † | "<n> · <size>" (shown when any) | Page: one row per save, the game's last known title and size; A opens a T6 dialog "Delete the save of <title>?", "It can't be recovered.", Cancel (focused), Delete |
| System and other data | size | read-only: everything else on the partition (settings, logs, caches) |
| Free space | size | read-only |

- While sizes are measured, values read "Calculating…"; the bar appears with the first measurement. The page never blocks.
- **Almost full** (threshold in [feedback.md](feedback.md#storage)): a line in `warning` with the `warning` icon under the bar, "Storage is almost full. Remove games you no longer play." Full: "Storage is full. Games can't save until you make room." (unverified: what a game does when its save write fails needs a game host answer).
- Back and HOME as in the shared rules.

## About

Settings > System > About. T3. M1.

| Row | Value | Source |
|---|---|---|
| Version | "Hearth <version>" | `os-release` `IMAGE_VERSION` |
| Released | date | image build date |
| Processor | model name | `/proc/cpuinfo` |
| Graphics | renderer name | OpenGL renderer of the shell's context (unverified: readable names on every driver) |
| Memory | "16 GB" | `/proc/meminfo`, rounded to a marketed size |
| Storage | total size of the system disk | udisks2 |

Section "Legal information":

- **Legal notices ›**: a text page with Hearth's copyright, warranty disclaimer and the statement that product names belong to their owners and that Hearth is not affiliated with them. Text to be written by the project owner (unverified).
- **Open-source licences ›** (description "The licence text of each open-source component of the console."): a list of every component of the image, name left, licence identifier right ("Qt · LGPL-3.0-only"), alphabetical; L2 and R2 jump by letter. A opens the component's licence text.

Text pages (legal notices, a licence): body type, at most `readingWidth` wide, in the content column. Up and down scroll by one line with the [navigation repeat](interaction.md#navigation-repeat), L2 and R2 by a page; the scroll uses the spring tokens. Hints: B Back, L2 R2 Page.

The licence list names components, emulator cores included, by their project names. This is a legal obligation and one of the deliberate exceptions to checklist item 26 ([experience.md](experience.md#principles)); it is reachable only from About.

Back: from a text page to its row; from the list to the About row; from About to the System section. HOME: recent row, first tile.
