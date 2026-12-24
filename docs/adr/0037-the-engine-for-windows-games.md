# 0037: The engine for Windows games: Proton's own launch script over three layers

Status: accepted (2026-12-22). Completes [0032](0032-windows-games-through-proton.md), and amends, for PC games, [0013](0013-game-saves.md) and the engine protocols (listed at the end of the decision). Extended to native programs by [0041](0041-recipes.md) and to installers by [0054](0054-installers-of-windows-games.md), and amended by [0055](0055-updates-and-add-ons-of-imported-games.md) (the registry a player already has).

## Context
[0032](0032-windows-games-through-proton.md) chose Proton-CachyOS `native` and left to this record how a Windows game starts, pauses, ends and keeps its files. Everything below was measured with that build (11.0-20261204), unpatched, without a network, with a test program and OpenTTD, on the headless compositor with a software Vulkan driver. The three layers were then mounted without privileges in the game sandbox, in a virtual machine: a game was shown and wrote its saves in the player's layer, and the hidden directories were empty for it. That run kept Proton's own record of the environment with the player's files; the layout decided here, which does not, ran outside the sandbox only.

Proton prepares a Windows environment (a "prefix") for each game. Prepared once, it takes 268 MiB, and its script copies its graphics libraries into it again at every launch, 72 MiB. What the game itself writes is far smaller: the registry (3.8 MiB) and its saves.

| Way to start a game | Result |
|---|---|
| Proton's `waitforexitandrun` | A "please wait" dialog of its fixes shows for an instant before the game |
| The same, without the `zenity` program Proton bundles for that dialog | One window, the game's, after 2 s; its fixes for the game are applied |
| Proton's `runinprefix` | One window, but neither the fixes for the game nor the choice of graphics libraries |

## Decision
### The engine
- **`hearth-pc`, a program of its own, is the engine of the system `pc`.** Like every engine it is the main process of the game's unit, serves [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) and runs in the same sandbox. It mounts the layers below, starts Proton's script and waits.
- **It starts games with `proton waitforexitandrun`**, the verb Steam and umu-launcher use for a game. The image leaves out the bundled `zenity`, whose absence the script provides for.
- **Fixes are found by the store and number of a game**, which the script takes from its environment. A game Hearth cannot identify starts with the defaults, which is every game brought in a folder for now.
- **Hearth holds no fix for a single game** (2026-12-23, project owner). Those come from Proton, with its updates. A problem a game shows is solved in Hearth only by a rule that holds for any game, and no list of games that must run decides when the work is done.

### Finding a game
A Windows game comes from a drive as the folder it has on a computer, whole ([0031](0031-games-of-several-files.md)). Nothing in such a folder says that it is a game, or which program starts it, so the scan decides from what is there:
- **A folder is a game's when it directly holds a Windows program**, or holds one in a folder where games keep them, such as `bin`, `System` or `Binaries/Win64`. A folder of such a name is a part of a game, never one: it is not offered, even when the folder above it is the drive itself. Everything below a game's folder is the game's, other programs included.
- **A folder with games for a console in it is an emulator's**, or one where the player keeps everything: it is not offered, and what is in it is found as anywhere else. The scan therefore reads the whole drive first, archives and discs included, and decides on the folders last. A package always counts, a disc when this console runs it, and a `.md` file only when it has the size of a cartridge, since it is also the extension of a text.
- **Some programs do not count**: those that install, repair or remove a game, report its crashes, or play the games of another system, by their names, and files that hold no program for a 32-bit or 64-bit PC. An installer alone, or an old game that a store sells with DOSBox, is therefore not offered yet.
- **Of several programs**, the one that starts the game is rather one with windows, rather one whose name starts the folder's, rather not a launcher, a server or a settings program, and then the largest.
- **The title** is the name of the folder, cleaned as a file name is, and the cover an image with that name beside it.

These rules can be wrong: a program kept beside the folders of several games, or in a `Release` folder there, makes them one, and a game that keeps its program in a folder of another name is offered without the rest of its files. A wrong choice of program shows at the first start. Letting the player choose another, and reading what stores leave in the folders of their games, are not decided.

