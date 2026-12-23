# 0041: Recipes: ports of single games and player engines, in developer mode

Status: accepted (2026-12-23). Amends [0020](0020-offline-first-and-player-engines.md), and extends the layers of [0037](0037-the-engine-for-windows-games.md) to native programs.

## Context
Some games are neither a file for an engine nor a Windows game: a community rebuilds one game as a program of its own, for Linux among others. Here such a program is a *port*. It usually comes without the game's data, which it takes from a copy the player owns, and with a launcher made for a desktop.

[0020](0020-offline-first-and-player-engines.md) lets the player bring an engine from a USB drive. That does not fit a port:
- it has no content to be started with: the program is the game, and belongs in the library with its title and cover;
- someone would have to repackage its release as a `.hearth-engine` file, so redistribute it, at each version;
- its data must be prepared from the player's copy, once, before the first start.

The second point holds for engines too: a player who wants one from its project's own release has to pack it on a computer first, again at each version.

A trial outside the repository ran the official Linux release of one port, without its game's data, on a headless Wayland compositor, without a network and under an unprivileged account:

| Tried | Result |
|---|---|
| Unpacking its AppImage without running it | Works, with `unsquashfs` from the offset where the ELF file ends |
| Starting it with a Wayland socket only | A window at the size asked for, without any setting |
| Its preparation from the command line, given a file that is not the game | Refused, with status 1 and a sentence that says why |
| Starting it without data | A setup window with a button that opens a desktop file dialog: a dead end on a console |
| Its home directory as an overlay, mounted without privileges | What it wrote went to the upper layer |

Unverified: a preparation that succeeds, the game itself, a controller, sound, and any other port.

## Decision
### A recipe describes a program and contains none of it
A recipe is for a port, or for a player engine. For a port, it says where a project publishes its release, how to start it, and which files the player must supply. It is a `.hearth-recipe` file: a ZIP archive, read with the checks of [0018](0018-game-library.md) and at most 16 MiB, that holds `recipe.toml` and a cover.

```toml
format = 1                      # a larger value needs a newer Hearth
id = "example-quest"            # [a-z0-9-], 1 to 64 characters
revision = 3                    # grows with each change of the recipe
title = "Example Quest"         # the title rules of 0018
version = "1.4.0"               # shown in the game's details
cover = "cover.png"             # optional, the checks of 0021
network = false                 # as in 0020, false by default

exec = ["{program}/bin/quest", "--fullscreen"]

[release]
url = "https://example.org/quest/1.4.0/quest-1.4.0.AppImage"
size = 20000000                 # bytes
sha256 = "<64 hexadecimal digits>"
kind = "appimage"               # or "zip", "tar"
unpacked = 60000000             # bytes once unpacked

[[file]]                        # optional, one for each file the player supplies
id = "original"
label = "Your copy of Example Quest"
extensions = ["exa"]

[prepare]                       # optional
exec = ["{program}/bin/quest", "--prepare", "{file:original}"]

[environment]                   # optional
LD_LIBRARY_PATH = "{program}/lib"
```

- **One recipe, one game.** A release that holds two games has two recipes.
- **Placeholders.** `{program}`, `{home}` and `{file:<id>}` are absolute paths, the same for the preparation and for every start, since programs write them in their own settings. They may be part of an argument or of a variable. The first element of each `exec` is under `{program}`.
- **`kind = "tar"`** is a tar archive with any compression `bsdtar` reads.
- **`root`**, in `[release]`, names the directory of the archive whose content becomes the program's files; without it, the whole archive does. **`inner`** names an AppImage inside a `zip` or `tar`, unpacked in its place: many projects publish one that way. Both are optional.
- **Files of the recipe.** What the archive holds under `program/` is laid over the unpacked release: a small launch script, or a settings file. Nothing of it runs during the installation, except as the port's own preparation.
- **`place`**, in a `[[file]]`, puts the file where a program that takes no argument looks for it, under a fixed name: `place = "program/original.exa"` or `"home/…"`. Paths are relative and plain, as those of 0020.
- **`[environment]`** cannot set what the unit sets itself (`HOME`, `XDG_*`, `WAYLAND_DISPLAY`, `HEARTH_*`, `SDL_JOYSTICK_DISABLE_UDEV` and the variables of systemd).
- **Unknown keys are refused**, so a key added later raises `format`.

### A recipe for a player engine
An archive that also holds an `engine.toml` is the recipe of a player engine. That file is the manifest of 0020, unchanged: systems declared or known, `{content}`, `{save_dir}`, `{engine_data}`, `import_dir`, `control`. `recipe.toml` then has only `format`, `id`, which is the engine's, `revision`, `version` and `[release]`; the keys of a game are refused.

