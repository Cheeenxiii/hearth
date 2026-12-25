# 0057: Games on a second drive: a drive Hearth prepares, mounted by udisks2, saves kept on the console

Status: accepted (2026-12-24). Amends [0018](0018-game-library.md) (games kept elsewhere than `/var/lib/hearth/library/`) and [0028](0028-updates-and-installation-by-systemd.md) (a second template unit that erases a disk). Moving a game between places is not built yet.

## Context
Games take up to hundreds of gigabytes and the console's own disk is often small: a handheld has a slot for a memory card, a PC a second disk or a USB SSD. The library of [0018](0018-game-library.md) knows one root directory, and [0031](0031-games-of-several-files.md) left games on a second drive to "Developer mode and polish", "whose directories move whole".

What exists sets the limits:

- Removable drives are only ever read, so they are always safe to unplug ([feedback.md](../design/feedback.md#usb-drives)): `mount_options.conf` has udisks2 mount every file system read-only.
- The library needs what FAT and exFAT lack: names told apart by case, files over 4 GB on FAT, hard links ([0041](0041-recipes.md)) and the exchange of two directories in one step.
- Opening the library marks a game whose files are gone as removed. A drive that is merely unplugged must not do that.
- A second disk may hold an image of Hearth, and nothing may take it for the system's own ([0019](0019-usr-image-and-state-partition.md)).

## Decision
### The drive
- **Hearth prepares it, and erases it for that.** A games drive has one partition of a type of Hearth's own (a GUID chosen once), with an ext4 file system. Nothing else is ever written to: a drive prepared by a computer stays a drive to import from, read-only. The player asks for it in Settings > Storage, on a drive the console lists there, and confirms a dialog that names the drive and its size and says that everything on it is erased.
- **systemd does it**, as the installation does ([0008](0008-no-in-house-privileged-code.md), 0028). `hearth-prepare-drive@<disk>.service` runs systemd-repart on the disk with definitions of its own. It refuses the disk the system runs from through the link that a udev rule makes for every other whole disk, the rule the installer has. A polkit rule lets the player's session start this unit. udisks2 could format it without a unit, but the right to do so on an internal disk (`modify-device-system`) covers every partition of the system's disk too.
- **udisks2 mounts it**, as it mounts the others. A udev rule on the type of the partition sets its options (`UDISKS_MOUNT_OPTIONS_DEFAULTS` and `_ALLOW`), which take the place of the read-only ones for it alone: `nosuid,nodev,noatime`, writable, and without `noexec`, since the programs of games run from there. The rule also has udisks2 mount it in `/media` (`UDISKS_FILESYSTEM_SHARED`): the apps that read drives see all of `/run/media`, where every mount is read-only ([0041](0041-recipes.md#the-drives-an-app-reads)). The sandbox of a game hides `/media`, but for that game. For an internal disk, a polkit rule grants `filesystem-mount-system` for that partition type only.
- **One name: the UUID of its file system.** The library knows the drive by it, whatever port it is in and wherever it is mounted. The player reads its model, as udisks2 gives it. The console records a drive that it finds prepared and without a games directory: one it has just prepared, even if the shell ended meanwhile. Two drives with one UUID, a copy of the other, are not told apart: the first one connected counts.
- Several drives can be prepared. The console's own storage is a place like them, the only one that is always there.

### The library
- **A place** is the console or a drive. `PlaceId` names it, and `Library` is told when a drive comes, with where it is mounted, and when it goes. Under the root of each place are `games/<game id>/` and `incoming/`, with the content 0018 and 0031 give them, so that a copy still enters `games/` in one rename, and an update still exchanges two directories, on one file system.
- **One way to ask.** `Library::game` gives the files of a game, or none while its drive is away, and `Library::free_space(place)` what is free in a place. The library alone knows the directories of each place: nothing else builds their paths.
- **The database stays one, on the console.** Two new tables: `drives` (UUID, model, size) and `drive_games` (game, drive). The row of the game in `games` keeps `installed` for the console's own storage: it is 0 for a game on a drive, and a game is on the console when it has either. The previous version, after a rollback, so sees a removed game and changes nothing; if the player imports it again there, the console's copy counts from then on, and the one on the drive is deleted when the drive comes back.
- **A drive that connects is reconciled** as the console's storage is when the library opens: a game recorded there whose files are gone is removed, a change that was cut short is completed, and `incoming/` is emptied. A game directory without a record is left in place and never deleted.
- **A game is in one place.** Its id, record, history and settings do not depend on which.
- **The cover of a game on a drive is on the console**, in `library/covers/`, so that its tile keeps it while the drive is away.
- **Saves never leave the console.** Neither do those of apps nor what an engine keeps. An unplugged, lost or erased drive costs no save, which is what lets Hearth treat it lightly.

### Choosing a place
- Settings > Storage has "New games go to", with the console and each prepared drive that is connected. It starts on the console, goes to a drive the player just prepared, and falls back to the console while its drive is away. An import, a recipe and every transfer use it, checked against the space of that place; the list of transfers counts the room per place ([0051](0051-one-place-to-add-games-and-apps.md)).
- The 512 MB kept free are for saves, so they are kept on the console only.
- The options of a game have "Move to <place>" for each other place that is connected. The game is copied into the `incoming/` of the other place and synced, enters its `games/`, the record changes, then the old directory is deleted. A power cut leaves the game whole in one place, and the leftover goes when that place is next reconciled: it is a directory of a game recorded elsewhere. A move is an entry of the list of transfers, stopped and never paused, like a copy from a drive. A file that another game shared through a hard link is copied.

### When the drive is away
- **Its games stay on home and in the library**, with their play time. The tile is dimmed and shows the `hard-drive` icon, and A shows the notice "Connect the drive <model> to play this game". Removing or moving such a game is not offered, since its files are out of reach.
- **It goes while a game plays from it**: the game cannot go on. The shell closes it and says "<title> was closed because its drive was removed". Its save was committed at the latest 5 s after the game wrote it ([0013](0013-game-saves.md)). A copy or a move that writes to the drive ends as one whose drive was removed.
- **Settings > Storage lists each drive**, connected or not, with a page: its games, "Eject" while it is connected and the player can take it away, and "Forget this drive" while it is not, for one that is lost or was erased. Forgetting removes its games from the library as Remove does, saves and history kept, after a dialog that says so. "Eject" unmounts it, once no game that runs from it is open: Hearth asks to close it first, as it does before removing a game. Pulling the drive without it is safe for what was synced, since every game enters `games/` whole.

### Not decided here
A drive prepared by another console: its games have no record here, so the console offers only to erase it, and says that it holds games that this console does not know. It is mounted as the others are, and nothing is written to it. Taking it as it is needs each game's record beside its files.

## Alternatives rejected
- **Writing to the player's own FAT or exFAT drive, beside their files**: none of the guarantees above, and drives to import from would no longer be safe to unplug.
- **A library with its own database on each drive**: history, favourites and titles would come and go with it, and one game could have two.
- **One storage over both disks** (LVM, btrfs over two devices): losing the second drive would lose the first, saves included.
- **Hiding the games of a drive that is away**: the player would think them deleted, and import them again.
- **A symbolic link in `games/` for each game elsewhere**: the state of a drive would be guessed from broken links, and the sandbox of a game would have to follow them.

## Consequences
- A drive that Hearth wrote is no longer always safe to unplug during a copy or a game; the design says so where it happens, and "Eject" exists for it.
- Computers other than Linux ones do not read the drive and may offer to format it.
- To prove in a VM: a second virtual disk prepared from Settings, a game imported to it and played, the disk removed during play and the save found, the console restarted without it and then with it.
- Unverified: whether a USB drive that comes back after sleep keeps its mount on every machine; the speed games need from a memory card.

## What would change it
Players who carry a drive between two consoles; games so large that moving one whole is felt.
