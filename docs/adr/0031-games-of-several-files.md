# 0031: Games of several files: a directory per game, one id over its data, copies that resume

Status: accepted (2026-12-22), amended by [0041](0041-recipes.md) (ids, `setup/` and updates of what a recipe installs), by [0051](0051-one-place-to-add-games-and-apps.md) (what comes over a network resumes by itself), by [0054](0054-installers-of-windows-games.md) (a game may have `setup/` and no `content/`), by [0055](0055-updates-and-add-ons-of-imported-games.md) (updates of installed games) and by [0091](0091-the-preparation-tool.md) (sets of `.chd` in a package)

## Context
[ADR 0018](0018-game-library.md) stores a game as one file named by its SHA-256. PC games are directories of up to hundreds of gigabytes and tens of thousands of files, some of them laid down by an installer. PlayStation games are a disc in one file (`.chd`) or a `.cue` naming its tracks, sometimes over several discs. The id names the saves of every player ([ADR 0029](0029-player-profiles.md)) and the layout is on every console from the first release, so both are settled before it.

Measured in a cloud container on ext4, with files of 16 KiB: 5,000 files took 1.2 s to write with a sync each and 0.18 s with one sync of the file system; deleting 50,000 took 5 s. The Wine prototype measured SHA-256 at 0.76 GB/s on one core, about a minute for 50 GB: affordable during a copy, not as a second pass over a drive.

## Decision
### Identity
- **Data files make the id.** A file is either *data* or a *side file*, which describes the data or its layout (`.cue`, `.m3u`, `.sbi`). The id of a game with one data file is the SHA-256 of that file, so every id given so far stands, and a game keeps its id with or without a `.cue`. The id of a game with several is the SHA-256 of `hearth game 1\n` followed by the SHA-256 digests of its data files, as 32 bytes each, in ascending order, repeated digests included.
- **Names are not in it.** Renaming a track or a folder on a computer keeps the saves.
- **What the player brings, not what results.** A game laid down by an installer takes its id from the installer's files, all of them data: two runs of one installer may write different dates or paths.
- **An id is given once.** A game that changes on the console, by an update or an added disc, keeps the id it was installed under. A set of discs that holds every data file of a game already known, as when disc 1 was imported alone first, is that game completed: it replaces the content and keeps the id. This applies to sets of discs only; a PC game that contains another is another game.
- **Which game a set completes.** A known game is one that was ever on the console: a removed game keeps its record and its saves, so it can be completed too. A set can hold the files of several, as when each disc was imported alone. One already whole on the console is left as it is, and the set counts as already there. Otherwise the set completes the one with a save, of any profile; then the one with the most data files; then the one of the earliest disc. The others stay as they are, with their saves. A game on the console keeps its title, and its cover if it has one. A set that lacks a data file of a game is another game.
- **How it is replaced.** The new directory and the old swap places in one step (`renameat2` with `RENAME_EXCHANGE`), inside the transaction that writes the record. A power cut between the swap and the end of the transaction leaves the old record over the new files: the game then opens as before or, if the new files have none under the name of its entry file, as when it was one file, shows as removed until it is imported again. Its saves are not touched in any case.

