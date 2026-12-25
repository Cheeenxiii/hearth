# 0091: The preparation tool: packages made on a computer, with the console's own readers

Status: accepted (2026-12-25); what is not built yet is at the [end](#order). Completes format 1 of the packages of [0018](0018-game-library.md) with the key `folder`, and gives [0070](0070-one-home-of-paired-devices.md) the member that a computer is.

## Context
Games reach the console from a USB drive as they are: files, archives, folders of Windows games ([0018](0018-game-library.md), [0031](0031-games-of-several-files.md), [0037](0037-the-engine-for-windows-games.md)). A `.hearth` package adds a title, a cover and a check of integrity, but it is written by hand today, with a ZIP program and a text editor. Some things are easier with a keyboard and the player's files at hand: naming games, giving them covers, gathering the discs of a set, applying a translation that players made ([#272](https://github.com/hearth-console/hearth/issues/272)).

The milestone "Preparation tool" is a program for the player's computer that does this, then sends the games. Two risks come with it: a second reader of games that disagrees with the console's, and a console that ends up needing a computer.

No version of Hearth has been released, so a package of format 1 exists nowhere outside the project.

## Decision
### One program, never required
- **`hearth-prepare` runs on Windows and Linux.** It only reads the player's files, and writes in the folder they name. It needs no installation, no account and no network, and downloads nothing.
- **The console never needs it.** Whatever imports as it is today still does, and no text of the console's interface asks for the tool.
- **It holds no game, no key and no cover**, and offers none.

### The console's own readers
What finds and reads games on a drive leaves `hearth-library`, and the tool is made of the same code:

| Crate | Holds | Used by |
|---|---|---|
| `hearth-game` | Ids of games and systems, the rules on names | everything below, and `hearth-games` |
| `hearth-game-files` | Finding games in a folder; reading packages, archives, discs, folders of Windows games, covers; titles and the catalog | `hearth-library`, `hearth-prepare` |
| `hearth-library` | The database, the import, the profiles, the installers | the shell |
| `hearth-prepare` | Writing packages, covers and patches | the player's computer |

The first two build on Windows and know neither SQLite, D-Bus nor systemd. A `.chd` is read in a process of its own there too ([0018](0018-game-library.md)): `hearth-prepare-disc`, held by the limits of a job object on Windows, and by those of the process on Linux.

### A package
- **Read back before it appears.** The tool writes a package under a temporary name, finds the game in it with the console's code, and compares the title, the system and the SHA-256 of every file with what it read from the player's. Only then does the package take its name. One that is already there is never replaced without being asked.
- **The same game as the files.** The id is made of the data files ([0031](0031-games-of-several-files.md)), so a game imported from its package finds the saves of the one imported as it was. A test compares both in the real library.
- **The same bytes from the same files**: no date, no name of a computer, no path, on Windows as on Linux.
- **Stored or deflated, file by file**, by what its first MiB gains: music, films and `.chd` are not compressed twice.
- **Named by its title**, without what a file system of a drive refuses. Of several games with one title, such as one game on two consoles, the next ones have their system in their name; the same game found twice is prepared once.
- **Everything the console imports from a drive as files**: cartridges, discs, sets of discs, folders of Windows games. Not:
  - the installer of a Windows game, which the drive takes as it is, and which only the console can run ([0054](0054-installers-of-windows-games.md));
  - a game of more files than the console reads in an archive ([0018](0018-game-library.md)): the tool says to copy its folder;
  - a recipe, which is a package already, made by its author with `hearth-recipe`.

### Windows games in a package
A Windows game is a folder, whose files the program finds by itself, so its package has to say which entries are the game:

```toml
format = 1
title = "Star Quest"
system = "pc"
game = "game/bin/quest.exe"
folder = "game"   # only for "pc", and required there: all of it is the game
```

The rules of a folder on a drive apply to it: what computers leave behind is passed over, and names that clash or that the console cannot keep refuse the package. A larger `format` would only have told a version of Hearth that does not exist.

A `.chd` in a package was already allowed alone, its manifest naming the system. A set of them now is too, by the same trust: what the file holds is checked by the engine at the first start, as for one alone.

A folder that the player points at may be the game itself, unlike the root of a drive. A folder of downloads with a program in it looks the same, so when such a folder holds other games too, the tool names them and asks which is meant, rather than pack what the player never chose.

### Titles and covers
- **Title**: the player's, then the package's when a package is prepared again, then that of the catalog, then the file's name, as on the console. The lists of the catalog are beside the program; without them, only the names of files remain.
- **Cover**: the player's image, or the one found with the game. One that the console accepts goes in as it is. Another (WebP, GIF, BMP, too large) is made again, whole, as a PNG, or as a JPEG when it would be too heavy. Nothing is cropped or drawn over.
- **None is fetched**: no source of box art lets Hearth redistribute it ([0018](0018-game-library.md)), and the player's own images need no service.

### Patches
The tool applies a patch that players made to the player's own game: IPS, UPS, BPS, VCDIFF (xdelta3) and PPF, on a cartridge, on an uncompressed disc in one file (`.iso`), or on the first track of a `.cue`. A patch counts the bytes of the disc, so a `.chd` or a `.cso` is refused, with what to turn it into.
- **The result is another game**, with its id, its saves and its title, beside the original on the console. A save of one is not promised to work in the other.
- **UPS, BPS and most VCDIFF patches say which file they are for**, and another one is refused. IPS and most PPF patches do not, so the tool says that nothing vouches for the result. It says the same of a VCDIFF patch that may lack its end, which the format does not mark.
- **The 512 bytes that copiers put before a cartridge** are left out where a checksum shows them. Nothing in an IPS patch says whether it counts them, so the tool names them as what to look at if the game does not work.
- **Patches are read as hostile**: sizes are bounded before anything is allocated, and the original is never written to.
- **Neither a set of discs nor a Windows game** takes one here. The updates of a Windows game are the console's ([0055](0055-updates-and-add-ons-of-imported-games.md)).
- **Hearth ships, lists and links to no patch.**

### Sending and sharing
After "Local sync", with its protocol and its pairing, and none of its own:
- **The computer is a member of the home of the kind "computer"** ([0070](0070-one-home-of-paired-devices.md)). It learns the names of the consoles and of the home service, never a save, a profile or who plays what.
- **It sends**: a package is offered to a console, which shows it, asks, and imports it with the checks of a USB drive.
- **It shares**: the player names a folder of packages, and "All my games" lists it while the program runs. The player picks with the controller, on the console.
- **Nothing listens until the player pairs the computer or shares a folder**, and nothing does once the program is closed.
- **A USB cable** ([#241](https://github.com/hearth-console/hearth/issues/241)) would be a network link that carries this same protocol. It comes later, and no exit criterion waits for it.

### Its interface
A command comes first: it is what the tests drive, and what the window calls. Then a window in Qt Quick with Hearth's design module, as [Hearth's apps](0052-hearths-own-apps.md) already have on Windows. This is a program for a keyboard and a mouse, outside the console, and falls under exception (a) of the [controller rule](../design/experience.md#principles).

## Alternatives rejected
- **A page in a web browser**, with no program to install: it holds a disc in memory or needs an interface that not every browser has, cannot listen to a console, and would need the readers built a third way.
- **A script with ZIP and image programs**: it would accept files that the console refuses, and the player would learn it in front of the television.
- **A second reader written for the tool**: the same, slower to notice.
- **The whole of `hearth-library` on Windows**: a database, a session bus and a service manager for a program that writes a file.
- **Format 2 for the packages of Windows games**: it would tell apart two formats of which one was never published.
- **Patches applied by the console** when a patch lies beside a game on the drive: a rule on file names to learn, and a game that changes at the import without a word.
- **A patched game that keeps the id and the saves of the original**: a translation often moves what a save points at, and the player would lose one without having chosen.
- **macOS**, for now: the crates have nothing against it, but nobody would test it.

## Consequences
- A new kind of file is added in `hearth-game-files`, for the console and the tool at once.
- CI builds and tests the first two crates and the tool on Windows, when one of them changes.
- The tool is released with Hearth, with the notices of what it links and the lists of the catalog ([0039](0039-licence-notices-from-the-build.md)). The way it is signed for Windows is open: an unsigned program gets a warning there.
- A game that a patch changed is not in the catalog: its title is that of the original, unless the player writes one.
- The size of the patched file is needed beside the package while it is made.

## Order
1. Packages, covers, titles and patches, as a command. Built.
2. The window, once its pictures are settled.
3. Sending and sharing, after "Local sync".
4. Perhaps one more page, designed by "Games of a computer": whether Sunshine is there, and which games of the computer it lists.

The milestone ends when:
- on Windows and on Linux, the tool prepares a cartridge with a title and a cover, a set of discs, a Windows game and a patched game, and the files of the player are unchanged;
- in a VM without a network, the console imports the four from a drive with a controller alone, each with its title and its cover, plays them, and refuses a damaged one;
- on two VMs on a network without the Internet, a paired computer sends a game that the player accepts with the controller, then shares a folder from which another is picked; both play with the network cut; a computer that is not paired is refused, and a folder no longer shared is no longer listed;
- every scenario of the console passes without the tool.

## What would change it
A source of covers whose licence allows them to be fetched; a game of more files than a package holds, common enough that copying its folder annoys players.
