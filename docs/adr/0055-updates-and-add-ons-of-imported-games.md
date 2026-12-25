# 0055: Updates and add-ons of imported games: a new state of the game beside the previous one

Status: accepted (2026-12-24). Completes [0054](0054-installers-of-windows-games.md), and amends [0031](0031-games-of-several-files.md) (a game's files can be replaced), [0037](0037-the-engine-for-windows-games.md) (the registry a player already has) and [0018](0018-game-library.md) (a Nintendo 3DS title that is not a game). The part on Windows games is built; Nintendo 3DS games are planned for "More consoles".

## Context
A game the player imports can get a patch or an extension later. Three records left this open: [0031](0031-games-of-several-files.md) has no rule to replace part of `content/`, [0037](0037-the-engine-for-windows-games.md) found that the registry of a player hides what a later installer writes, and [0054](0054-installers-of-windows-games.md) refuses such installers. Recipes and Hearth's own apps have their updates ([0041](0041-recipes.md#updates), [0052](0052-hearths-own-apps.md)), and those of a store's games belong to the record of each store.

What a player can bring depends on the console the game was made for:

| Games | What exists | What says which game it is for |
|---|---|---|
| Windows, from an installer | Installers of a patch, of an extension or of a whole newer version | Nothing exact. Those of Inno Setup state the name and version of their product, readable without running them |
| Windows, from a folder | The folder of the newer version | Nothing exact |
| Nintendo 3DS | Titles for an update and for add-on content (`.cia`) | The number of the title, whose low half is that of the game |
| PSP | Add-on content, which its maker encrypts | Not studied |
| Cartridges, PlayStation, DS | Nothing from their makers. Players make patches of their own | [#272](https://github.com/hearth-console/hearth/issues/272), in the preparation tool |

Trials outside the repository, with Wine from the pinned Proton, started without its script, the `null` display driver of 0054, and overlays mounted without privileges. The installers were written for the trial, with NSIS and Inno Setup:

| Tried | Result |
|---|---|
| A patch run with the game's layer below it and an empty one above | It found the game through the registry. The upper layer held the changed file, and hid the one the patch deleted |
| The same patches without the game | Both ended with a status other than 0, as their scripts asked, and changed no game |
| A whole newer version, run over the game with its extension | The game at the new version, the extension still there |
| A player who had played before the patch and the extension | Files seen, registry entries not: what 0037 foresaw |
| The registry before and after, compared value by value | The entries of the patch, and others about devices, under `System`, that change at every start of Wine |
| Those changes made in the player's registry, unless the player had changed the same value | Read by Wine. The player's language was kept. Undoing the extension's removed its entry only |
| The [rule](#the-registry) below for the registry, applied to those files | Right for a player who played before the update and for one who first played after it, forward and back; done twice, the same result |
| The two layers put together as one, with hard links | The same files as through the overlay, those hidden in the system layer included. 0.4 s for 50,000 files |
| An installer that renames a folder of the game | Refused by the overlay: the folder keeps its name |

The finished engine was then tried with the same Proton, through its own commands:

| Tried | Result |
|---|---|
| A patch of NSIS, and a patch and an extension of Inno Setup | Installed over the game. Files replaced, deleted and added as their scripts asked |
| Two players, one who had played and chosen another language and one who never had, on the game updated, then on its previous version | The entries of the patch came for both and left for both. The language chosen stayed |
| An MSI package that takes the place of an older version | It never ends: see [Consequences](#consequences). Installed right when another program of the same Wine had opened the desktop first |

Unverified: the patches of a store, those of Windows Installer (`.msp`), which the import does not recognise, and everything about the Nintendo 3DS beyond reading the source of its core.

## Decision
### What the player sees
- **What is brought for a game goes into that game.** It keeps its id, so its tile, its saves of every player, its play time, its favourite and its buttons. It never gets a tile of its own.
- **In the import**, its row says "For <title>", with the cover of that game. For a Windows game Hearth cannot tell a patch from an extension, so it uses the same words for both; for a Nintendo 3DS game it can, and says "Update" or "Add-on".
- **The details of the game** gain the version when it is known, the list of what was added, each with its name, its version if it states one and its date, and, under "Previous version", the rows "Go back to it" and "Delete it", with the size this frees. The last two show only while there is one. The list and these rows have a page of their own, opened from the details, which keep one row for them.
- **It is for every player** of the console, as the game is.

### Which game it is for
**For a Nintendo 3DS title the answer is exact**, and one whose game is not on the console is "Not imported", with the name of what is missing.

**For a Windows game it is a guess, which the player can correct.**
- The name of the product, or else of the file or folder, is cleaned of versions and of words such as "setup", "patch", "update" or "DLC". It is compared with the title of each Windows game and with the name its installer registered.
- When the names are equal, the row is for that game. It is too when the name starts with that of the game, no number follows, and a word that says it adds to a game was there, such as "patch" or "DLC", but not "setup", which a whole game has too. Neither "setup_quest_2" nor "Quest 2 Update" is so taken for "Quest".
- On any row of a Windows game, the player can choose another game, or "A new game".
- What the present state holds is "Already on the console", by the digest of its files (0031), and so is what the previous state holds, while it is kept. What was undone by going back, or went with a removal, can be added again: the check of name and size of 0018 does not apply to it.
- An installer that was run as a new game and leaves none is not a failure yet when its name says that it adds to a game: the result says to choose which game it is for, which is done in the list of what the drive holds. One that fails without such a name is held for the player, as in [0056](0056-a-pointer-moved-by-the-controller.md).

**A wrong choice is refused, or can be undone.** What an installer writes is kept only when all of this holds; otherwise the row reads "Doesn't go with <title>" and the game is as it was:
- it ended well;
- it changed something in the game's own folder;
- it added no shortcut to a program outside that folder, which would be another game.

The game's own folder is the one registered for Windows' list of programs, or else that of its program, without a last `bin`, `System` or `Binaries/Win64` (0037). A folder above it, such as one that a store makes for all its games, does not count.

A folder that Hearth matched by its name must also hold a program at the same path as the game's. One the player matched by hand is accepted when it is the folder of a game. What passes by mistake is undone by going back.

### How it is applied
- **From an installer, over a game from an installer.** The installer runs as in 0054, silently, without a display or a network, with the game's `setup/` below it and an empty layer above. Whether it is a patch, an extension or a whole newer version makes no difference.
- **From a folder, over a game from a folder.** The new folder replaces `content/` whole. A file that is the same at the same path is linked, not copied.
- **Never across the two**: the files would not be where the game's saves expect them. A folder that holds only the files to replace is not recognised.
- **Several for one game**, in one import, go in the order of their names, numbers compared as numbers, those that say "DLC" last. When one fails, those before it are kept and those after it are not tried. What is kept makes one step, so going back undoes it all.
- **The program that starts the game** stays the same, unless it is gone or the installer made a shortcut to another one in the game's own folder. It is then chosen as 0054 does.
- **A game that is open is not changed.** The import passes over what is for it, and its result says to close the game first. Importing it again then takes one button, since an import from a drive leaves nothing behind to go on from. The game cannot be opened while the change is made.

### One state, and the previous one
- **The engine always finds one whole game**, in `content/` or `setup/`, as today. The layer an installer wrote is not stacked at each start: it is put together with the one below, by hard links, into a new `setup/`. What hides a file is kept, since the system layer may have that file.
- **`additions.toml` describes a state**: what was added, with the digest of each, the version and the program to start. The [entries of the registry](#the-registry) are in `registry.toml`, inside `setup/`, where the engine finds them with the files they go with. The database holds a copy of the program and of the size. Opening the library makes it again from the file, before any game can start, as 0041 does with `recipe.toml`.
- **The previous state is kept in `previous/`**, with its own `additions.toml`, until the next step replaces it or the player deletes it. The files that both have take their space once. Links are safe because neither state is ever written.
- **Deleting it** moves it to `incoming/` in one rename, as 0031 does for a game, so it is there whole or not at all.
- **A step is one exchange.** A whole directory for the game, `previous/` and cover included, is made in `incoming/` and synced, then changes places with the one in `games/`, as in 0031. A power cut leaves one or the other.
- **Going back** is done the same way, with a directory linked from `previous/`, which then has no `previous/` itself. It is one step, never more. To have the newer version again, the player imports it again.
- **A game on a drive for games ([0057](0057-games-on-a-second-drive.md)) changes there**, wherever new games go now: links and the exchange need one file system. While that drive is away, nothing is offered for the game, and what was for it is not imported; the rest of the import goes on. A change that a power cut or a removal cut short is completed when the drive is connected.
- **Space.** A large game whose new version changes everything takes twice its size until its previous version is deleted, and three times while a second such version is put in place. When an update fits only without the previous version, the player deletes that first, on the page of the game: the import never deletes the only way back.

### Saves
- **No step changes a file the game saved.** Only the registry follows, by the rule below. A file of the game that the player's copy has changed keeps hiding the one an update brings, as 0037 and 0041 say.
- **Going back does not take the save back.** A save made with the newer version may not open in the older one. The dialog says so, and that it is kept: with the update put back, it opens again. Returning to an earlier save is for the history of [0046](0046-saves-and-profiles-across-consoles.md) (Local sync).

### The registry
- **A state lists the entries that installers changed**, the one that brought the game included, each with its value before any of them and its value now, for the user's part and for `Software`. The rest describes the machine, and is left out. Wine is started once over the game before the installer, so that what a newer Proton refreshes is not taken for the installer's work.
- **Each player's save holds a copy of the list its registry was settled with**, in `{save_dir}`. It is written before Windows runs for the first time.
- **When the list of the game is another one**, the engine settles the registry at the player's next start, before Windows runs. A value that is still the one of the old list takes that of the new list, or the one from before any installer when the new list lacks it. An entry the old list lacks counts there with its value from before any installer. Any other is the player's choice, and stays.
- **The same rule serves every case**: an update, going back, a game removed and imported again at another version, a save that comes from another console.
- **A power cut costs nothing.** The new list is first written and synced beside the player's copy. Each registry file is then replaced whole, and last the new list takes the place of the copy. A start that finds such a list finishes that change first, which gives the same result when done twice, even if the game has another list by then. Only then does it compare the copy with the game's.
- **It is written as text**, in Wine's own files. Their first line names their version: with one that the engine does not know, it changes nothing, and the game does not start rather than start half updated.

### The version
- **For a game from an installer**, it is the one the game registers for Windows' list of programs. A patch that does not raise it leaves an old number, so the list of what was added is always there too.
- **For a folder**, none: the version written in a program is often that of the tool that made the game. The details show the date.
- **For a Nintendo 3DS title**, its own number.

### Nintendo 3DS games
- **A `.cia` that holds an update or add-on content is recognised**; one that holds a game still is not. One that is encrypted is refused as the games are (0018).
- **It is unpacked by the library**, below the directory of the game, with `previous/` as above. The engine binds it read-only where the core looks for installed titles. The core then starts the game with its update by itself, as its source reads.
- **A version of Hearth that does not know them** can come back after a failed update of the system. `additions.toml` has a `format`, and a game whose format is unknown is not started: it reads "Needs a newer Hearth".
- **It comes with "More consoles"**, whose Wii U has titles of the same kind.

## Alternatives rejected
- **Layers stacked at each start, one for each update**: nothing to put together, but a mount that grows, files hidden for good that nothing deletes, and a second layout for the engine to know.
- **Writing into the game's directory**: a failure or a power cut leaves half a game, and nothing to go back to.
- **A full copy of the game before each update**: the space of the game twice, even for a small patch.
- **Keeping every earlier state**: a list of versions to manage. A player who goes back wants the one that worked yesterday.
- **Finding the game by running the installer over each one**: minutes for each, and a whole newer version installs over any of them.
- **A journal of the changes made to each registry, undone in reverse**: a player who first plays after an update has none, and a power cut leaves it wrong.
- **Replacing each player's registry with the game's**: loses the settings the player chose.
- **Running the installer again for each player**: needs the installer kept, and each player to wait.
- **Folders of loose files laid over a game**: nothing says which game they are for, nor that they belong there.

## Consequences
- 0031's question on updates is settled: `content/` is replaced, never written.
- `hearth-pc` gains the reading and writing of Wine's registry files, with tests on files that the pinned Proton wrote. The [engine manifest](../../protocols/engine-manifest.md) will say how an installer is given the game below it.
- A patch that needs an earlier one fails alone, and says only that it doesn't go with the game.
- An installer that renames a folder of the game may leave it as it was without saying so. It is a known limit: how many patches do so is to be measured on real ones before "Developer mode and polish" closes.
- The database remembers every digest a game ever had, even once the game is removed, as it does those of discs, but for those that the player undid by going back. A newer folder that once updated a game is imported as that game, and finds its saves.
- A game updated on one console and imported whole at the newer version on another has two ids. The record of "Local sync" decides whether those digests bring their saves together, as they do for sets of discs.
- A patch made for an installed game does not work on the same game brought as a folder, since it finds no entry in the registry. The help of the import says to bring the newer folder.
- Sending a game to another console (Local sync) sends what was added with it, and not `previous/`.
- An MSI package that removes an older version of its product blocks with the pinned Proton (`11.0.20261204`). Windows Installer starts itself again and waits without reading its messages, while the second one sends a message to the desktop, which belongs to the first. The desktop should belong to Wine's `explorer.exe`, but a fix for two games in `win32u` (`style_fixup_workarounds`) makes `explorer.exe` look for the desktop before it creates it. The game keeps its version, and the import says that the installer asks a question. It is a known limit until Proton corrects it: try again when its version is raised.
- To prove on a console: installers of a store; a change of Proton between an installation and its patch.

## What would change it
Most patches of stores failing without a window; Wine changing the format of its registry files; games so large that one previous state is too many.
