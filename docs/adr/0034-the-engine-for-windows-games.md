# 0034: The engine for Windows games: Proton's own launch script over three layers

Status: proposed (2026-12-22). Completes [0032](0032-windows-games-through-proton.md), and amends [0013](0013-game-saves.md) for PC games.

## Context
[0032](0032-windows-games-through-proton.md) chose Proton-CachyOS `native` and left to this record how a Windows game starts, pauses, ends and keeps its files. Everything below was measured with that build (11.0-20261204), unpatched, without a network, with a test program and OpenTTD, on the headless compositor with a software Vulkan driver. The three layers were then mounted without privileges in the game sandbox, in a virtual machine: a game was shown and wrote its saves in the player's layer, and the hidden directories were empty for it.

Proton prepares a Windows environment (a "prefix") for each game. Prepared once, it takes 268 MiB, and its script copies its graphics libraries into it again at every launch, 72 MiB. What the game itself writes is far smaller: the registry (3.8 MiB) and its saves.

| Way to start a game | Result |
|---|---|
| Proton's `waitforexitandrun` | A "please wait" dialog of its fixes shows for an instant before the game |
| The same, without the `zenity` program Proton bundles for that dialog | One window, the game's, after 2 s; its fixes for the game are applied |
| Proton's `runinprefix` | One window, but neither the fixes for the game nor the choice of graphics libraries |

## Decision
### The engine
- **`hearth-pc`, a program of its own, is the engine of the system `pc`.** Like every engine it is the main process of the game's unit, serves [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) and runs in the same sandbox. It mounts the layers below, starts Proton's script and waits.
- **It starts games with `proton waitforexitandrun`**, the verb Proton's authors test. The image leaves out the bundled `zenity`, whose absence the script provides for.
- **Fixes are found by the store and number of a game**, which the script takes from its environment. A game Hearth cannot identify starts with the defaults. Which data identifies a game is for the importer of PC games.

### Three layers
The game sees one environment, an overlay mounted by the engine in its own mount namespace:

| Layer | Where | Written by | Lost when |
|---|---|---|---|
| System: the environment Proton prepares | engine cache, one for all games, named after the version of Proton | the engine, when it is missing | the cache is emptied, or Proton changes version: prepared again in about 10 s |
| Game: what its installer wrote outside the game's directory | `games/<game id>/setup/` (record 0031) | the installation only | the game is removed |
| Player: what the game writes | `{save_dir}` | the game | the player's save is deleted |

- **`C:\windows` is the system's.** It has its own overlay, whose upper layer is in the cache and emptied at every start. The libraries Proton copies there at each launch never reach a player's save, which takes 4 MiB before the game writes anything. What an installer put there is in the game's layer and is kept.
- **The game's own directory** is an overlay of the same kind: `content/` below, a directory of `{save_dir}` above. Many games save beside their program.
- **An update or a rollback of Hearth changes the system layer only.** A registry written under one version of Proton is then used by another. Proton does the same with its own environments.
- **A game cannot reach the layers themselves**: the engine hides `{save_dir}`, the cache and `setup/` from the processes it starts, so a game cannot change the environment another game uses.

### Sockets in the sandbox
- **The unit of a PC game may create `AF_NETLINK`, `AF_INET` and `AF_INET6` sockets, in its own empty network** (`PrivateNetwork=yes` stays). With `AF_UNIX` alone, SDL fails to start its force feedback and Proton then sees no controller at all. With them, in the game sandbox of the virtual machine, a virtual controller was read and its two motors were driven. Internet sockets are allowed because Windows programs talk to each other through the local address; that use was not tested.

### Pause, saves and vibration
- **`Pause()` syncs the file system of `{save_dir}`, then returns**, and the shell freezes the unit, as for any engine. Windows has no pause a game must obey: the freeze is the pause. A frozen game uses no processor time and goes on afterwards.
- **What is promised.** Every file the game has written is on the storage when `Pause()` returns, and at the latest 5 s after it was written during play. The engine cannot know whether the game had finished writing it: a game cut in the middle of a save is where a power cut would leave it on a computer. The crash notice for a PC game therefore speaks of the last save the game made, never of the last seconds.
- **The registry** is written by Wine every 30 s and when the environment closes. A setting changed there less than 30 s before a power cut can be lost.
- **`Vibration`** is applied by the engine on the controllers, whatever the game asks for. How is settled with the implementation.
- `Picture`, `Surround` and `FillScreen` have no effect on a PC game ([0032](0032-windows-games-through-proton.md)).

### The end of a game
- **A game has ended when no Windows program is left**, not when the first one ends: `wineserver -w` returns then. A launcher that ends before its game does not end the game.
- **A crash is what Windows calls one.** The engine registers itself as the environment's postmortem debugger (the `AeDebug` key), which is started for an unhandled exception and nothing else. An exit code cannot tell: it reaches Linux cut to eight bits, and games return any value when they close normally. Without a crash, the engine exits with status 0, whatever the game returned.
- **On SIGTERM** the engine ends the Windows programs with `wineserver -k` (0.75 s measured), which writes the registry, syncs `{save_dir}` and exits with status 0. Games are not asked first: many answer with a dialog.
- **When the compositor goes**, the game's connections break. The engine holds one of its own, notices it, does the same and exits with status 6.
- **Connections.** Each Windows program opens its own. The rule of one connection for each engine, and the end of a game seen by the compositor as the end of its last connection, become: a game is gone when its unit has ended.

### Building Proton
- **Hearth builds it from the tag of its source**, as it does the libretro cores ([0022](0022-libretro-cores.md)): CachyOS publishes packages of this variant, but only the latest is kept, so an older commit of Hearth could not be built again.
- **Left out with the build's own options**: the NVIDIA compute libraries, ZLUDA, the Vulkan layers, the alternative DXVK builds, the bridge to Discord and speech synthesis; and `zenity`, which its makefile downloads without checking it.
- wine-gecko, wine-mono and Xalia are taken as their projects publish them, by checksum. They are not built in a reproducible way outside their projects.

## Alternatives rejected
- **One environment for each game and player, as Steam does for each game**: 268 MiB each, copied to at every launch, in a directory the player sees as a save.
- **`runinprefix`**: games would run on a path nobody tests, without their fixes.
- **Starting Wine directly, with Hearth's own copy of what the script does**: 2,600 lines that change with every version.
- **umu-launcher**: rejected in 0032.
- **The system layer inside the image**: no preparation at the first start, but an overlay without privileges cannot copy up files of another user, and those of `/usr` belong to root.
- **Telling a crash from the exit code, or from Wine's log**: ambiguous for the first, a text that changes for the second.
- **Asking games to close (`WM_CLOSE`)**: a "Do you want to quit?" the player already answered in the HOME menu.

## Consequences
- The first Windows game started after an installation or an update of Hearth takes about 10 s more.
- A game that keeps settings in `C:\windows`, as some did in the 1990s, loses them when it closes.
- The files that changed in the game's directory and in the environment both belong to the player: two profiles never share settings of a PC game.
- [0013](0013-game-saves.md)'s container, generations and checksum do not apply: the files are the game's own.
- To prove with the implementation: the "Vibration" setting; the InputPlumber controllers in the sandbox; Proton changing version under existing saves.

## What would change it
Proton gaining a verb that starts a game without preparing its environment and still applies its fixes; overlays that copy up files of another user without privileges.