### Three layers
The game sees one environment, an overlay mounted by the engine in its own mount namespace:

| Layer | Where | Written by | Lost when |
|---|---|---|---|
| System: the environment Proton prepares | engine cache, one for all games, named after the version of Proton | the engine, when it is missing | the cache is emptied, or Proton changes version: prepared again in 8 to 20 s |
| Game: what its installer wrote outside the game's directory | `games/<game id>/setup/` (record 0031) | the installation only | the game is removed |
| Player: what the game writes | `{save_dir}` | the game | the player's save is deleted |

- **The system layer is prepared beside its place, synced, and renamed once complete**, so an interrupted preparation is started again and never used. The engine deletes those of other versions of Proton when it prepares a new one.
- **`C:\windows` is the system's**, and so is `C:\vrclient`, which Proton also fills at each launch. Each has its own overlay, with its upper layer in the cache and emptied at every start. The libraries Proton copies there at each launch never reach a player's save, which takes 4 MiB before the game writes anything. What an installer put there is in the game's layer and is kept.
- **The game's own directory** is an overlay of the same kind: `content/` below, a directory of `{save_dir}` above. Many games save beside their program.
- **An update or a rollback of Hearth replaces the system layer and keeps the player's.** Proton's own record of an environment (`version`, `tracked_files`) stays in the system layer and always matches the Proton that runs. Kept with the player's files, it would make a Proton of an older major version delete the registry it finds, as its script does with its own environments.
- **The registry is the player's as soon as a game has run**, because Wine rewrites the whole file. When Proton changes version, Wine notices it at the game's next start and refreshes its own entries without touching the others. Measured from 11.0-20261005 to 11.0-20261204 and back: the saves, the game's entries and the crash hook below were kept, and that start took 6 s more. A change of Proton's major version was not tested.
- **What a later installer writes in the registry** of the game's layer, for a patch or an extension, is hidden by the registry the player already has. [0055](0055-updates-and-add-ons-of-imported-games.md) carries those changes into it.
- **The work directories overlays need** must be beside the upper layers, so they are in `{save_dir}`. The kernel leaves in them a directory nobody can open. The engine removes them when a game ends and before it mounts; the library does it too when it deletes a save, for an engine that was killed.
- **A game cannot reach the layers themselves**: the engine hides `{save_dir}`, the cache and `setup/` from the processes it starts, so a game cannot change the environment another game uses. The programs it starts have no capability to undo the mounts, and cannot reach the engine's own view through `/proc`.

### Sockets in the sandbox
- **The unit of a PC game may create `AF_NETLINK`, `AF_INET` and `AF_INET6` sockets, in its own empty network** (`PrivateNetwork=yes` stays). With `AF_UNIX` alone, SDL fails to start its force feedback and Proton then sees no controller at all. With them, in the game sandbox of the virtual machine, a virtual controller was read and its two motors were driven. Internet sockets are allowed because Windows programs talk to each other through the local address. The cost is a wider way into the kernel for a game: netlink, with the user namespaces the sandbox already allows, reaches its network code.

### Pause, saves and vibration
- **`Pause()` syncs the files of the player's layers, then returns**, and the shell freezes the unit, as for any engine. Windows has no pause a game must obey: the freeze is the pause. A frozen game uses no processor time and goes on afterwards (measured with Wine 11.23, [0032](0032-windows-games-through-proton.md)).
- **What is promised.** Every file the game has written is on the storage when `Pause()` returns, and at the latest 5 s after it was written during play, since the engine also syncs every 5 s. The engine cannot know whether the game had finished writing it: a game cut in the middle of a save is where a power cut would leave it on a computer. The crash notice for a PC game therefore speaks of the last save the game made, never of the last seconds.
- **A save that fails.** When a sync fails, `SaveError` is set and stays set until the game ends, as in [0013](0013-game-saves.md): a later sync can succeed without the lost data. When the storage is full, the write is refused to the game itself, which tells the player in its own way: the engine cannot see it.
- **The registry** is written by Wine every 30 s and when the environment closes. A setting changed there less than 30 s before a power cut can be lost.
- **`Vibration`** is applied by the compositor, not by the engine, which has no hold on what a Windows program sends to a controller. InputPlumber, which carries it from the virtual gamepad to the real one, has a switch for each device and a call that turns its motors off. The shell asks for both through `hearth_shell_v1`: `set_vibration` with the setting, and `stop_vibration` each time a game is frozen, since a frozen program cannot turn off a motor it turned on. The switch does not follow the focus: `hearth-emu` gives the motors back as it resumes, and InputPlumber would drop that request if it came before the switch.
- `Picture`, `Surround` and `FillScreen` have no effect on a PC game ([0032](0032-windows-games-through-proton.md)).

