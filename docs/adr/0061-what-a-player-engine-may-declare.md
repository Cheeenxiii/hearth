# 0061: What a player engine may declare

Status: accepted (2026-12-24). Amends [0020](0020-offline-first-and-player-engines.md), which describes the manifest of a player engine as every key of the engine manifest plus a few of its own.

## Context
0020 was written when an engine was a list of systems and a command line. Since then the manifest gained the installers of Windows games ([0054](0054-installers-of-windows-games.md)), the preparation of recipes ([0041](0041-recipes.md)) and settings as placeholders. Building player engines also showed what a program that knows nothing of Hearth needs.

## Decision
- **No `install`, no `prepare`.** Both serve files that other parts of Hearth give to its own engines, under contracts that change with them. A player engine that has one is refused.
- **Not `native`.** The content of a native game is a recipe, which only `hearth-native` reads. Every other system can be run by a player engine, `pc` included: Hearth's engine still runs the installers, and the player's engine gets the directory they wrote.
- **`network = true` is refused for now.** 0020 sets the conditions for an engine with a network, and none is proven. The key is read, so its author learns why the engine is refused, and nothing runs without the network it counts on.
- **Placeholders inside an argument.** `--data={engine_data}/state` works, as in recipes. A brace without its other is refused. `{player}` never starts an argument, where a name could be read as an option.
- **The sockets of native programs.** In its empty network, a player engine may create netlink and Internet sockets, whatever its system. SDL finds no controller without the first.
- **One engine per declared system.** Two player engines that declare the same `x-` system are both refused, as two that declare the same extension are. Several may run a system that Hearth knows, since the player chooses.
- **The engine in use** is the one the player chose, else Hearth's own, else the first by id. A choice whose engine is gone counts for nothing, and holds again if the engine comes back.
- **Files imported for an engine** go flat into `import_dir`, under their own names, and replace files of the same names. The engine writes in that directory, so Hearth follows no link there, and a name that is a directory or a link is skipped and reported.
- **An archive makes at most 65,535 files and directories**, counting the directories that its paths imply: a small archive of deep paths could otherwise fill the memory of the shell that lists it.
- **Links on a drive are not followed** when files are imported: one could lead to the library or to a save, which the engine must not see.
- **No removal while playing.** 0020 leaves the game running. Its engine's files, cache and data would go from under it, so removing an engine, like replacing it, is refused while one of its games is open: the player closes the game first. Turning developer mode off deletes nothing and still leaves the game running.
- **The data of a removed engine is kept unless the player asks otherwise.** It holds what they imported, and serves again if the engine comes back.
- **An end by SIGTERM is a normal one.** A shell that restarts does not know what the one before asked, and nothing else sends that signal. A program that answers it with an error status of its own, or that had to be killed, is then reported as a crash if the shell went during the stop.

## Consequences
- `HOME` is not set for a player engine: a program that insists on it starts from a script of the engine, which receives `{engine_data}`.
- An engine without `org.hearth.Game1` takes no change of settings while its game is open: they apply at the next start, for those that `exec` passes.
- The extensions that the library uses are given to `hearth-games` by the library, which owns that list.
