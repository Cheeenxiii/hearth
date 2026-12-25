# Engines and game units

An engine is a program that runs a game: `hearth-emu` for the consoles,
`hearth-pc` for Windows games
([ADR 0037](../docs/adr/0037-the-engine-for-windows-games.md)), `hearth-native`
for native games and apps ([ADR 0041](../docs/adr/0041-recipes.md)).
Each engine is described by `/usr/share/hearth/engines/<id>.toml`, where the
file stem is the engine id. The shell never names an engine in code.

```toml
systems = ["gba"]
exec = [
    "/usr/bin/hearth-emu",
    "--core", "/usr/lib/libretro/mgba_libretro.so",
    "--system", "{system}",
    "--save-dir", "{save_dir}",
    "--picture", "{picture}",
    "--surround", "{surround}",
    "--fill-screen", "{fill_screen}",
    "--vibration", "{vibration}",
    "--dpad-stick", "left",
    "{content}",
]
```

This is the manifest of mGBA, `cores/mgba/engine.toml` in the repository
without its `[saves]` and `[buttons]` tables; the manifests of the cores Hearth ships are
there, one per core, and the image installs each as
`/usr/share/hearth/engines/<core>.toml`
([ADR 0022](../docs/adr/0022-libretro-cores.md)). That of Windows games is
`image/proton/engine.toml`, and that of native programs
`image/native/engine.toml`.