### The end of a game
- **A game has ended when no Windows program is left**, not when the first one ends: `wineserver -w` returns then. A launcher that ends before its game does not end the game.
- **A crash is what Windows calls one.** The engine registers itself as the environment's postmortem debugger (the `AeDebug` key), which is started for an unhandled exception and nothing else, for 64-bit and 32-bit programs, each with its own key. Wine starts it only while its `err+seh` messages are on, and Proton turns every message off by default: the engine sets `WINEDEBUG=-all,err+seh`. An exit code cannot tell: it reaches Linux cut to eight bits, and games return any value when they close normally. A game that handles its own crash, with its own report window, or that asks Windows not to report it, ends normally for Hearth. A crash counts when the last program ends within 10 s of it, pauses excluded: one that is older was a helper's, and the game went on without it.
- **Statuses.** Without a crash, the engine exits with status 0, whatever the game returned. When any sync failed, it exits with status 7. After a crash, it exits with a status the manifest does not list. When Proton fails before the game's program starts, it does the same, and the shell shows a crash in both cases. A file that only looks like a program, which Windows refuses to start, ends as a game that closed.
- **On SIGTERM** the engine ends the Windows programs with `wineserver -k` (0.75 s measured), which writes the registry, syncs `{save_dir}` and exits with status 0. Games are not asked first: many answer with a dialog.
- **When the compositor goes**, the game's connections break. The engine holds one of its own, notices it, does the same and exits with status 6.
- **Connections.** Each Windows program opens its own. The rule of one connection for each engine, and the end of a game seen by the compositor as the end of its last connection, become: a game is gone when its unit has ended.

### Sound
- **Proton plays through PipeWire**, with the driver it enables by default, on the `pipewire-0` socket the sandbox already gives. A tone played by a Windows program was heard from the sandbox, before and after a stay at home (scenario `windows-game`).

### What changes in the protocols
The changes are written in the protocols with the engine, for the system `pc` only:
- [engine-manifest](../../protocols/engine-manifest.md): the address families above, without the `network` key of [0020](0020-offline-first-and-player-engines.md), since the unit still has no network; the system `pc`; `{content}` as a directory; `setup/` bound read-only; the rule of one Wayland connection; what `[saves]` promises.
- [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml): `Pause()` stops nothing by itself, neither the game nor its sound; the freeze does. Each Windows program opens its own sound streams, and the picture properties change nothing.
- [engine-input](../../protocols/engine-input.md): Windows programs use `wl_keyboard`.

