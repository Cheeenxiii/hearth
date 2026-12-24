# 0054: Installers of Windows games: run without a display, into the game's own layer

Status: accepted (2026-12-24). Completes [0037](0037-the-engine-for-windows-games.md), and amends [0031](0031-games-of-several-files.md): what an installer lays down is all in `setup/`, without a `content/`. Completed by [0055](0055-updates-and-add-ons-of-imported-games.md) (patches and extensions). Amended by [0056](0056-a-pointer-moved-by-the-controller.md): an installer that asks can be opened, and answered with the controller.

## Context
A Windows game sold without DRM often comes as an installer: one program, or an MSI package, sometimes with its data in files beside it. [0037](0037-the-engine-for-windows-games.md) runs a game that is already a folder, and left to this record how one is installed. [0020](0020-offline-first-and-player-engines.md) sets the limit: an installer runs unattended, without a window, or it is not integrated.

Three free programs, each made with another tool, and a fourth, of 207 MiB, were installed by Proton-CachyOS 11.0-20261204 over the environment of 0037, without a network, with no option but those that ask for silence:

| Tool | Options | Without any display | With Wine's `null` display driver |
|---|---|---|---|
| NSIS | `/S` | Installed in 2 s; the largest in 30 s | Installed |
| Inno Setup | `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-` | Ends with status 1 and installs nothing | Installed in 7 s |
| MSI | `msiexec /i … /qn /norestart` | Installed in 1 s | Installed |
| NSIS, not asked for silence | | Ends with status 255 | Waits for ever for an answer that nobody can give |

Other facts from the same trials:
- Each installer put its files where it does on a computer, under `Program Files`, and its shortcuts in the Start menu. Proton notes every shortcut, with its name and program, in `C:\proton_shortcuts`.
- An installer that Proton's `waitforexitandrun` starts without a display never ends; a program without windows, such as the `reg` that prepares the environment, does. `runinprefix` starts the installer at once, and does not copy the graphics libraries, 70 MiB, into the environment.
- The position of the installer in its own file, which `/proc/<pid>/fdinfo` gives, went from the start to the end of the file for NSIS and Inno Setup.
- Waiting, the Windows environment uses 1 to 2 % of a processor.

## Decision
### What is an installer
- **The tool that made it is written in the program.** The manifest that Windows reads in a program's resources names `Nullsoft.NSIS.exehead` or `JR.Inno.Setup`; an MSI package has the extension `.msi` and the header of a compound file. These three are installed. Any other program is not offered: nothing tells how to ask it for silence.
- **An installer inside a ZIP archive is not looked for**: it would have to be unpacked before it can run.
- **Not everything they made is a game's.** The names that [0037](0037-the-engine-for-windows-games.md#finding-a-game) leaves out of the choice of a game's program, but for those that say "setup" or "install", are left out here too: uninstallers, runtimes, drivers. So is everything in the folder of a game.
- **Its files** are the program and, beside it, those with its name, a hyphen and a number, as in `setup_quest-1.bin`, which is how Inno Setup divides its data; for an MSI package, the `.cab` files beside it. They are all data, and make the id by the rule of 0031.
- **It is a game like any other in the list**, under the name of its file without the words that say it installs, with the image of that name beside it. The interface never says "installer", but for the help that tells what to put on a drive.