### Storage
- A game of one file stays `games/<game id>/game.<extension>`. Any other is `games/<game id>/content/<relative path>`, beside its `cover.<png|jpg>`. The `games` table has a column `entry`, the path below `content/` of the file the engine opens; it is empty for a game of one file.
- `content/` is never written after the installation. The game's unit binds the whole of it read-only, and `{content}` is the absolute path of the entry. A game that writes beside its program gets an overlay whose upper layer is in the player's `{save_dir}`, set up by its engine (the prototype of PC games ran one without privileges inside a game's unit).
- `content/` and `setup/` belong to the user the session runs as, like everything the library writes: an overlay over a directory of another user cannot be written to.
- What an installer leaves outside the game's directory (registry, shared libraries) belongs to the game, not to a player: `games/<game id>/setup/`, written during the installation only and deleted with the game. Its content, and the arguments and working directory of a launch, are for the record of the PC engine.
- Paths keep the case and spelling the game expects: those of its folder, or those its `.cue` or `.m3u` writes, whatever the case on the drive. A path that is absolute, leaves the folder, uses `\`, is longer than 1,024 bytes or is not UTF-8, and two paths that differ only by case or of which one is a folder of the other, make the game "Not a recognised game". A symbolic link or a special file is not a file of the game: the game lacks it. Of a folder copied whole, only what computers add is left out: `._*`, `.DS_Store`, `Thumbs.db`, `desktop.ini`.

### Finding the files
A reader per format turns an entry file into the list of files the game needs, each with its path on the console and whether it is data, and the names it could not find. It sees a folder through one interface, whether on the drive or inside a ZIP archive, so an archive and a package hold games of several files with no change to package format 1: `game` names the entry. That of a Windows game names its folder too ([0091](0091-the-preparation-tool.md)). A game with a missing file is "Damaged file". A sheet names at most 99 files, the tracks of a disc, and the games of one archive list 10,000 at most, since its sheets may all name the same ones. The scan reads the side files only and still hashes nothing; a candidate's size is that of all its files.

### Discs
- **A disc** of the PlayStation is a `.cue` with its tracks, or a `.chd`. A `.sbi` of the same name beside it, whatever its case, is copied with it, under that name and the lowercase extension, where the engine looks for it. It is a side file, and a `.chd` with one is a game of several files. A disc already on the console does not gain a `.sbi` by a new import: the game has to be removed first, which keeps its saves.
- **A `.m3u`** lists the discs of a set, one per line, in order; empty lines and those starting with `#` are left out. The discs may be in folders below its own, and a track is relative to its sheet. What it names, as far as the 100th, is not listed as a game, even when the list itself is refused, since a disc imported alone by mistake would start a second save. A list that names no disc, such as one of music, is ignored; one that names a disc and something else, the same disc twice, more than 99 discs, or the disc of another console, is "Not a recognised game". One larger than 64 KiB is ignored. In an archive its discs are `.cue`, since a `.chd` is not read there; in a package they may be `.chd` too, whose system the manifest names ([0091](0091-the-preparation-tool.md)).
- **A set without a `.m3u`** is two discs or more, in one folder of the drive or of an archive, 99 at most, under names the console can keep, with the same extension and the same name but for "(Disc 1)", "(Disc 2)", whatever the case. A missing number does not divide it: the discs there make the game, and the whole set completes it later. Two discs with one number have no order, and stay separate games, as do discs in separate folders or archives, and those of the PSP, whose engine opens one disc. When a disc is refused, so is the set, under the name of that disc.
- **The import writes the list** the engine opens, from the names alone: under the name of the `.m3u`, or `game.m3u` without one. The engine so never meets a byte order mark or a comment that it reads otherwise.

### Copying and resuming
- One game is staged at a time in `incoming/`, hashed while copied, then moved into `games/` in one rename, as for one file. A directory under `games/` is still always a whole game.
- **Checkpoints.** Once 64 MiB are copied since the last one, at the end of a file, and when the copy ends, the file system is synced once (`syncfs`), then the files finished since are recorded in the database with their digests, under a key made of the paths and sizes of all the game's files, and of the modification time of each, or its CRC-32 in an archive. A file changed on the drive with the same size and time would go unnoticed, as with any copy tool that does not read both sides. A sync per file would dominate the copy of a game of many small files.
- **What resumes.** A copy cut short by a drive removed or that fails to read, a crash or a power cut is kept. When the player imports the same files again, those recorded are kept and the others copied. A file cut in the middle starts over. The bar starts from what is already there, which the time left does not count. Nothing asks the player to resume, and nothing resumes without them.
- **What does not.** Stopping the import, a full storage and a file whose size changed discard the copy. One copy is kept at most: starting another game of several files discards it. An installer that is cut short starts over.
- **It costs the player nothing.** The space of a kept copy counts as free unless an import runs, and an import that needs it deletes it first.

### Deleting
Removing a game moves its directory out of `games/` in one rename, as for one file, so it is never half there. Deleting the directory takes seconds for a game of many files, so `Library::open` no longer deletes what a crash left in `incoming/`: the shell clears it on a worker thread once Home is up, and a console with a half-deleted game starts as fast as any other. An import or a removal started meanwhile waits for it.

### Space shown
The size of a game is the sum of its files, everywhere: import list, details, storage. A cover is not counted, nor is a save, which the storage page lists apart. The check before a copy rounds each file up to the file system's block and keeps the 512 MB reserve, so a game of many small files is not accepted and then cut short.

## Alternatives rejected
- **The digest of a list of paths, sizes and digests**: a renamed folder loses its saves, and nothing the player sees explains it.
- **The digest of the program alone** for PC games: games made with the same engine often ship the same program.
- **An id drawn at random at import**: a game removed and imported again, or imported on a second console, would not find its save.
- **One archive or disk image per game** (squashfs, EROFS): one file to hash and move, but it doubles the writes, mounting needs privileges or FUSE for each game, and an installer has to run before it anyway.
- **One-file games in `content/` too**: one layout instead of two, but a directory and a column for each game that has no use for them, and games already imported to move.
- **Resuming inside a file**: needs the state of the hash saved or the start read again, to win minutes on the largest files only.
- **Resuming by itself when the drive returns**: a copy of an hour the player did not ask for again.

## Consequences
- The first readers are those of discs. PC game folders and installers bring their own with the engine that plays them.
- `hearth-games` binds a directory or a file, and the [engine manifest](../../protocols/engine-manifest.md#game-ids) states the new id rule.
- The same disc as a `.chd` and as a `.cue` has two ids, so two saves.
- The digests of the data files of games on discs are in the database (`disc_files`), whether the game is on the console or not. A game without that record, imported by an earlier version or found again after the database was lost, is completed when it is a disc with one data file, whose digest is its id. A set that holds any other is a new game, and the saves of the earlier one stay under its id: importing it as it was brings them back.
- A set that completes a game while it is played takes away the files the game was started from; its save is not touched.
- A portable PC game that wrote settings or logs in its own folder on a computer has another id than a clean copy.
- A game of several files whose row a damaged database lost stays in place, not listed, until it is imported again, as [ADR 0018](0018-game-library.md) states of a game the catalog does not know. A row of `kept_files` that does not decode counts as a file not copied yet.
- No version of Hearth has been released, so the database changes without a migration: one written before this record is set aside as a damaged one is, and the games the catalog does not know are imported again.

## What would change it
Games on a second drive (Developer mode and polish), whose directories move whole; single files so large that starting one over is felt.
