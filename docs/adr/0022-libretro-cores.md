# 0022: One libretro core per system, built by Hearth from pinned sources

Status: accepted (2026-12-21), amended (2026-12-22: the consoles of M10; 2026-12-23: the PSP), amended by [0039](0039-licence-notices-from-the-build.md), amends [0001](0001-mkosi-on-pinned-arch.md)

## Context
`hearth-emu` loads one libretro core into its own process ([ARCHITECTURE.md](../../ARCHITECTURE.md)). A core loaded this way forms one program with the host, so what Hearth distributes is `hearth-emu` and the core together, under the terms of both licences. Hearth is GPL-3.0-or-later. Running cores in a separate process does not change this: a core that exchanges frames, sound and memory with the host continuously is still part of one program as the FSF reads the GPL.

The project's review of what Hearth may provide (2026-12-21, kept outside the repository) compared the cores of each console by licence and by the firmware they need. The project seeks no legal opinion: where that review left a question to a lawyer, Hearth follows the common practice of the free-software emulation ecosystem (Linux distributions, Flathub, RetroArch). Licence compatibility with the GPL is a free-software question, not a legal one, and stays a hard requirement.

Several popular cores do not meet it:
- Snes9x, Genesis Plus GX and PicoDrive forbid commercial use; DuckStation has been CC-BY-NC-ND since September 2024. A non-commercial clause is an additional restriction the GPL forbids.
- Gambatte is GPL-2.0-only, which cannot be combined with GPL-3.0 code, and relicensing `hearth-emu` as GPL-2.0-or-later would not help: its Apache-2.0 dependencies are incompatible with GPL-2.0.
- Mupen64Plus-Next builds GLideN64 by default, whose notice says "GPL version 2" without "or later", and Angrylion, whose upstream is under MAME's former non-commercial licence.

A distribution's libretro packages are built with the distribution's choice of options: Arch's Mupen64Plus-Next includes GLideN64. They follow the distribution's schedule, exist for some cores only, and differ between the image (Arch) and the CI runners (Ubuntu), so level 2 would test other binaries than the ones shipped.

## Decision