### Running it
- **A unit of its own, `hearth-install-<uuid>.service`**, runs `hearth-pc install`. It has the sandbox of a PC game, without the Wayland socket, the sound, the controllers or the graphics processor. It sees the files of the installer, read-only and nothing else of the drive, and one directory to write to, in `incoming/`. It has the lowest priority for the processor and the storage, since the player may be playing meanwhile. A shell that starts ends those of the one before.
- **No display.** The installer runs with Wine's `null` driver: its windows exist for it, and for nobody else. Wine reads the driver in the registry, where the engine writes it before the installer and removes it after. Nothing it shows can reach the screen, and nothing it asks can be answered.
- **It is started with `proton runinprefix`**, with the options above. No directory is imposed on it: the option does not exist for every tool, and a game finds itself where its installer put it.
- **The language** is the console's, from which the installers choose their own. The shell gives it to the player's service manager when the player changes it.
- **It has ended when its first program has.** What it leaves running is ended with it.
- **It has failed** when that program ends with a status other than 0 (an MSI package may also ask for a restart, which is no failure); when it does nothing for a minute or two, that is reads no further, writes nothing and hardly ever wants a processor or the storage, because it is then asking something; one that waits its turn behind a game does want them, so a question asked behind a game that leaves no processor is only noticed once it leaves some; or when no game is found in what it left. The storage is watched while it runs, and it is stopped when less than the reserve of an import is left.
- **Progress** is the farthest position it reached in its files, over their size.
- **Cut short, it starts over**, as 0031 says: stopping the import, taking the drive away or a power cut leaves nothing.

### What it leaves
- **`games/<game id>/setup/` holds everything it wrote**: its files, its shortcuts, its registry. It is the upper layer of the environment while the installer runs, and a lower one ever after, between the system's and the player's. Such a game has no `content/`.
- **The game's program** is the one a shortcut starts, among the programs that 0037 accepts. Of several, or without any, the choice is that of 0037, among the shortcuts' programs, or else among the folders the installer made. The arguments of a shortcut are not kept.
- **The title** is the name of that shortcut, or else the one it had in the list.
- **The game runs where it was installed**, on `C:`, with what it writes in the player's layer, and the libraries its installer put in `C:\windows` below those Proton copies at each start.
- **The manifest gains `install`**, the command line of the unit that installs, beside `exec`, and `{installed}` in `exec`: `true` when `{content_dir}` is such a layer, `false` when it holds the game's own files.
- **The size shown** is that of the installer in the list, and that of the layer once installed.

### The registry
- **The first installation settles nothing**: no player has a registry yet, and each gets the installer's as the start of their own. When the game was removed and is installed again, from the same installer since the id is the same, the player's own registry is kept, with the same entries.
- **A patch or an extension is not installed.** Its entries would have to reach the registry of every player who has one. Those that come as an installer show in the list as games, and fail there, since they find no game to change. [0055](0055-updates-and-add-ons-of-imported-games.md) decides it, for "Developer mode and polish".

## Alternatives rejected
- **Copying the installer to the console first**: twice the space for a game of a hundred gigabytes. The drive is read twice instead, once by the installer and once for the id, at the same time, so that what one has read serves the other.
- **Unpacking installers without running them** (`innoextract`, `7z`): no registry, no runtime libraries, and a tool that follows the format of each version of Inno Setup.
- **A directory of Hearth's own choosing** (`/DIR=`, `/D=`): MSI has no common name for it, and a game kept there would need a second way to start.
- **Showing the window of an installer that asks, with a pointer moved by the controller**: excluded by 0020, then accepted by [0056](0056-a-pointer-moved-by-the-controller.md) for an installer that asks something without its window.
- **The compositor's display, with the windows kept hidden**: installers ran as well there, but a program would be one mistake away from the screen, and from the controllers of the game being played.
- **The size of what is written, for the progress**: no tool says how much it will write.

## Consequences
- Until [0056](0056-a-pointer-moved-by-the-controller.md) is built, a game whose installer asks something cannot be installed on the console. It can be installed on a computer, and its folder brought instead.
- An installer that needs the internet, a store's client, or that starts another one is not supported.
- An old game that starts through DOSBox installs, then fails for want of a program that counts, as its folder is not offered today.
- The import takes as long as the installer, whose time does not follow the bytes: the time left is an estimate.
- The list of the three tools and of their options is in the code. A fourth is a line there and a trial here, never a rule for one game.
- To prove: the installers of a store. They are made with Inno Setup and their users run them with these options, but none was tried. In 2017 a player reported that [some fail when silent](https://gog.com/forum/general/new_installers_break_with_verysilent).

## What would change it
Stores that deliver games without an installer, which makes this the lesser way in; Wine dropping its `null` driver.