The release and the files of the recipe make the engine's directory, `{engine_dir}`. They are obtained and unpacked as for a port, with the rules below in place of those 0020 has for its archives; the rest of 0020 applies, developer settings included. An update replaces the engine's directory and keeps `{engine_data}`. The `.hearth-engine` file stays, for an engine its author packs whole.

### The engine `hearth-port`
Ports are games of the system `port`, run by an engine that Hearth ships and that knows no port. It is the main process of the unit and serves [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml), as `hearth-pc` does, with the same code for the layers, the sync and the connection to the compositor. 0020's opaque engines (`control = "none"`) are unchanged.

`{home}`, which is also `HOME`, and `{program}` are overlays, mounted as in 0037 from four layers, the first on top:

| Layer | Holds | Written by |
|---|---|---|
| `{save_dir}` | what the game writes, for each player | the game |
| `setup/` | what the preparation wrote | the preparation only |
| `files/` | the player's files | the shell only |
| `content/` | the release, unpacked | the installation only |

So a port that mixes its data, its settings and its saves in one directory, or that writes beside its program, needs no option for it: each player's part goes to their own save. A cache (`XDG_CACHE_HOME`) goes to the engine's cache directory, in a directory of its own for each game. The layers themselves are hidden from the port, as in 0037.

- **Sandbox.** That of every game, with the socket families of 0037 in an empty network, which SDL needs to read controllers, and `SDL_JOYSTICK_DISABLE_UDEV=1`. `network` follows 0020, its unverified points included.
- **Pause, saves, vibration, keyboard.** The rules of 0037: `Pause()` syncs, then the freeze is the pause; files are synced every 5 s; the on-screen keyboard opens on request. The picture settings have no effect. A window that is not fullscreen is scaled and centred, as [0032](0032-windows-games-through-proton.md) says.
- **End.** The game has ended when none of its processes is left. A first process that ends by a signal or with a status other than 0 is a crash, unless the shell asked for the stop. On SIGTERM the engine passes it on, kills what is left after 3 s, syncs and exits.
- **What a port needs from the image** is the C library, the graphics drivers and the client libraries of Wayland and PipeWire. It must bring the rest, and draw on Wayland: there is no X server. It must be playable with a controller alone. Hearth cannot check any of this; the documentation of the format says so.

### Installing
Steps 3 to 5 are for ports.

1. **The release.** The shell looks on the mounted drives for a file of the recipe's `size` whose SHA-256 is the recipe's, whatever its name. Without one, it downloads it if the console is connected; otherwise it says which file to put on the drive. Nothing is unpacked before its SHA-256 is right.
2. **Unpacking** runs in a unit of its own that sees the archive and an empty directory, with no network, no devices and no display. `unsquashfs` and `bsdtar`, from the distribution, read the archives; an AppImage is never run to unpack itself. The unit is stopped once it has written more than `unpacked`. Devices, sockets, pipes, and links that are absolute or leave the directory refuse the release. Other symbolic links are kept, since AppImages have them, and Hearth never follows one. Set-user and set-group bits are dropped.
3. **The player's files.** For each `[[file]]`, the shell shows its label and lists the files with its extensions, found on the drives by the scan of 0018 and among the one-file games of the library. The player picks one with the controller; nothing is typed. A file from a drive is copied; one from the library is a hard link, safe because it is only ever mounted read-only or as a lower layer.
4. **The preparation** runs `prepare.exec` through `hearth-port`, in the game's sandbox without display, sound, devices or network, `setup/` being its upper layer. Status 0 is success. On any other, the shell shows the last lines of its output, as text, and offers to pick other files. A line `progress <0 to 1>` on the standard output moves the progress bar. The player can stop it.
5. **The game** is moved into the library in one rename, as [0031](0031-games-of-several-files.md) does. An installation cut short leaves nothing but the download, which can go on.

The library then shows it as any game, with its title and cover. Its details name its version and where the recipe came from. No launcher, setup window or name of the program shows.

- **Hearth does not interpret the files.** It never says which copy is the right one, checks none, and knows of a file only what the recipe's author wrote. The port decides, in its preparation or at its start. This is the rule of 0020's import, which has no other use here.
- **Identity.** The game id of a port is the SHA-256 of `hearth port 1\n` and the recipe's id, so it outlives versions, and saves and play time with it.
- **One origin.** An installed recipe records whether it came from a drive or from which source, and only the same origin updates it. Installing the same id from another one is possible, after a dialog that says the new program will have the saves, or the engine's data.