### The cores
One core per system. An engine manifest names the core of each system it runs; the system ids are those of the [engine manifest](../../protocols/engine-manifest.md#system-ids).

| System | Core | Source | Licence | Firmware |
|---|---|---|---|---|
| `nes` | Mesen | libretro/Mesen | GPL-3.0-or-later | none; Famicom Disk System games need the player's BIOS |
| `snes` | Mesen-S | libretro/Mesen-S | GPL-3.0-or-later | none: coprocessor games run on its high-level emulation of the chips (per game, unverified) |
| `gba` | mGBA | libretro/mgba | MPL-2.0 | none: mGBA's own BIOS replacement |
| `md` | BlastEm | libretro/blastem | GPL-3.0-or-later | none |
| `gb`, `gbc` | SameBoy | LIJI32/SameBoy | MIT | none: its own boot ROMs, free software |
| `ps1` | SwanStation | libretro/swanstation | GPL-3.0-only | none: the PCSX-Redux OpenBIOS (MIT) built into the core |
| `nds` | melonDS DS | JesseTG/melonds-ds | GPL-3.0-or-later | none: free BIOS replacements and a generated firmware; DSi mode excluded, and its keys left out of the build; a dump whose secure area is still encrypted is refused, as its key is in the console's BIOS |

Later systems, each added with its system id, library rows and tests:

| System | Core | Licence | Firmware |
|---|---|---|---|
| Master System, Game Gear | BlastEm | GPL-3.0-only | none |
| PlayStation 2 | LRPS2 | GPL-3.0-only | the player's BIOS, always |
| PSP | PPSSPP | GPL-3.0-only as built: GPL-2.0-or-later with GPL-3.0 parts, xBRZ under version 3 alone | none: the core replaces the console's system; its keys are built in |
| Dreamcast | Flycast | GPL-2.0-or-later | none: its own BIOS replacement |
| Mega-CD | clownmdemu | AGPL-3.0-or-later | the player's BIOS |
| Nintendo 3DS | Azahar | GPL-3.0-or-later | none: free replacements for the console's archives; games the player has already decrypted |
| Nintendo 64 | Mupen64Plus-Next with ParaLLEl-RDP | GPL-2.0-or-later, MIT | none; built without GLideN64 and Angrylion, after a check of every remaining file's licence header |
| GameCube, Wii | Dolphin | GPL-2.0-or-later | none; some GameCube games need the player's BIOS, according to the core's documentation |
| Wii U | Cemu | MPL-2.0 | games the player has already decrypted, as `.wua` files |

Dolphin's source carries the Wii common key, a constant it needs to read Wii discs; every distribution that packages Dolphin ships it, and Hearth would ship it the same way, as the one exception to the rule on keys below, when the GameCube and Wii are added.

The Wii U runs on Cemu's libretro core, inside `hearth-emu` like the others, rather than on Cemu's own program, which has desktop windows and menus to hide and none of the host's pause and save handling. Its libretro port draws the television and the GamePad into one picture, which the host crops into two screens. Side by side, the port gives the GamePad a fifth of the picture's width, so a patch must give both screens their full size. Encrypted disc images, which need a key per game, are not imported. Cemu's source also carries the Wii U common key and keys for amiibo, NFC and SpotPass. The rule on keys below allows none of them, so a patch removes them; that `.wua` files are read without them is unverified. Its replacement fonts declare the SIL Open Font License 1.1.

BlastEm neither exposes nor writes the battery RAM of Master System and Game Gear cartridges: a patch exposes it as save memory. PPSSPP, Dolphin, Cemu, Flycast and LRPS2 expose no save memory and write their save files themselves (Flycast and LRPS2: unverified), in the directory the host syncs for them ([0013](0013-game-saves.md)). Dolphin also needs its own `Sys` data files, installed and given to it as [PPSSPP's](#firmware-and-keys) are.

The milestones in [ARCHITECTURE.md](../../ARCHITECTURE.md#milestones) give the order of the systems that are scheduled. Switch emulation is excluded.

Alternatives that meet the licence rule, kept as second choices: FCEUmm and Nestopia UE (NES, GPL-2.0-or-later), bsnes (SNES, GPL-3.0-only, once its libretro port exposes its save memory), DeSmuME (DS, GPL-2.0-or-later). A core replaces another only through a record that says why.

### The licence rule
A core's licence, and the licence of everything built into it, must be one of: GPL-3.0-only, GPL-3.0-or-later, AGPL-3.0-only, AGPL-3.0-or-later, GPL-2.0-or-later, LGPL-2.1-or-later, MPL-2.0, MIT, MIT-0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, CC0-1.0, Unlicense, Apache-2.0, BSL-1.0, BSD-1-Clause, Libpng, 0BSD, OFL-1.1 for fonts, or a dedication to the public domain without a licence text, written `LicenseRef-public-domain`. An exception (`WITH`) only adds permissions, so a licence with one is judged as the licence alone. A licence with a non-commercial or no-derivatives clause, and GPL-2.0-only, are refused. Apache-2.0 is compatible with GPL-3.0 but not with GPL-2.0-only, which stays refused. A core under the AGPL makes the program it forms AGPL; that changes nothing for a console that serves nothing over a network.

### Built from pinned sources
Hearth builds every core itself. Each core has a recipe, `cores/<core>/recipe.toml`, beside its engine manifest, `cores/<core>/engine.toml`:
- the systems it runs;
- its Git source and the full commit it is built from, and whether the build needs the source's submodules, which that commit pins;
- its licence as an SPDX expression, covering what the build includes;
- its build commands, and the options that leave out anything the licence rule refuses;
- the path of the built library, the licence files installed beside it, and the files compiled in whose licence could not be checked (`unverified`).

A licence text that the source leaves out is a file of `cores/<core>/licenses/`, installed with the others. The notices in the comments of the sources are collected by the build ([0039](0039-licence-notices-from-the-build.md)).

A core is changed only where it cannot do what this record asks of it. The changes are patches in `cores/<core>/patches/`, under the core's licence, applied in name order to the pinned source; one that no longer matches fails the build. Each states what it fixes, and is dropped once the pinned commit includes the fix. Mesen and Mesen-S have one each, for the saves of cartridges that keep them elsewhere than in plain battery RAM, each kind with a level 2 test. BlastEm has four: three for the adapters for more than two controllers, and one that leaves out a font without a licence. Mesen-S has another, for the fifth controller of its own. SameBoy has one: its save memory held a raw copy of its internal clock state for some cartridges and no clock for others, so the patch exposes the whole clock of each kind in the layout of SameBoy's own save files, keeps it when the console's clock was set back, and leaves out the opening of the Game Boy Color, which shows SameBoy's logo. SwanStation has two: its fast boot also skips the opening screen of OpenBIOS, and the buttons that switch the analog mode of a controller can be disabled. melonDS DS has four. One has its build patch melonDS, which it fetches itself, to leave out the constants of the DSi's keys, guarded by a macro nobody defines so that the patch does not repeat them, and an SD card driver for homebrew that comes as a binary without its source. Another removes the screen the core drew, with its name and advice about its settings, when a game cannot start: loading fails instead, and the shell explains it. A third makes the core crash when the emulated console fails, where it ended as if the game had turned the console off. The last closes the console for as long as L2 is held, where L2 with Y turned the lid over and could leave it closed. PPSSPP has seven: it takes OpenGL ES 3 and runs without a log interface; a game that quits ends the game host, one that crashes is a crash, and one that cannot start is refused, where the core showed a black picture; the game runs in step with the host, and writes to its saves before its frame ends, so that a pause leaves no write under way; the shader cache stays out of the saves, in the cache directory of the unit; and the letters of the dialogs come from a free font. Azahar has five: four leave out what its build has no option for (console data, below; an interpreter with GPL-2.0-only code; LibreSSL, whose licence includes OpenSSL's), and one names the console's user "Player" instead of after the emulator.

Some Nintendo DS games ask the player to close the console or to blow into its microphone. L2 closes it while held, and L3 blows while held, with a sound the core brings: neither needs a microphone nor a lid. A game hears nothing else, so one that asks for a word cannot be answered.

SameBoy decides from the header of a game, not from its file's extension, which console runs it: a Game Boy Color for a game with colours, and a Game Boy, in greys, for the others. The opening of the Game Boy stays, because the logo that slides down is the cartridge's own. Its boot ROMs are the ones assembled in the release's tag, since Ubuntu has no RGBDS to assemble them with; assembled from the sources beside them, with RGBDS 0.9.4 and 1.0.1, they come out byte for byte the same.

`cargo xtask cores` reads the recipes. `check` verifies every SPDX expression against the licence rule and runs in CI on every change; `build` fetches each source at its commit, applies the patches and builds it. The image's build script and the CI job that tests the cores run the same `build`, so level 2 tests the same sources, commits and options as the image. The image builds on Arch and CI on Ubuntu, so their toolchains differ and the libraries are not byte-identical. The image installs each core at `/usr/lib/libretro/<core>_libretro.so`, its licence files under `/usr/share/licenses/<core>/`, listed in the open-source licences of About, and its engine manifest at `/usr/share/hearth/engines/<core>.toml`. A core changes only by editing its recipe or its patches, and the tests of that core run on the change.

### Firmware and keys
Hearth ships no file copied from a console: no BIOS, firmware, boot ROM or key, aside from the keys built into Dolphin (the Wii's common key) and PPSSPP. It ships free replacements written by third parties when a core includes them (SameBoy's boot ROMs, mGBA's BIOS, melonDS's BIOS and firmware, SwanStation's OpenBIOS). Until a system needs the player's files, `hearth-emu` answers `GET_SYSTEM_DIRECTORY` with an empty directory, `system` in the unit's runtime directory, which does not outlive the unit: Mesen refuses to load a game without a system directory, and creates its own folders in it. The first such system brings a record on importing the player's files; Hearth then names the file a game needs, as every free-software emulator does, and never decrypts, derives or points to a source for firmware or keys.

A core that comes with data files of its own gets them as its system directory: its recipe names them, the image installs them under `/usr/share/hearth/cores/<core>/`, and its manifest passes that directory with `--system-dir`.

PPSSPP's source carries the console's keys: those of its security engine (`ext/libkirk/kirk_engine.c`), of its copy protection (`ext/libkirk/amctrl.c`), of its encrypted modules (`Core/ELF/PrxDecrypter.cpp`) and of its saves (`Core/HLE/sceChnnlsv.cpp`). Hearth builds them in, by decision of the project owner: a disc as it was sold holds an encrypted program (its decryption is unverified: the test game is not encrypted), so without them no such game starts, and the saves would be readable by no console and no other build. They are the second exception, beside Dolphin's key, and like it are the ones upstream ships.

Of PPSSPP's assets, Hearth installs `compat.ini`, what the core changes in its own behaviour for the games that need it, and the words of the console's own dialogs, with which many games save. The letters of these dialogs (`ppge_atlas.zim`) were drawn from commercial fonts: the build draws them again with PPSSPP's tool, from the Roboto Condensed in its source (OFL-1.1). It has no Japanese, Chinese or Korean, so the title of a save in one of these is shown as question marks (unverified). Its replacements for the console's fonts (`assets/flash0/font/*.pgf`) come without a licence or a named origin, and the names inside them are those of commercial fonts, so they are left out: a game that draws its text with the console's fonts shows none (unverified). The tables of `assets/vfpu` hold results measured on the console (unverified) and have no licence notice either; without them the core computes the same functions less exactly.

A core's source can carry such data as constants. Azahar's does, and none of it is built: the console's keys (a build option); the certificates and the private key every console holds; the calibration of a New 3DS (3D sound filters, C-stick); the DSP firmware's surround and interpolation filters; and the console a Mii was made on. Patches put a neutral calibration, filters that let surround sound through and computed low-pass filters in their place, so a game that asks for surround sound is heard in stereo.

### What the player sees
Nothing of a core reaches the player: no core name, no core option, no core message. Each engine manifest fixes the options of its core, passed to `hearth-emu` with `--option <key>=<value>`, chosen for the look of a native game on the reference hardware: the picture the system's games were designed for, without overscan garbage, at full speed on the Steam Deck profile. A core's options not set by its manifest keep the core's defaults. Console names appear only as words, in the library and in About, as every free-software front end uses them; Hearth draws no console logo ([assets.md](../design/assets.md)).

### Acceptance
A core enters the image only with a level 2 test that runs it in `hearth-emu` with a game the test writes itself, from a few instructions of the system's machine code: no third-party game or test ROM is stored or downloaded. The test checks that the game starts without firmware, that its picture is on the output with the expected colours and geometry, that a save it writes to its battery RAM is committed and found again by the next launch, and that pause and resume work. It also checks that each button, trigger and D-pad direction of the player's controller, and the left stick, presses in the game what its manifest says and nothing else, for each player, that the game is heard, and that a European game runs at 50 Hz where the console had two speeds. Saves go through the core's save memory ([0013](0013-game-saves.md)). A core for a console that keeps files, as the PSP does on its memory stick and the Nintendo 3DS in storage of its own, may write them itself in its save directory instead: the test then checks that the game's file is there and found again by the next launch. Any other core whose save media is not exposed as memory is not accepted.

## Alternatives rejected
- **The distribution's libretro packages.** No control over the build options a licence depends on, a different binary in CI and in the image, and missing cores.
- **libretro's prebuilt cores (buildbot).** Unpinned, built with options Hearth cannot check, and fetched from outside the image's sources.
- **A fork of a core, pinned in place of its upstream.** A second repository to host and keep in step for a change of about a hundred lines, which a review of Hearth would not show. It becomes the better choice if the patches grow.
- **Vendoring core sources in the repository.** Tens of megabytes per core in Hearth's history for what a commit id pins as well.
- **bsnes for the SNES.** Its libretro port returns no save memory and writes the game's battery RAM to a file only when the game is unloaded, so a crash or a power cut loses every save of the session ([0013](0013-game-saves.md)). Mesen-S, by the author of Mesen, exposes it.
- **Choosing the core per game.** A second core per system doubles the tests and makes a game's save depend on which core wrote it.
- **Snes9x, Genesis Plus GX, PicoDrive, DuckStation, Gambatte.** Their licences are incompatible with the GPL-3.0.
- **Third-party homebrew as test games.** Their licences vary, they would need storing or downloading, and they exercise none of the host behaviour a test needs to check (saves, colours, geometry) in a way the test controls.

## Consequences
- `cores/`, `cargo xtask cores` and a CI job that builds the cores and runs their level 2 tests. Its time is bounded by caching the built cores under the hash of the recipes, of the patches, of the build code and of the lock file, and of the runner image.
- The image's build gains the cores' build dependencies (a C and C++ toolchain, CMake), and its build time grows by a few minutes.
- `hearth-emu` gains `--option`, and the engine manifest documents it.
- A file compiled into a core can carry no licence notice. A recipe lists such files under `unverified`, and `cargo xtask cores check` prints each as a warning; today they are SwanStation's OpenGL loader (glad), files of PPSSPP, and Azahar's shared font (`shared_font.app.romfs.h`) and a header of its floating-point code (`asm_vfp.h`). They are cleared with their upstream, or left out of the build, before the first release; the key is the record of what remains. Two were settled: Mesen's equaliser (`orfanidis_eq.h`, in Mesen and Mesen-S) is the 2014 version of a project under the MIT licence, whose text the image installs, and BlastEm's LaserActive on-screen font (`osd_font.c`), derived from a font published without a licence, is left out by a patch.
- Some files of PPSSPP (those that detect the processor, its Arm code emitters, `Common/CodeBlock.h` and `Core/ELF/PrxDecrypter.h`) name version 2 of the GPL without "or later", against the project's README and its other files; its ARM disassembler has terms of its own. All are under `unverified`.
- `build` refuses a core whose library dynamically links against anything but the C and C++ runtimes, the dynamic loader and, for a core that draws with the GPU, the OpenGL ES and EGL libraries, so a library with a licence of its own cannot enter a core unlisted.
- The host connects the controllers an engine manifest names (`--controller`) or that a game's adapter needs (`--multitaps`), and otherwise leaves the ports to the core. The PlayStation gets two DualShocks, in digital mode until the game switches them ([engine manifest](../../protocols/engine-manifest.md)); its adapter for more players is not connected.
- Mesen, not the host, decides what is plugged into the ports of a NES: it connects what its game database or the header of a NES 2.0 file names, so NES games for four players see four controllers, and games for a light gun or a paddle get one that nothing drives. The other cores have no such database, so the host connects the adapters of the SNES and the Mega Drive (Super Multitap, Team Player, EA 4-Way Play), for up to five and eight players. It does so only for the games of `cores/<core>/multitaps.toml`, known by the SHA-1 of their file as in the game catalog: many games misread two controllers through a Mega Drive adapter, and those that use one expect a given kind in a given port. The Codemasters cartridges with two controller ports of their own (J-Cart) need no adapter: BlastEm gives four controllers to those it knows. The lists come from Mednafen (GPL-2.0-or-later) and from a table of Wikipedia (CC-BY-SA), matched to the checksums of libretro-database. A copy they do not know, a translation for example, has two players. The number of players in libretro-database itself is not used: it counts players who take turns with one controller.
- Some rare media stay outside the core's save memory: in Mesen the flash of UNROM 512 and GTROM boards (homebrew), the disks of the Famicom Disk System, and the Turbo File and Battle Box accessories; in Mesen-S the clock of the SPC7110 (one game) and the memory pack of the cartridges with a slot for one (a few Japanese games). The cores write them to files only when the game closes, so a crash or a power cut loses the session's changes to them, and a pause does not keep them. Exposing them is left out to keep the patches small. The memory of the ST010 and ST011 (two games) is not exposed either: the high-level emulation Hearth uses does not run these chips. Flash would bring a problem of its own: its memory is the game's program, and a save of all of it would undo an update of the game.
- Some Game Boy cartridges have parts nothing drives: the tilt sensor of two games, whose libretro port reads no accelerometer, and the lens of the Game Boy Camera. SameBoy does not run the TAMA5 and MBC6 boards (one Japanese game each). The link cable, the borders of the Super Game Boy and the palettes the Game Boy Color gives to Game Boy games are not offered.
- The PlayStation starts with an opening screen in its BIOS. That of OpenBIOS is never seen or heard: when the BIOS calls it, SwanStation returns at once. The BIOS image stays as its authors built it. The screen is black until the game draws, close to 4 seconds in the test, while the emulated drive starts and reads the disc. Which games OpenBIOS does not run is unverified.
- The media of the GBA and the Mega Drive other than battery RAM, flash and EEPROM, go through the save memory of mGBA and BlastEm by their source code, but no test covers them yet (unverified).
- The host answers every core that the player's language is English, so the PSP's games and dialogs are in English until the host is given the player's.
- Azahar shows nothing when a Nintendo 3DS game opens one of the console's own screens. The Mii selector answers with one Mii named "Player", an error screen closes at once, and the keyboard answers with "Player", whatever was asked. A game that asks for a number gets that name, and one that takes fewer than six characters, or a fixed number of them, waits for ever: the system needs a keyboard of Hearth's own.
- Each later system brings its recipe, manifest, library rows and level 2 test together.

## What would change this
- A core's licence changing upstream: the recipe check stops the next bump, and the core is replaced by its second choice.
- A core that cannot meet the acceptance test: its second choice is tried before any change to `hearth-emu` that serves that core alone.