### Where Proton comes from
- **Hearth takes the package CachyOS publishes for the `native` variant**, pinned by its version and SHA-256, and does not compile Proton. Two addresses serve it: the [repository](https://mirror.cachyos.org/repo/x86_64/cachyos/) holds the current version only, and the [archive](https://archive.cachyos.org/archive/cachyos/) held three older ones, from October 2026, when this was written. CachyOS promises neither that every version reaches the archive nor how long it stays.
- **One module of Wine is built by Hearth and takes the place of the package's** (2026-12-24): the 64-bit `ntoskrnl.exe`, which hosts Wine's drivers, with one patch (`image/proton/wine.sh`). Wine could ask for the driver of the controllers before the part of this module that holds its devices had started. The process crashed, and the game saw no controller until the next start. This happened once in the merge queue, and every time once that part was delayed by 2 s; with the patch and the same delay, never. Nothing outside Wine can put the two in order, and noticing the crash to start the environment again would hide it. The module comes from the commit of Wine that the package records and takes a minute to build. The patch is dropped once Proton includes such a fix.
- **It is a known build.** Its [recipe](https://github.com/CachyOS/CachyOS-PKGBUILDS/blob/master/proton-cachyos-native/PKGBUILD) is public, and version 11.0-20261204 was built against the same versions of glibc, FFmpeg and Wayland as the image's Arch snapshot. The version of Proton and the snapshot are raised together, and the tests of the engine run on the result.
- **`image/third-party.sh` fetches it once per version**, into the build directory that CI keeps, under its SHA-256, as it does for the cores and InputPlumber. Nothing is downloaded again until the version changes.
- **What Hearth has no use for is deleted as it is installed**, and its script starts games without them: ZLUDA and the NVIDIA compute libraries, the alternative builds of DXVK and vkd3d-proton but the one for older GPUs ([0048](0048-what-a-machine-can-run.md)), the Vulkan layers, the bridge to Discord, xalia, which works under X11 only, winetricks and its tools, which need the internet, `zenity`, and Steam Audio, for the spatial sound that Proton leaves off. The test programs ran without them, and OpenTTD without all but the last four. Proton then takes 511 MiB in the image instead of 582, before that build of DXVK, which adds 25 MB.
- **The licences** of what remains are installed with it: those the package carries, which leave out several components, and every licence text found in the sources of the components, at the commits that this version of Proton records (`image/proton/licenses.sh`).
- **The libraries Proton loads** come from Arch, as packages of the image: 168 MiB installed with their dependencies, of which Python, for Proton's script, takes 74 and the Vulkan drivers of AMD and Intel 61.

## Alternatives rejected
- **One environment for each game and player, as Steam does for each game**: 268 MiB each, copied to at every launch, in a directory the player sees as a save.
- **Compiling Proton from its tag**, as the libretro cores are ([0022](0022-libretro-cores.md)). The cores are compiled because no published build has the options Hearth needs; this one has. Compiling took over 18 minutes on four cores without Wine, DXVK and vkd3d-proton, its largest parts, needs some fifty source repositories and a Python tool that Arch does not package, and would still take wine-mono and wine-gecko as published. It stays the way out if the packages are no longer published.
- **The builds on the project's GitHub releases**: made for the Steam Linux Runtime ([0032](0032-windows-games-through-proton.md)).
- **`runinprefix`**: games would lose their fixes and the choice of graphics libraries.
- **Starting Wine directly, with Hearth's own copy of what the script does**: 2,600 lines that change with every version.
- **umu-launcher**: rejected in 0032.
- **The system layer inside the image**: no preparation at the first start, but an overlay without privileges cannot copy up files of another user, and those of `/usr` belong to root.
- **Telling a crash from the exit code, or from Wine's log**: ambiguous for the first, a text that changes for the second.
- **Asking games to close (`WM_CLOSE`)**: a "Do you want to quit?" the player already answered in quick access.

## Consequences
- The first Windows game started after an installation or an update of Hearth takes 8 to 20 s more.
- A game that keeps settings in `C:\windows`, as some did in the 1990s, loses them when it closes.
- What a game changes belongs to the player, in its own directory as in the environment: two profiles never share settings of a PC game.
- A commit of Hearth whose version of Proton is no longer published can only be built with the package kept in a cache, or by compiling that version.
- [0013](0013-game-saves.md)'s container, generations and checksum do not apply: the files are the game's own.
- An empty folder of a game is not copied, as [0031](0031-games-of-several-files.md) keeps files only: a game that needs one and does not create it fails.
- The game layer, `setup/`, comes with the installers that write it: until then the engine mounts the two others.
- To prove with the implementation: vibration on a real controller; a controller that connects during a game; a change of Proton's major version under existing saves.

## What would change it
The package or its archive disappearing; Proton gaining a verb that starts a game without preparing its environment and still applies its fixes; overlays that copy up files of another user without privileges.