### Sources
- **A source is a directory on a web server**, with an `index.toml` that lists recipes and the recipe files. Any static hosting does, a public repository included. The index holds a `format`, the source's `name` and, for each recipe, its `id`, `title`, `revision`, `file`, `size` and `sha256`. It is at most 1 MiB, and `file` is a path below the index.
- **The player adds it** by typing its address on the on-screen keyboard, or from a `.hearth-source` file on a drive, which holds the address. The dialog shows the address and says that Hearth checks nothing of what the source offers. Sources are a field of the shell's settings and go with a factory reset. Removing one keeps its games, which then get no updates.
- **Hearth ships no source and suggests none**: no default, no example address that works, no link in its documentation or its repositories, no search. The page is empty until the player adds one.
- **Nothing runs by itself.** An index is read when the player opens the page, never in the background. Without a network the page shows what was read last, and drives work as before.
- **Downloads** run `curl` from the image in a transient user unit that can write to one directory: `https` only, redirections included, stopped past the announced size, resumed after a cut. Its address filter is that of 0020's games with `network`. Requests carry nothing about the console or the player.
- **HTTPS and the SHA-256 are the whole chain.** The index vouches for its recipes, each recipe for its release. A source that is taken over can offer a bad program, which the sandbox contains, as it contains a bad program from an honest one.

### Offline
A drive with the recipe and the release beside it installs it on a console that has never had a network. Recipes on a drive are listed by the scan of 0018, on the same page as those of the sources; the import of games skips them. There is no second format for this.

### Updates
A higher `revision` from the same origin shows as an update on that page. It installs beside the present version and replaces it in one exchange (`renameat2`), with the player's files linked over and the preparation run again. If anything fails, the present version stays. A game that is open is not updated. A file the recipe newly asks for is asked of the player. Saves are not touched; whether a new version reads them is the port's affair. A drive can bring an older revision back, after a confirmation.

### Developer mode
All of this exists only while developer mode is on, under the rules of 0020: turned off, ports and engines stay on the console with their saves and are not shown. Opening ports to every player would be a decision of its own.

### What changes in 0020
- A player engine can also come from a recipe, and the shell downloads what a recipe points to. 0020's rule that Hearth never provides, names, lists or links a runner stands for what the project publishes. A console now lists and downloads what a source chosen by its player offers.
- Neither the project's repository nor any repository of the project holds recipes. A source belongs to whoever publishes it, who answers for it.
- The legal review 0020 rests on did not consider sources, nor Hearth downloading a program. Neither ships until it has; a recipe with its release on a drive does not wait for it.

## Alternatives rejected
- **Install steps in the recipe for engines** (moving, renaming, patching files): `root` and the files of the recipe cover what a release lacks; more would be a script.
- **A `.hearth-engine` file for each port**: its author would redistribute the release, and the library would need a dummy game to start it.
- **A library of recipes run by the project**: rejected in 0020 for runners, and the same reasons hold.
- **A manifest that some ports already ship for desktop launchers**: it covers three systems, asks for console keys by name, and edits settings files. Hearth would follow a format it does not control. A recipe's author can start from one.
- **Running the project's own launcher**: a desktop program with its own updates, windows and file dialogs, which a controller cannot be relied on to drive.
- **Install scripts**, as desktop game managers have: they can do anything, so nothing can be said about them before they run. A recipe is data, and the one program it runs is the project's, in the sandbox.
- **"Latest version" addresses**: the file changes under its SHA-256. Following a project's releases is the work of the source.
- **Signed indexes**: a key the player cannot check at the first use, for a gain only when the hosting is taken over.
- **Running the AppImage as it is**: it needs FUSE, or unpacks itself at every start.
- **Flatpak**: as in 0020.

## Consequences
- **M8 gains**, after player engines: `hearth-port`; recipes, `files/` and the system `port` in `hearth-library`; the page and its dialogs, to be designed; `squashfs-tools` and `libarchive` in the image. Sources come last. The protocols document each format when it is implemented, with an example that names no real port.
- **Authors need a tool** that checks a recipe, fills in sizes and SHA-256, and writes an index. It is a command of the crate that reads recipes, so that both agree, and is not in the image.
- **`hearth-pc` and `hearth-port` share their layers**, which belong in a crate of both from the start of the second.
- A file that a port changed beside its program hides the one of a later version, as for PC games.
- A prepared port takes the space of the player's file and of what was made from it. The file is kept so that an update does not ask for it again.
- To prove with the implementation, with a port written for the tests: the overlays of four layers in the game's sandbox; a controller through SDL there; a preparation that fails, then succeeds; an update cut short; an installation without a network.

## What would change it
- A legal opinion that adding a source makes Hearth answerable for what it lists: sources and downloads go, recipes with their release on a drive stay.
- Ports published for Windows only that are worth having: the engine of 0037 has the same layers, so a later format could name it.
- Players' files so large that keeping them is felt.