| Key | Type | Meaning |
|---|---|---|
| `systems` | array of system ids | Systems the engine runs. Two manifests claiming the same system are an error: the shell refuses both. |
| `exec` | array of strings | Command line. An argument that is exactly a placeholder is replaced; any other argument is passed unchanged. |
| `install` | array of strings | Optional. Command line of the program that runs the installer of a game; see [Installing a game](#installing-a-game). |
| `requires` | table | Optional. What the engine cannot do without; see [Requirements](#requirements). |
| `saves` | table of tables | How each system keeps its saves; see [Saves](#saves). |
| `buttons` | table of tables | Where each system's buttons are; see [Buttons](#buttons). |
| `control` | string | `game1` (default): the engine serves [`org.hearth.Game1`](dbus/org.hearth.Game1.xml). `none`: it is a program that knows nothing of Hearth; see [Programs that know nothing of Hearth](#programs-that-know-nothing-of-hearth). |

| Placeholder | Value |
|---|---|
| `{content}` | Absolute path of the game file; for a game of several files, of the one to open, in the directory that holds them all. |
| `{content_dir}` | Absolute path of the directory that holds the files of the game, which is all that the game sees of the console's games; `{content}` for a game of one file. |
| `{installed}` | `true` when an installer wrote that directory, `false` when it holds the files the player brought. |
| `{system}` | System id, from the table below. |
| `{save_dir}` | Absolute directory for the playing profile's saves of the game, created by the library; its content belongs to the engine. |
| `{picture}` | The shell's setting "Picture": `sharp`, `soft` or `original`. |
| `{surround}` | The shell's setting "Around the picture": `black` or `blurred`. |
| `{fill_screen}` | The shell's setting "Fill the screen": `true` or `false`. |
| `{vibration}` | The shell's setting "Vibration": `true` or `false`. |
| `{gpu}` | What the GPU and its driver call themselves, as `hearth-machine` read it, or `unknown`. |
| `{gpu_power}` | The raw power of the GPU in billions of operations a second, as `hearth-machine` read it from the driver, or `unknown`. |
| `{vulkan}` | Whether a driver offers Vulkan 1.1 or later, `true` or `false` as `hearth-machine` found, or `unknown`. |
| `{language}` | The language of the shell, as a code such as `fr`. |
| `{interface_size}` | The shell's setting "Interface size": `standard`, `large` or `larger`, which it draws at 1, 1.15 and 1.3 times. |
| `{reduced_motion}` | The shell's setting "Reduced motion": `true` or `false`. |
| `{button_labels}` | The marks of the controller last used: `position` when they are not known, `xbox`, `playstation` or `nintendo`. |
| `{confirm_button}` | The button that confirms on it: `bottom` or `right` ([ADR 0044](../docs/adr/0044-confirm-follows-the-controller.md)). |
| `{player}` | The name of the profile that plays, as the player typed it. |

`{picture}`, `{surround}` and `{fill_screen}` are the picture settings
([ADR 0016](../docs/adr/0016-game-host-draws-around-the-picture.md)): their
values at launch, so that the engine's first frame already has them. An
engine that does not take them omits the placeholders. `hearth-emu` takes
them as `--picture`, `--surround` and `--fill-screen`, as in
`"--picture", "{picture}", "--surround", "{surround}", "--fill-screen", "{fill_screen}"`.
A change reaches a running engine through the properties of the same names
of [`org.hearth.Game1`](dbus/org.hearth.Game1.xml).

With `original` the engine draws the screen the game's system was made for
([ADR 0024](../docs/adr/0024-original-screen.md)); `hearth-emu` does for the
systems `nes`, `snes`, `md`, `ps1` (a television), `gb`, `gbc`, `gba` and
`nds` (an LCD), and draws `soft` for the others. It settles that rendering from
the output the compositor says the game is on and from a short measurement of
the GPU, before it reports ready if the launch value is `original`, and at the
first write of `original` otherwise. It settles it again when what it depends on
changes, such as the output the game is on. The levels of the television are in
the log line `original screen settled`.

`{vibration}` is the setting "Vibration" (default on): whether the game may
make controllers vibrate. `hearth-emu` takes it as `--vibration`, as in
`"--vibration", "{vibration}"` (default `true`), and the property `Vibration`
changes it in a running engine. The compositor applies the setting to every
engine, whether it takes the placeholder or not
([ADR 0037](../docs/adr/0037-the-engine-for-windows-games.md)).

A core's own options are fixed by the manifest, never by the player: `exec`
carries `"--option", "<key>=<value>"` for each option of the core whose value
the engine must set (the others keep the core's default), as in
`"--option", "mesen_overscan_up=8px", "--option", "mesen_overscan_down=8px"`.
`hearth-emu` takes `--option` any number of times, the last one for a key
winning, and gives the core that value when it asks for the option. A key the
core does not declare, or a value it does not list for the key, is logged as a
warning that names it, and the core's default applies: a core update that
renames an option must not stop games from starting, and the core's level 2
test runs with the manifest's options and fails on that warning. The host
checks the options each time the core declares them (`SET_VARIABLES`) and when
the core asks for an option it has not declared, so a core must declare its
options before its first frame: later declarations are checked, but a core
that asked earlier has already received its default.

The size at which a core draws a 3D game is the exception: the manifest lists the
sizes it can draw, and `hearth-emu` picks one for the machine
([ADR 0048](../docs/adr/0048-what-a-machine-can-run.md)):

- `"--level", "<scale>:<key>=<value>"`, once for each size: the option that makes
  the core draw `<scale>` times the console's pixels in both directions. `exec` sets
  no value for that option otherwise. The core must take a lighter one in play, at its
  next picture.
- `"--pixel-power", "<number>"`: the power that a pixel of the game's picture takes, in
  thousands of operations a second. One number per system, measured on a real GPU
  or, until then, estimated.
- `"--gpu-power", "{gpu_power}"`.
- `"--console-size", "<width>x<height>"`: the console's screen in its own pixels.
  That of a console with two is in `--screen`, below.

`hearth-emu` reads the size of its windows before it loads the core. A game
starts at the level that its last starts call for, or, when it was never played,
the last games of its system. When nothing was measured, it starts at the
richest level that needs at most a quarter of the GPU's power, or at the
lightest when the power is unknown or no level fits. It never starts at one
richer than the smallest that covers the picture on every screen. The log line
`level chosen` tells which level it is.

As the game is played, `hearth-emu` measures how many of its frames were shown
and the time that the GPU took for each, and picks the level of the next start
from them. A game goes down in play when it comes back from a pause, or at once
when it is far behind because of the GPU; the log line is then `level lowered in
play`. `hearth-emu` keeps its measurements per game, `HEARTH_GAME`, in the
directory `levels` of `$CACHE_DIRECTORY`, in a file for each system, GPU,
driver, build of the core and size of the picture.

`hearth-pc` picks the size of the display that a Windows game is offered in the
same way: 720, 1080, 1440 or 2160 lines, or the real display. It takes
`"--gpu", "{gpu}"`, under which it keeps its measurements, `--gpu-power`,
`--pixel-power`, and `"--vulkan", "{vulkan}"`: with `false`, Proton draws Direct3D with OpenGL.
The log line is `size of display chosen`.

The place of the game's buttons on the player's controller is fixed too. A core puts
them on libretro's RetroPad, and `hearth-emu` presses the RetroPad button of
the same position unless the manifest says otherwise:

- `"--button", "<position>=<RetroPad button>"`, any number of times, the last
  one for a position winning. Positions: `south`, `east`, `west`, `north`,
  `l1`, `r1`, `l2`, `r2`, `l3`, `r3`, `select`, `start`. RetroPad buttons, in
  the same order: `b`, `a`, `y`, `x`, `l`, `r`, `l2`, `r2`, `l3`, `r3`,
  `select`, `start`; or `none`, for a position the console has no button for and
  the core uses for something else. BlastEm's manifest uses it: its A, B, C are the left,
  bottom and right face buttons, and X, Y, Z the left shoulder, the top face
  button and the right shoulder, as
  [Genesis Plus GX](https://docs.libretro.com/library/genesis_plus_gx/) places
  them.
- `"--dpad-stick", "left"` lets the left stick move the D-pad too, in eight
  directions, for the consoles whose controller has no stick; `"right"` lets the
  right one, for those that have a single stick, such as the PSP. A direction
  held on the D-pad wins over the stick. The stick's own position is still
  reported to a core that asks for it.

And so are the controllers of the emulated console:

- `"--controller", "<player>=<device>"`, any number of times, the last one for
  a player winning, connects a controller other than the core's default. The
  first player is 1; `<device>` is the number libretro gives the controller,
  the core's own when it has several (`256 * (n + 1) + <base device>` for its
  variant `n`). `hearth-emu` connects them once the game is loaded and before
  its first frame. A controller the core does not declare for the player
  (`SET_CONTROLLER_INFO`) is not connected, and logged as a warning that names
  it, as an option is.

SwanStation's manifest uses it for two DualShocks (device 261). A DualShock
starts in digital mode, where it answers as the first PlayStation controller
does, and a game that knows it switches it to analog mode. So a game for the
first controller, which may ignore one in analog mode, works, and so does a
game that switches the mode itself. In digital mode the core lets the left
stick move the D-pad. A game that reads the sticks but expects the player to
press the controller's Analog button is played with the D-pad: Hearth has no
such button, and analog mode from the start would leave the older games without
a controller.

`"--system-dir", "<path>"` names the directory of the files a core reads beside
its library, `/usr/share/hearth/cores/<core>` for the cores Hearth ships (the
`[data]` of `cores/<core>/recipe.toml` in the repository). The core cannot write
there. Without it a core gets an empty directory, in which it can.

For more than two players, `"--multitaps", "<path>"` names the file of the games
made for an adapter that connects more than two controllers,
`/usr/share/hearth/multitaps/<core>.toml` for the cores Hearth ships
(`cores/<core>/multitaps.toml` in the repository):

```toml
[[multitap]]
devices = [257, 513] # the libretro device of each port, from the first

[multitap.games]     # SHA-1 of the whole game file, and its title
5670308f143087f1ca6e19978e3fe1e776cdf249 = "Bakukyuu Renpatsu!! Super B-Daman (Japan)"
```

`hearth-emu` connects these devices when it starts one of the games, in place of
those of `--controller`, and leaves the ports of any other game as they are. The
player is told nothing: each controller is a player, in the order the
controllers were connected. A file that cannot be read is logged, and the game
starts without an adapter.

A core draws the two screens of a console as one picture, one above the other.
The manifest says where each is in it, and `hearth-emu` shows each in a
toplevel of its own, which the compositor places
([`hearth-game-v1`](wayland/hearth-game-v1.xml)):

- `"--screen", "<x>,<y>,<width>x<height>"`, given twice: screen 0, then screen
  1, which is the touch screen. The unit is the console's own pixel, so the
  picture must be as large as the rectangle that the two screens span, or a
  whole number of times larger. An engine whose core declares another size ends
  at launch with status 1; a later frame of another size is logged and not
  shown. Without `--screen` the whole picture is one screen.
  The Nintendo DS's are
  `"--screen", "0,0,256x192", "--screen", "0,192,256x192"`; those of the
  Nintendo 3DS, whose lower screen is narrower and centred, are
  `"--screen", "0,0,400x240", "--screen", "40,240,320x240"`.
- `"--stylus", "<position>"`, a position as for `--button`, lets the first
  player use the touch screen without touching: the right stick moves a stylus
  that `hearth-emu` draws, and the button at that position touches with it. The
  button presses nothing else, and the game sees the right stick centred.
- `"--stylus-shares-stick", "true"` (default `false`) is for a console with a
  stick of its own at the right, such as the C-stick of a New Nintendo 3DS. The
  game has the stick until the button of `--stylus` takes the stylus out, and
  has it again once the stylus is away. That console also has the triggers, so
  its button is the left stick's: `"--stylus", "l3", "--stylus-shares-stick", "true"`.

[Engine input](engine-input.md#touch) says how touch behaves. The core's own
cursor, layouts and touch shortcuts must be off, with `--option` and
`--button <position>=none`.

Unknown keys and placeholders are errors: the shell refuses the manifest and
logs why. Every engine Hearth ships implements [`org.hearth.Game1`](dbus/org.hearth.Game1.xml)
and reads controllers as described in [engine input](engine-input.md).

## Player engines

In developer mode the player adds engines of their own
([ADR 0020](../docs/adr/0020-offline-first-and-player-engines.md#player-engines),
[ADR 0061](../docs/adr/0061-what-a-player-engine-may-declare.md)). Each has its
files and its manifest, `engine.toml`, in `/var/lib/hearth/engines/<id>/`:

```toml
format = 1
id = "example-runner"
name = "Example Runner"
control = "none"
import_dir = "user"
systems = ["x-example"]
exec = ["{engine_dir}/bin/runner", "--data={engine_data}", "--saves", "{save_dir}", "{content}"]

[system.x-example]
name = "Example System"
extensions = ["exa"]
```

It takes the keys above but `install` and `prepare`, and these, which a manifest
of Hearth cannot have:

| Key | Type | Meaning |
|---|---|---|
| `format` | integer | `1`. A larger value needs a newer Hearth. |
| `id` | string | The engine id, 1 to 32 lowercase letters, digits and `-`. It is the name of the engine's directory, and not the id of an engine of Hearth. |
| `name` | string | The name shown in developer settings, at most 60 characters. |
| `network` | boolean | `false` by default. An engine that has `true` is refused until Hearth can give a game a network. |
| `import_dir` | string | Optional. Where the files that the player imports for the engine go, a plain relative path under `{engine_data}`. |
| `system` | table of tables | The systems that Hearth does not know, one table for each `x-` system of `systems`. |

A declared system has an id of at most 32 characters that starts with `x-`, a
`name` of at most 60, and `extensions`: those of its games, 1 to 16 lowercase
letters and digits each, none of which Hearth uses. `systems` may also list
systems that Hearth knows, except `native`.

`exec` takes the placeholders above and two more. They can be a part of an
argument, and an argument never starts with `{player}`:

| Placeholder | Value |
|---|---|
| `{engine_dir}` | Absolute path of the engine's own files, read-only. The program, first in `exec`, is one of them. |
| `{engine_data}` | Absolute directory for what the engine keeps whatever the game, `/var/lib/hearth/engine-data/<id>/`. Hearth never reads it. |

Two player engines that declare one system or one extension are both refused.
A system that Hearth knows is run by Hearth's engine unless the player chooses
another.

An engine brings the libraries it needs: those of the image can change with any
update, but for [those that recipes count on](recipe-offers.txt). It starts the
game it is given without a menu of its own, and reads controllers as described
in [engine input](engine-input.md): one that needs a keyboard or a mouse cannot
be used on Hearth.

## System ids

| Id | System | Screens | Milestone |
|---|---|---|---|
| `gba` | Game Boy Advance | 1 | One game |
| `gb` | Game Boy | 1 | Breadth and dual screen |
| `gbc` | Game Boy Color | 1 | Breadth and dual screen |
| `nes` | NES | 1 | Library and import |
| `snes` | Super NES | 1 | Library and import |
| `md` | Mega Drive / Genesis | 1 | Library and import |
| `ps1` | PlayStation | 1 | Breadth and dual screen |
| `nds` | Nintendo DS | 2 | Breadth and dual screen |
| `3ds` | Nintendo 3DS | 2 | Breadth and dual screen |
| `psp` | PlayStation Portable | 1 | Breadth and dual screen |
| `pc` | PC (Windows) | 1 | PC games, offline |
| `native` | Native games and apps, from [recipes](recipe.md) | 1 | Developer mode and polish |

## Buttons

Where the buttons of each system's own controller are on the player's, for the
shell: what the setting "Buttons in games" moves
([ADR 0034](../docs/adr/0034-button-layouts-of-games.md)). The engine always
reads the original layout, and never learns of another: the compositor has
InputPlumber present the buttons moved. A table per system id the engine runs;
the games of a system without one keep their buttons where they are. A table
for a system the engine does not list is an error.

```toml
[buttons.md.original]
a = "west"
b = "south"
c = "east"
x = "l1"
y = "north"
z = "r1"
mode = "select"
start = "start"

[buttons.md.matching]
c = "r1"
z = "l1"
```

| Key | Meaning |
|---|---|
| `original` | The position at which the engine reads each button, as `exec` places it. |
| `matching` | Optional. Where the matching layout has the buttons whose mark no controller has, when it is not their original position. Those that controllers mark go to the button with the same mark and are not listed. |

Buttons: `a`, `b`, `c`, `x`, `y`, `z`, `l`, `r`, `mode`, `cross`, `circle`,
`square`, `triangle`, `l1`, `r1`, `l2`, `r2`, `l3`, `r3`, `select`, `start`.
Positions are those of `--button`. Two buttons at one position, in the original
layout or in the matching one of a family of controllers, are an error. The
D-pad and the sticks are not listed: they never move. `cargo xtask cores check`
asks for the table of every system of the cores Hearth ships, and the cores'
controls test compares it with what a game reads.

## Requirements

```toml
[requires]
opengl-es = "3.2"
processor.x86_64 = ["sse4_1", "sse4_2"]
```

| Key | Meaning |
|---|---|
| `opengl-es` | The oldest version of OpenGL ES with which the engine draws. |
| `processor` | By architecture, as Rust names it: the extensions of the processor that the engine is compiled for, as `/proc/cpuinfo` names them. |

`hearth-machine` asks the driver and the kernel what the console has
([ADR 0048](../docs/adr/0048-what-a-machine-can-run.md)). When something is
missing, the shell says that the console cannot run the games of these systems
and starts none. What could not be read refuses nothing. An engine lists only
what it fails without on every game.

## Saves

How each system keeps its saves, for the shell: what a crash notice can
promise, and, later, whether a game can be resumed where it was left. A
table per system id the engine runs; a system without one has no promise
made about its saves. A table for a system the engine does not list is an
error, as is an empty `media`.

```toml
[saves.gba]
media = ["battery-ram", "command-chip"]
resume_points = false
```

| Key | Values | Meaning |
|---|---|---|
| `media` | array of `battery-ram`, `command-chip`, `memory-card`, `system-storage` | The save media the system's games use; each game uses one or more of them. Battery RAM is written byte by byte (NES, SNES, Mega Drive, Game Boy, GBA SRAM games); a chip is written by commands (GBA flash and EEPROM games, a few NES and Game Boy Color games, N64, DS); a memory card (PlayStation); the console's own storage (Nintendo 3DS, PSP). |
| `resume_points` | boolean | Whether the engine can save a resume point for the system. `false` for every system in v1. |

Each profile has its own save directory for a game,
`/var/lib/hearth/saves/<profile id>/<game id>/`
([ADR 0029](../docs/adr/0029-player-profiles.md)); an engine needs to know
nothing of profiles, and keeps there everything a game keeps for a player.
The directory's content belongs to the engine; the library creates the
directory and reads the sizes and dates of the files in it, never their
contents. The name `.revision` in it is reserved for the library
([ADR 0046](../docs/adr/0046-saves-and-profiles-across-consoles.md)): an engine
neither writes nor removes it. `hearth-emu` keeps there one container
per game and a `core/` directory for files a core writes itself
([ADR 0013](../docs/adr/0013-game-saves.md)). A save the core exposes as
memory is durable within 5 seconds of the game writing it; a file the core
writes is durable once the core closes it. Both are durable before
`Pause()` returns.

`pc` has no table: a Windows game writes files of its own, whenever it wants.
`hearth-pc` keeps in the save directory what the game changed in its own
directory and in its Windows environment. What the game has written is durable
within 5 seconds, and before `Pause()` returns, but nothing tells whether the
game had finished writing it. The same goes for `native`: `hearth-native` keeps
there what the program changed in its home and in its own directory.

## Native programs

The `{content}` of a game of `native` is its `recipe.toml`, and `{content_dir}`
the directory of what was installed, which `hearth-native` stacks as
[ADR 0041](../docs/adr/0041-recipes.md#the-engine-hearth-native) says:

| Path | Holds |
|---|---|
| `recipe.toml` | the recipe |
| `content/home/`, `content/program/` | what the recipe and its downloads bring; both are always there |
| `files/home/`, `files/program/` | the player's files that have a `place` |
| `files/given/` | the player's other files, each named by its id and its extension |
| `setup/home/`, `setup/program/` | what the preparation wrote |

The program sees none of these directories, nor `{save_dir}`, the engine's
cache or the unit's runtime directory: `hearth-native` covers them in the
program's view with empty ones. So it cannot take the place of the control
socket.

## Game ids

A game id is the SHA-256 of the content file, in lowercase hexadecimal, or, for
a game of several files, a digest over its data files
([ADR 0031](../docs/adr/0031-games-of-several-files.md)). The library keys games
by it.

## Profile ids

A profile id is a random UUID (version 4) in 32 lowercase hexadecimal digits.
The library gives one to each profile and never reuses it. A game belongs to
the profile that started it until its unit ends.

## Installing a game

An engine whose manifest has `install` runs the installers of the games of its
systems ([ADR 0054](../docs/adr/0054-installers-of-windows-games.md)):

```toml
install = [
    "/usr/bin/hearth-pc", "install",
    "--proton", "/usr/lib/hearth/proton",
    "--kind", "{installer_kind}",
    "--staging-dir", "{staging_dir}",
    "{installer}",
]
```

| Placeholder | Value |
|---|---|
| `{installer}` | Absolute path of the installer, in a directory that holds the files it needs and nothing else. |
| `{installer_kind}` | The tool that made it: `nsis`, `inno` or `msi`. |
| `{staging_dir}` | Absolute path of a directory in which the program creates `setup/`, with everything the installer writes. |

It runs in a unit of its own, `hearth-install-<uuid>.service`, of
`Type=exec`, with the [sandbox](#sandbox) of a game but for the display, the
sound, the controllers and the GPU, none of which it reaches. The files of the
installer are the only ones of their directory that it sees, read-only, in
`/run/hearth-installer`; the staging directory is read-write.

- It says how far it is with `STATUS=<thousandths>`, through `NOTIFY_SOCKET`.
- It exits with status 0 once the game is installed and what it wrote is
  durable, 2 if the installer cannot be read, 3 if the installer failed or
  waits for an answer. Any other status, or a signal, is a crash. Unless the
  status is 0, the staging directory is deleted.
- It is ended with SIGKILL, when the player stops the import or the drive goes,
  and by a shell that starts, for the installations of the one before.
- A game that runs meanwhile comes first: the unit is in the games' slice with
  `CPUWeight=idle`, in the idle I/O class, and the first the kernel ends when
  the memory is full.

The library then keeps `setup/` in the directory of the game, whose
`{content_dir}` it is.

What a recipe downloads is unpacked in such a unit too, without an engine: it
sees the archive and an empty directory, and may create no socket but
`AF_UNIX` ones. `bsdtar` or `unsquashfs` reads the archive.

An engine whose manifest has `prepare` has the programs of its systems prepare
the player's files, when a recipe says so:

```toml
prepare = [
    "/usr/bin/hearth-native", "prepare",
    "--content-dir", "{content_dir}",
    "{content}",
]
```

Both placeholders are those of `exec`, for what is about to be installed. It
runs in such a unit too, without the engine's cache. It sees `{content_dir}`
read-only but for `setup/`, empty at first, and says how far it is as an
installer does. It exits with status 0 once the files are prepared, 2 if the
recipe or what it installs cannot be used, and 3 if the program refused the
files: `setup/output` then has the end of what it said.

## Exit statuses

| Status | Meaning |
|---|---|
| 0 | Normal exit, save written: SIGTERM, or the game turned its console off. |
| 2 | Content unreadable or not recognized. |
| 4 | GPU or EGL failed. |
| 6 | Wayland connection lost; save written. |
| 7 | The game ended and its save could not be written, or it did not start because its save could not be read or kept safe. |

Any other status, or a signal, is a crash.

## Starting a game

The shell drives game units through the `hearth-games` library.

1. The shell creates a Wayland security context (`wp_security_context_v1`)
   with sandbox engine `org.hearth`, or `org.hearth.app` for an app
   ([recipe](recipe.md)), app id the engine id, and instance id
   the unit name, listening on `$XDG_RUNTIME_DIR/hearth-games/<unit name>.wayland`.
   It keeps the context's `close_fd` open until the unit has ended, or until
   it stops tracking the game, then deletes the socket.
2. It calls `Manager.Subscribe`, then starts a transient user unit with
   `org.freedesktop.systemd1.Manager.StartTransientUnit`, named
   `hearth-game-<uuid>.service`, mode `fail`, and waits for `JobRemoved` of
   the returned job. Unit properties:
   - `ExecStartEx`: the manifest command, placeholders replaced, with the
     `no-env-expand` flag, so a `$` in a content path reaches the engine
     unchanged;
   - `Type=notify`, `NotifyAccess=main`, `KillMode=mixed`,
     `TimeoutStartSec=60`, `TimeoutStopSec=5`, `Slice=hearth-games.slice`;
   - `WatchdogSignal=SIGKILL`, for an engine that asks to be watched, below;
   - `After=hearth-compositor.service`: when the session ends, the game stops
     first and writes its save with its display still there;
   - `AddRef=yes`: the unit stays loaded, with its exit status, until the
     shell has read it and calls `Unref` (and `ResetFailedUnit` if it failed),
     or until the shell leaves the bus;
   - `RuntimeDirectory=<unit name>` for the control socket and the empty
     `system` directory given to a core whose manifest has no `--system-dir`;
   - `CacheDirectory=hearth/engines/<engine id>`, which systemd creates under
     the user manager's cache root and names in `$CACHE_DIRECTORY`;
   - `Environment`: `WAYLAND_DISPLAY=<absolute path of the security context
     socket>`, `HEARTH_GAME=<game id>`, `HEARTH_PROFILE=<profile id>`,
     `HEARTH_ENGINE=<engine id>`;
   - `LogExtraFields=HEARTH_ENGINE=<engine id>`, for its journal entries;
   - the sandbox below.
3. The engine listens on `$RUNTIME_DIRECTORY/game.sock`, then sends `READY=1`
   through `NOTIFY_SOCKET`. The start job therefore completes once the control
   socket accepts connections, and the shell connects to it within 2 s. A
   start that fails, or that the shell abandons, stops the unit.

The engine is PID 1 of its own PID namespace: it installs a SIGTERM handler,
since the default action does not apply to PID 1, and reaps any process it
starts. On SIGTERM it sends `STOPPING=1`, writes its save and exits with
status 0. It does the same by itself when the game turns its console off, as a
Nintendo DS game can, or goes back to the console's menu, as a Nintendo 3DS game
can (`RETRO_ENVIRONMENT_SHUTDOWN`): the player is back where closing the game
leads. A core that fails must crash instead, so that the
player is told. It sends `STOPPING=1` before every exit that writes a
save.

An engine that can tell that it still runs asks systemd to watch it: with
`READY=1` it sends `WATCHDOG_USEC=<microseconds>`, then `WATCHDOG=1` from its
main loop at least twice in that time. When the signs of life stop, systemd
kills the unit, which is a crash. It does not count the time the unit is
frozen (systemd 258 or later, by its source; the image has 262), and starts
again from zero when the unit is thawed. An engine that asks for nothing is
never ended this way. `hearth-emu` asks for 10 s, since a crashed game can keep
its core in a frame for ever, and gives a sign of life every second. The
compositor's own watchdog is 5 s, so a compositor that hangs is ended before the
game that waits for it.

The engine opens exactly one Wayland connection and never reconnects. On
disconnect (for example when the compositor restarts), it writes its save and
exits with status 6. `hearth-pc` and `hearth-native` do the same with a
connection of their own; each process of the game opens one besides, so the end
of one says nothing of the game, which is gone when its unit has ended.

### Programs that know nothing of Hearth

The unit of an engine whose manifest has `control = "none"` differs in this:

- It runs `/usr/bin/catatonit -- <exec>`. `catatonit` is PID 1 in place of the
  program: it passes SIGTERM on and reaps the processes that end.
- It is of `Type=exec`: there is no control socket, no `NOTIFY_SOCKET` and no
  sign that the game is ready, but its first window.
- `HEARTH_CONTROL=none` is in its environment, so that a shell that starts
  again knows how to treat it without the manifest.
- A pause is the freeze alone, and nothing is known of the save. A change of
  settings waits for the next start.
- An end that the shell asked for is a normal one, whatever the status, and
  so is one by SIGTERM. Any other is a crash unless the status is 0: the [exit statuses](#exit-statuses)
  mean nothing.

## Sandbox

A game unit reaches only what it needs: it cannot open the compositor's main
socket, the session or system bus, the network, another process's files
through `/proc`, or any user file but its content, its saves and, for a player engine,
the engine's own files and data, and it cannot
write to any cgroup file but its own `memory.pressure`. The
`hearth-games` systemd checks verify this in CI, against a stock systemd user
manager and, in the VM `games` scenario, on Hearth's image against its
compositor. A missing GPU, input directory or sound server
does not stop the unit from starting: the engine reports it through its exit
status. Paths are absolute: systemd does not expand specifiers such as `%t` in
properties passed to `StartTransientUnit`, so the shell substitutes
`$XDG_RUNTIME_DIR` itself. Content and save paths must be UTF-8.

| Resource | Access |
|---|---|
| User namespace | `PrivateUsers=yes`, which user units need for the options below; the image must not restrict unprivileged user namespaces |
| Processes | its own only (`PrivatePIDs=yes`, systemd 257 or later): `/proc` shows no other process, so no other mount namespace is reachable through `/proc/<pid>/root` |
| `/usr` | read-only (`ProtectSystem=strict`) |
| `/tmp`, `/var/tmp` | private (`PrivateTmp=yes`) |
| System V IPC, POSIX message queues | private (`PrivateIPC=yes`) |
| `/run` | empty (`TemporaryFileSystem=`), which hides the session and system buses and every system socket; only the entries listed under `$XDG_RUNTIME_DIR` and, if present, `/run/systemd/journal/socket` are bound back in. Through the journal socket the engine logs structured entries. A game can write entries there with any field, but journald itself sets the fields that start with `_`, so `_SYSTEMD_USER_UNIT` still tells which unit wrote an entry |
| `/sys/fs/cgroup` | read-only (`ProtectControlGroups=yes`): a game cannot freeze, kill or thaw a unit, nor leave its own cgroup. systemd leaves one file writable, the unit's own `memory.pressure` (`MemoryPressureWatch=`), through which a process only asks to be told of memory pressure |
| New namespaces | all but the cgroup namespace (`RestrictNamespaces=~cgroup`), in which a game could mount its cgroup again, writable. The others are allowed for the container tools of player engines, such as Proton's |
| `/var` | empty (`TemporaryFileSystem=`) but for a private `/var/tmp` and the entries of this table that lie in it: the journal and the core dumps, which the player's user can read, are hidden |
| Content file | read-only (`BindReadOnlyPaths=`) |
| `{save_dir}` | read-write (`BindPaths=`) |
| `{engine_dir}`, `{engine_data}` | of its own engine only, for a game of a player engine: read-only (`BindReadOnlyPaths=`) and read-write (`BindPaths=`) |
| `/run/media`, the mounted USB drives | none, but for an app whose recipe has `drives`: read-only, in `/run/hearth/drives` (`BindReadOnlyPaths=`). A drive plugged in later comes there too, with the options of its mount, which are read-only |
| `$CACHE_DIRECTORY` | a cache the engine may lose at any time; shared by every game of that engine, never with another engine. It is read-write (`CacheDirectory=` and `BindPaths=`), and the directory of every engine's cache is empty (`TemporaryFileSystem=`) but for this one, wherever the user manager's cache root (`$XDG_CACHE_HOME`, else `$HOME/.cache`) lies |
| `$XDG_RUNTIME_DIR` | empty, with four entries bound in: the security context socket, the service manager's notification socket `systemd/notify` (not with `control = "none"`), the unit's runtime directory and, if present, `pipewire-0`. A bound socket is bound by inode: a game started before a PipeWire restart keeps the old socket and loses sound until it restarts. A client of `pipewire-0` is not restricted by PipeWire: until the image gives games a restricted socket, a game can reach the microphone and the default sink's volume |
| `/dev` | pseudo-devices (`PrivateDevices=yes`) with an empty `/dev/shm` (`TemporaryFileSystem=`), plus, if present, `/dev/input` and the GPUs' render nodes, `/dev/dri/renderD*`, as they are at launch (`BindPaths=` and `DeviceAllow=`; GPU and controller access from the sandbox unverified until level 3). The primary nodes, `/dev/dri/card*`, are left out: a game that opened one while the compositor is away would take the screen. Mesa's Wayland EGL needs only the render node, which the compositor names as the main device of its dmabuf feedback. On a GPU without a render node, games are drawn in software |
| Network | none (`PrivateNetwork=yes`, `RestrictAddressFamilies=AF_UNIX`). A game of `pc`, of `native` or of a player engine may also create `AF_NETLINK` sockets, without which Proton and SDL see no controller, and `AF_INET` and `AF_INET6` ones, which reach only the local address of its own network: Windows programs talk to each other through it |
| Home directory | none (`ProtectHome=tmpfs`) |
| Player data, `/var/lib/hearth` | empty (`TemporaryFileSystem=`): other games' saves and the library are hidden; only the content file, or the directory of a game of several files, and `{save_dir}`, and the engine's own `{engine_dir}` and `{engine_data}`, are bound back in; the content is read-only ([ADR 0020](../docs/adr/0020-offline-first-and-player-engines.md)) |

## After a shell restart

The unit is the only record of a running game. The shell lists units with
`ListUnitsByPatterns([], ["hearth-game-*.service"])` and keeps every one that
is not `inactive`, taking a reference on each with `Ref`. For each, it reads
`HEARTH_GAME`, `HEARTH_PROFILE`, `HEARTH_ENGINE` and `HEARTH_CONTROL` from the service's
`Environment` property and waits for a starting or stopping unit to settle. A
unit that has ended gives its `ExecMainCode`/`ExecMainStatus` and is released;
a unit that ended with status 0 while no shell held a reference has been
collected and is not reported. A running unit
gets its control socket reconnected; a frozen one is thawed for as long as it
takes to reconnect and call `Pause`, then frozen again. A running unit whose
engine reports `State` `paused`, left by a shell that ended between `Pause`
and the freeze, is paused again and frozen; so is one whose engine does not
answer `State` within 2 s. A unit with `HEARTH_CONTROL=none` is left as it is
found, running or frozen. A unit that cannot be
recovered is stopped. Security context sockets of units that are gone are
deleted. The compositor resends `game_mapped` and `foreground` on bind.
