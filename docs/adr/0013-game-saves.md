# 0013: Game saves: one atomic container per game, committed shortly after each change

Status: accepted (2026-12-21), amended by [0029](0029-player-profiles.md)

## Context
A libretro core exposes a game's save medium as memory (`RETRO_MEMORY_SAVE_RAM`, `RETRO_MEMORY_RTC`) or writes files itself in the directory the frontend gives it. libretro has no call by which a core says that a save is complete, and neither had the original hardware: battery RAM takes bytes, EEPROM and flash take commands, memory cards take blocks. Every copy of the medium taken between two emulated frames is a state the original could have held at a power cut, and games were written to survive one.

RetroArch writes the memory when the game closes, plus every 10 s on x86 and Android only (`DEFAULT_AUTOSAVE_INTERVAL` in `config.def.h`, disabled "on I/O-constrained platforms"). Its periodic write truncates and rewrites the file in place, and neither path syncs the storage (`save.c`, `libretro-common/streams/file_stream.c`, master branch, read 2026-12-21). A crash loses the session on most platforms, and a power cut during a periodic write leaves a truncated save. Nintendo and Sony emulators appear to keep the original medium's image, one per game, in their console's atomic save container; when they write is not publicly documented, and the 3DS GBA virtual console is reported to write only on exit (unverified: community reports, no first-party source). DuckStation writes a memory card 5 s after the last write command.

## Decision
- **One container per game.** Every memory medium of a game is committed together into one file of the save directory, in two generations: `save.0` and `save.1`. A commit writes the next generation over the older one through a temporary file, `fsync`, `rename` and a sync of the directory, so a crash at any instant leaves a whole generation. Each file carries a CRC-32; loading takes the newest generation that checks out. No file exists until the game first writes its medium, or the first pause of a game with a clock.
- **Commit after every change.** The emulation thread compares the media with their last copy after every frame, reading their size each time (mGBA's changes once it detects the cartridge type). A change is committed once the media have stayed the same for 0.5 s, so a save spread over frames is written once, and at the latest 5 s after the first uncommitted change, both measured in emulated time from the core's frame rate, so a game that uses its battery RAM as work memory (SA-1 and Super FX games, some Game Boy games) or whose sound chip changes its own (Namco 163) still loses at most 5 s. The policy is a trait (`CommitPolicy`), replaceable by one driven by the core if libretro gains a signal.
- **A cartridge's clock calls for no commit of its own.** It moves with the time, so committing its every change would write the container every 5 s of play. It is written with the next commit of the save and at every forced commit, with the time it was read, from which the core works out the time that passed while the console was off. The player sets the console's clock by hand: when it was set back, no time has passed for the cartridge. A crash loses no time, only a change the game made to the clock alone since the last commit.
- **Files a core writes** go to `core/` in the save directory. An inotify watcher syncs each file as soon as the core closes or moves it into place, and the directory with it; every forced commit also syncs the whole `core/` tree. The directory exists, durably, and is watched before the core loads; at exit the core is unloaded before the last sync, so files it writes as it unloads are kept too.
- **Forced commits** before `Pause()` returns (so before the unit is frozen), on SIGTERM, and when the compositor connection breaks; each also syncs the filesystem of the save directory. Game units cannot take a logind inhibitor, so the shell pauses games before suspending.
- **Off the frame.** Writes and syncs run on a writer thread; the emulation thread only copies memory. A failed commit is retried with the next one, or after 5 s without one.
- **A save that cannot be written is reported and retried; the game keeps running.** A failed commit is reported through `SaveError` of `org.hearth.Game1` (`no-space` or `failed`) and retried with the next commit or flush, and every 5 s until then, since a game may never write its save again; `Pause()` still returns, with `SaveError` set, so the shell never tells the player a game is safe when it is not; calling `Pause()` again while the game is paused retries the save. A file the core wrote whose sync failed stays reported until the game ends, since a second sync can succeed without its data. The engine exits with status 7 only when the game ends (SIGTERM, loss of the compositor) with a save that is not written. Status 4 stays for GPU and EGL failures.
- **One memory card per game**, as Nintendo and Sony do: the card is a medium of the game, never shared.

## Alternatives rejected
- Writing only at exit (RetroArch's default off x86 and Android): a crash or a power cut loses the session.
- A periodic write without a settle delay, in place (RetroArch's autosave): a copy is as likely during a save as after it, and a power cut during the write destroys the save.
- Waiting for the medium to settle without a deadline: a game that writes its battery RAM every frame would only be saved at exit.
- Patching cores to signal completed writes: libretro has no such call and every core would need a fork; the deadline bounds the loss without one.

## Consequences
- A save is durable within 5 s of the game writing it, and before a pause is acknowledged. The crash notice can promise that the game's save is intact up to a few seconds before the crash.
- A game that rewrites its medium continuously costs one container write every 5 s of play (128 KiB for the largest GBA saves).
- Resume points, if they come, are written in the same commit as the media and tagged with its generation, so loading one never brings back an older save.
- The save directory belongs to the engine; the shell never reads it ([engine manifest](../../protocols/engine-manifest.md#saves)).

## What would change it
A libretro call by which cores report completed writes; storage whose write budget cannot afford a commit every 5 s.
